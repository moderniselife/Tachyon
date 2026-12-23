//! The AI service: the effective settings, kill switch and budgets, and every call to a model.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use serde_json::{json, Value};
use sqlx::PgPool;
use tokio::sync::Semaphore;

use crate::config::Feature;
use crate::config::{apply_update, FileConfig, Settings, Usage, UsageMap, FEATURES, SETTING_KEY};
use crate::error::{AiError, Result};
use crate::provider::{Completion, LlmClient, LlmRequest};
use crate::stt::SttClient;
use crate::subtitles::JobShared;

#[derive(Debug)]
pub enum UpdateError {
    Invalid(String),
    Db(sqlx::Error),
}

pub struct AiService {
    pub(crate) pool: PgPool,
    pub(crate) cache_dir: PathBuf,
    file: FileConfig,
    settings: RwLock<Arc<Settings>>,
    pub(crate) http: reqwest::Client,
    pub(crate) jobs: Mutex<HashMap<String, Arc<JobShared>>>,
    pub(crate) stt_gate: Semaphore,
    pub(crate) translate_gate: Semaphore,
    pub(crate) scan: Mutex<crate::organise::ScanState>,
    /// How fast the language model is asked: more at once while it keeps up, fewer when it pushes back.
    pub(crate) pacer: Arc<crate::pacer::Pacer>,
}

pub fn month_key() -> String {
    chrono::Utc::now().format("%Y-%m").to_string()
}

impl AiService {
    /// `cache_dir` holds generated subtitles. Call [`AiService::load`] to read the saved settings.
    pub fn new(pool: PgPool, cache_dir: PathBuf, file: FileConfig) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&cache_dir);
        let settings = Settings::build(&file, None);
        Arc::new(Self {
            pool,
            cache_dir,
            file,
            settings: RwLock::new(Arc::new(settings)),
            http: reqwest::Client::builder()
                .user_agent("tachyon-ai")
                .build()
                .expect("http client"),
            jobs: Default::default(),
            stt_gate: Semaphore::new(1),
            translate_gate: Semaphore::new(2),
            scan: Default::default(),
            pacer: Default::default(),
        })
    }

    pub fn settings(&self) -> Arc<Settings> {
        self.settings.read().expect("ai settings lock").clone()
    }

    async fn stored(&self) -> Option<Value> {
        sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
            .bind(SETTING_KEY)
            .fetch_optional(&self.pool)
            .await
            .ok()
            .flatten()
    }

    /// Read the saved settings (and keep the config-file ones where nothing is saved).
    pub async fn load(&self) {
        let stored = self.stored().await;
        *self.settings.write().expect("ai settings lock") =
            Arc::new(Settings::build(&self.file, stored.as_ref()));
    }

    /// Validate and save an admin's update, and apply it.
    pub async fn update(&self, body: &Value) -> std::result::Result<(), UpdateError> {
        let stored = self.stored().await;
        let mut next = apply_update(stored.as_ref(), body).map_err(UpdateError::Invalid)?;
        // Setting up a language model for the first time switches on what it powers (an admin
        // who just entered a key expects it to do something); later saves leave the switches be.
        let was = Settings::build(&self.file, stored.as_ref());
        let now = Settings::build(&self.file, Some(&next));
        if !was.llm_configured() && now.llm_configured() && body.get("features").is_none() {
            let on = serde_json::json!({ "features": { "organise": true, "search": true, "recap": true, "translation": true } });
            next = apply_update(Some(&next), &on).map_err(UpdateError::Invalid)?;
        }
        sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()")
            .bind(SETTING_KEY)
            .bind(&next)
            .execute(&self.pool)
            .await
            .map_err(UpdateError::Db)?;
        *self.settings.write().expect("ai settings lock") =
            Arc::new(Settings::build(&self.file, Some(&next)));
        Ok(())
    }

    /// The settings as they would be with `body` applied, without saving.
    pub async fn candidate(&self, body: &Value) -> std::result::Result<Settings, String> {
        let stored = self.stored().await;
        let next = apply_update(stored.as_ref(), body)?;
        Ok(Settings::build(&self.file, Some(&next)))
    }

    // ---- guards and usage ---------------------------------------------------------------

    /// Why `f` may not run now, if it may not.
    pub fn gate(&self, f: Feature) -> Result<Arc<Settings>> {
        let s = self.settings();
        if s.kill_switch {
            return Err(AiError::Off);
        }
        if !s.feature_flag(f) {
            return Err(AiError::FeatureOff(f.as_str()));
        }
        match f {
            Feature::Subtitles if !s.stt_configured() => Err(AiError::NotConfigured(
                "speech-to-text is not set up".into(),
            )),
            Feature::Subtitles => Ok(s),
            Feature::Posters if s.poster_llm_effective().is_none() => Err(AiError::NotConfigured(
                "no language model is set up for posters".into(),
            )),
            Feature::Posters => Ok(s),
            _ if !s.llm_configured() => {
                Err(AiError::NotConfigured("no language model is set up".into()))
            }
            _ => Ok(s),
        }
    }

    pub fn feature_on(&self, f: Feature) -> bool {
        self.settings().feature_on(f)
    }

    pub async fn usage_month(&self, month: &str) -> Result<UsageMap> {
        let rows: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as("SELECT feature, input_tokens, output_tokens, audio_seconds, requests FROM ai_usage WHERE month = $1")
            .bind(month)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(|(f, i, o, a, r)| {
                (
                    f,
                    Usage {
                        input_tokens: i,
                        output_tokens: o,
                        audio_seconds: a,
                        requests: r,
                    },
                )
            })
            .collect())
    }

    /// What all language-model calls cost so far this month, in millionths of a dollar.
    pub async fn spend_micro(&self, month: &str) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT coalesce(sum(cost_micro), 0)::bigint FROM ai_usage WHERE month = $1",
        )
        .bind(month)
        .fetch_one(&self.pool)
        .await?)
    }

    pub fn pace(&self) -> crate::pacer::PaceState {
        self.pacer.state()
    }

    pub(crate) async fn check_budget(&self, s: &Settings, f: Feature) -> Result<()> {
        // The dollar cap covers every call that has a price (not speech-to-text, which has none here).
        if f != Feature::Subtitles {
            if let Some(cap) = s.spend_cap_usd {
                if self.spend_micro(&month_key()).await? as f64 >= cap * 1_000_000.0 {
                    return Err(AiError::SpendCap(cap));
                }
            }
        }
        // The match assistant works continuously: its limit is the dollar cap, not a token count.
        if f == Feature::Organise {
            return Ok(());
        }
        let Some(limit) = s.budget(f) else {
            return Ok(());
        };
        let used = self
            .usage_month(&month_key())
            .await?
            .get(f.as_str())
            .map(|u| u.counted(f))
            .unwrap_or(0);
        if used >= limit {
            return Err(AiError::Budget(f.as_str()));
        }
        Ok(())
    }

    pub(crate) async fn record(
        &self,
        f: Feature,
        input: u64,
        output: u64,
        audio_secs: i64,
        cost_micro: i64,
    ) {
        let r = sqlx::query(
            "INSERT INTO ai_usage (month, feature, input_tokens, output_tokens, audio_seconds, requests, cost_micro) VALUES ($1, $2, $3, $4, $5, 1, $6)
             ON CONFLICT (month, feature) DO UPDATE SET input_tokens = ai_usage.input_tokens + EXCLUDED.input_tokens,
                 output_tokens = ai_usage.output_tokens + EXCLUDED.output_tokens, audio_seconds = ai_usage.audio_seconds + EXCLUDED.audio_seconds,
                 requests = ai_usage.requests + 1, cost_micro = ai_usage.cost_micro + EXCLUDED.cost_micro",
        )
        .bind(month_key())
        .bind(f.as_str())
        .bind(input as i64)
        .bind(output as i64)
        .bind(audio_secs)
        .bind(cost_micro)
        .execute(&self.pool)
        .await;
        if let Err(e) = r {
            tracing::warn!("recording AI usage failed: {e}");
        }
    }

    /// This month's usage and budget per feature, for the admin page.
    pub async fn usage_report(&self) -> Result<Value> {
        let month = month_key();
        let usage = self.usage_month(&month).await?;
        let s = self.settings();
        let costs: Vec<(String, i64)> =
            sqlx::query_as("SELECT feature, cost_micro FROM ai_usage WHERE month = $1")
                .bind(&month)
                .fetch_all(&self.pool)
                .await?;
        let spent: i64 = costs.iter().map(|(_, c)| c).sum();
        let mut out = serde_json::Map::new();
        for f in FEATURES {
            let u = usage.get(f.as_str()).cloned().unwrap_or_default();
            out.insert(
                f.as_str().into(),
                json!({ "inputTokens": u.input_tokens, "outputTokens": u.output_tokens, "audioSeconds": u.audio_seconds, "requests": u.requests,
                        "used": u.counted(f), "budget": s.budget(f), "unit": if f == Feature::Subtitles { "audio minutes" } else { "tokens" },
                        "costUsd": costs.iter().find(|(n, _)| n == f.as_str()).map(|(_, c)| *c as f64 / 1_000_000.0).unwrap_or(0.0) }),
            );
        }
        Ok(json!({
            "month": month,
            "features": out,
            "spend": {
                "usd": spent as f64 / 1_000_000.0,
                "capUsd": s.spend_cap_usd,
                "capReached": s.spend_cap_usd.is_some_and(|c| spent as f64 >= c * 1_000_000.0),
                "priced": crate::pricing::price_per_mtok(&s.llm.model).is_some() || s.llm.model.is_empty(),
            },
            "pace": self.pace(),
        }))
    }

    // ---- calling the model --------------------------------------------------------------

    /// One model call for feature `f`, checked against the kill switch, the toggle and the
    /// budget, and counted afterwards.
    pub async fn complete(&self, f: Feature, req: &LlmRequest<'_>) -> Result<Completion> {
        let s = self.gate(f)?;
        let client = if f == Feature::Posters {
            LlmClient::for_posters(self.http.clone(), &s)?
        } else {
            LlmClient::new(self.http.clone(), &s)?
        }
        .paced(self.pacer.clone());
        // wait for a place, then check the budgets: a long queue must not run past a cap
        let slot = self.pacer.acquire().await;
        self.check_budget(&s, f).await?;
        let c = client.complete(req).await?;
        slot.good();
        let cost = crate::pricing::cost_micro(client.model(), c.input_tokens, c.output_tokens);
        self.record(f, c.input_tokens, c.output_tokens, 0, cost)
            .await;
        Ok(c)
    }

    /// Ask for JSON and validate it; an unusable answer is asked for again (up to `tries`),
    /// with the validator's complaint appended to the request.
    pub async fn complete_json<T>(
        &self,
        f: Feature,
        system: &str,
        user: &str,
        max_tokens: u32,
        tries: usize,
        validate: impl Fn(&Value) -> std::result::Result<T, String>,
    ) -> Result<T> {
        self.complete_json_seeing(f, system, user, &[], max_tokens, tries, validate)
            .await
    }

    /// [`AiService::complete_json`] with JPEG pictures shown to the model.
    #[allow(clippy::too_many_arguments)]
    pub async fn complete_json_seeing<T>(
        &self,
        f: Feature,
        system: &str,
        user: &str,
        images: &[Vec<u8>],
        max_tokens: u32,
        tries: usize,
        validate: impl Fn(&Value) -> std::result::Result<T, String>,
    ) -> Result<T> {
        let mut complaint: Option<String> = None;
        let mut last = String::new();
        for _ in 0..tries.max(1) {
            let user_msg = match &complaint {
                Some(c) => format!("{user}\n\nYour previous answer was rejected: {c}. Answer again with only the corrected JSON."),
                None => user.to_owned(),
            };
            let c = self
                .complete(
                    f,
                    &LlmRequest {
                        system,
                        user: &user_msg,
                        max_tokens,
                        json: true,
                        images,
                    },
                )
                .await?;
            match crate::json::extract(&c.text)
                .ok_or_else(|| "the answer is not JSON".to_owned())
                .and_then(|v| validate(&v))
            {
                Ok(v) => return Ok(v),
                Err(e) => {
                    last = e.clone();
                    complaint = Some(e);
                }
            }
        }
        Err(AiError::Invalid(last))
    }

    /// Try a (possibly unsaved) configuration: one tiny request to the language model, and one
    /// second of silence to the speech-to-text endpoint. Never touches budgets.
    pub async fn test(&self, s: &Settings, target: &str) -> Value {
        let mut out = serde_json::Map::new();
        if target == "llm" || target == "all" {
            let t = Instant::now();
            let r = match LlmClient::new(self.http.clone(), s) {
                Ok(c) => c
                    .complete(&LlmRequest {
                        system: "",
                        user: "Reply with the single word: ok",
                        max_tokens: 16,
                        json: false,
                        images: &[],
                    })
                    .await
                    .map(|c| c.text),
                Err(e) => Err(e),
            };
            out.insert("llm".into(), match r {
                Ok(text) => json!({ "ok": true, "ms": t.elapsed().as_millis() as u64, "model": s.llm.model, "reply": text.chars().take(40).collect::<String>() }),
                Err(e) => json!({ "ok": false, "ms": t.elapsed().as_millis() as u64, "error": e.to_string() }),
            });
        }
        if target == "posters" {
            let t = Instant::now();
            let r = match LlmClient::for_posters(self.http.clone(), s) {
                Ok(c) => c
                    .complete(&LlmRequest {
                        system: "",
                        user: "Reply with the single word: ok",
                        max_tokens: 16,
                        json: false,
                        images: &[],
                    })
                    .await
                    .map(|c| (c.text, ())),
                Err(e) => Err(e),
            };
            let model = s
                .poster_llm_effective()
                .map(|l| l.model.clone())
                .unwrap_or_default();
            out.insert("posters".into(), match r {
                Ok((text, _)) => json!({ "ok": true, "ms": t.elapsed().as_millis() as u64, "model": model, "reply": text.chars().take(40).collect::<String>() }),
                Err(e) => json!({ "ok": false, "ms": t.elapsed().as_millis() as u64, "error": e.to_string() }),
            });
        }
        if target == "stt" || target == "all" {
            let t = Instant::now();
            let r = match SttClient::new(self.http.clone(), s) {
                Ok(c) => {
                    let mut wav = crate::subtitles::wav_header(16_000);
                    wav.extend(std::iter::repeat_n(0u8, 32_000));
                    c.transcribe(&wav, "test.wav", "audio/wav", None, 1.0)
                        .await
                        .map(|_| ())
                }
                Err(e) => Err(e),
            };
            out.insert("stt".into(), match r {
                Ok(()) => json!({ "ok": true, "ms": t.elapsed().as_millis() as u64 }),
                Err(e) => json!({ "ok": false, "ms": t.elapsed().as_millis() as u64, "error": e.to_string() }),
            });
        }
        Value::Object(out)
    }
}
