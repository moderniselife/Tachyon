//! The organisation assistant: for files the matcher left unmatched, or that look mis-filed
//! or poorly matched, ask the LLM for a fix, queue it for review, and apply / undo it with an
//! audit trail. Nothing changes without an admin's accept (unless auto-apply is on).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;
use tachyon_catalog::{NewTitle, TitleId};
use tachyon_release_parser::normalize_title;

use crate::config::Feature;
use crate::error::AiError;
use crate::service::AiService;

#[derive(Debug, Default)]
pub struct ScanState {
    pub running: bool,
    pub last: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: i64,
    pub kind: String,
    pub name: String,
    pub year: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// Link the file to an existing movie, or to an episode of an existing show.
    Match,
    /// Create the movie, or the show and episode, then link.
    Create,
    /// The model could not decide.
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowRef {
    pub name: String,
    pub year: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub action: Action,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_id: Option<i64>,
    /// Name of the title `title_id` points at (filled in when the proposal is made).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_name: Option<String>,
    /// `movie` or `episode`, for `create`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<ShowRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode_name: Option<String>,
    pub confidence: f64,
    pub explanation: String,
}

pub const SYSTEM: &str = "You help organise a personal media library. A video file could not be matched to a title, or its match looks wrong. \
You get the file path, what the release parser read from the name, the title it is linked to now (if any) and candidate titles from the catalog. \
Decide where the file belongs. Answer with ONLY one JSON object:\n\
{\"action\": \"match\" | \"create\" | \"none\", \"confidence\": <0 to 1>, \"explanation\": \"<one short line saying why>\", ...}\n\
- match: the file belongs to a candidate. Add \"titleId\" (a candidate id). If that candidate is a show, also add \"season\" and \"episode\" (whole numbers; season 0 is specials).\n\
- create: no candidate fits; add \"kind\": \"movie\" with \"name\" and \"year\", or \"kind\": \"episode\" with \"show\": {\"name\", \"year\"}, \"season\", \"episode\" and optional \"episodeName\".\n\
- none: you cannot tell; confidence below 0.3.\n\
Only use candidate ids you were given. Be honest about uncertainty: confidence 0.9+ only when the path makes it clear. No text outside the JSON.";

pub fn user_prompt(
    path: &str,
    source: &str,
    reason: &str,
    release: &Value,
    current: Option<&Candidate>,
    library: Option<&str>,
    candidates: &[Candidate],
) -> String {
    let keep = [
        "kind",
        "title",
        "year",
        "season",
        "episodes",
        "absolute_episode",
        "special",
        "air_date",
        "episode_title",
        "resolution",
        "edition",
    ];
    let mut rel = serde_json::Map::new();
    if let Some(o) = release.as_object() {
        for k in keep {
            if let Some(v) = o
                .get(k)
                .filter(|v| !v.is_null() && v.as_array().map(|a| !a.is_empty()).unwrap_or(true))
            {
                rel.insert(k.into(), v.clone());
            }
        }
    }
    json!({
        "problem": reason,
        "path": path,
        "source": source,
        "library": library,
        "parsedRelease": rel,
        "currentMatch": current,
        "candidates": candidates,
    })
    .to_string()
}

fn int(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(|x| {
        x.as_i64()
            .or_else(|| x.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
            .or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))
    })
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn year(v: &Value, k: &str) -> Result<Option<i32>, String> {
    match int(v, k) {
        None => Ok(None),
        Some(y) if (1870..=2100).contains(&y) => Ok(Some(y as i32)),
        Some(y) => Err(format!("year {y} is not plausible")),
    }
}

/// A proposal from the model's JSON, checked against the candidates it was given.
pub fn parse_proposal(v: &Value, candidates: &[Candidate]) -> Result<Proposal, String> {
    let action = match v.get("action").and_then(Value::as_str) {
        Some("match") => Action::Match,
        Some("create") => Action::Create,
        Some("none") => Action::None,
        _ => return Err("action must be match, create or none".into()),
    };
    let confidence = v
        .get("confidence")
        .and_then(Value::as_f64)
        .ok_or("confidence must be a number")?;
    if !(0.0..=1.0).contains(&confidence) {
        return Err("confidence must be between 0 and 1".into());
    }
    let explanation: String = text(v, "explanation")
        .ok_or("explanation is required")?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let explanation: String = explanation.chars().take(300).collect();
    let mut p = Proposal {
        action,
        title_id: None,
        title_name: None,
        kind: None,
        name: None,
        year: None,
        show: None,
        season: None,
        episode: None,
        episode_name: None,
        confidence,
        explanation,
    };
    let ep_numbers = |p: &mut Proposal| -> Result<(), String> {
        let s = int(v, "season").ok_or("season is required")?;
        let e = int(v, "episode").ok_or("episode is required")?;
        if !(0..=500).contains(&s) || !(1..=100_000).contains(&e) {
            return Err("season or episode out of range".into());
        }
        p.season = Some(s as i32);
        p.episode = Some(e as i32);
        p.episode_name = text(v, "episodeName");
        Ok(())
    };
    match action {
        Action::None => {}
        Action::Match => {
            let id = int(v, "titleId").ok_or("titleId is required for match")?;
            let c = candidates
                .iter()
                .find(|c| c.id == id)
                .ok_or_else(|| format!("titleId {id} is not one of the candidates"))?;
            p.title_id = Some(id);
            p.title_name = Some(c.name.clone());
            if c.kind == "show" {
                ep_numbers(&mut p)?;
            }
        }
        Action::Create => match v.get("kind").and_then(Value::as_str) {
            Some("movie") => {
                p.kind = Some("movie".into());
                p.name = Some(text(v, "name").ok_or("name is required")?);
                p.year = year(v, "year")?;
            }
            Some("episode") => {
                p.kind = Some("episode".into());
                let show = v.get("show").ok_or("show is required")?;
                p.show = Some(ShowRef {
                    name: text(show, "name").ok_or("show.name is required")?,
                    year: year(show, "year")?,
                });
                ep_numbers(&mut p)?;
            }
            _ => return Err("kind must be movie or episode".into()),
        },
    }
    Ok(p)
}

#[derive(Debug)]
pub enum OrgError {
    NotFound,
    Conflict(String),
    Ai(AiError),
}

impl From<sqlx::Error> for OrgError {
    fn from(e: sqlx::Error) -> Self {
        OrgError::Ai(AiError::Db(e))
    }
}

impl From<AiError> for OrgError {
    fn from(e: AiError) -> Self {
        OrgError::Ai(e)
    }
}

impl From<tachyon_catalog::Error> for OrgError {
    fn from(e: tachyon_catalog::Error) -> Self {
        match e {
            tachyon_catalog::Error::NotFound(w) => {
                OrgError::Conflict(format!("{w} no longer exists"))
            }
            other => OrgError::Ai(AiError::Other(other.to_string())),
        }
    }
}

struct Pending {
    file_id: i64,
    source_id: i64,
    source: String,
    path: String,
    release: Value,
    title_id: Option<i64>,
    reason: &'static str,
    library: Option<String>,
}

impl AiService {
    async fn files_to_review(&self, limit: i64) -> Result<Vec<Pending>, sqlx::Error> {
        let mut out: Vec<Pending> = vec![];
        // Files outside every library are not matched on TMDB, so not second-guessed either.
        let in_library = tachyon_catalog::in_a_library("t");
        let low_confidence = format!(
            "SELECT f.id, f.source_id, s.name AS source, f.path, f.release, f.title_id, l.name AS library FROM files f JOIN sources s ON s.id = f.source_id
                 JOIN titles t ON t.id = f.title_id LEFT JOIN titles se ON se.id = t.parent_id LEFT JOIN titles sh ON sh.id = se.parent_id LEFT JOIN libraries l ON l.id = t.library_id
                 WHERE f.state = 'available' AND coalesce(f.release->>'title', '') <> ''
                   AND {in_library}
                   AND similarity(lower(f.release->>'title'), lower(CASE t.kind WHEN 'movie' THEN t.name WHEN 'episode' THEN sh.name END)) < 0.3
                   AND NOT f.release ? 'course' AND NOT EXISTS (SELECT 1 FROM ai_proposals p WHERE p.file_id = f.id)
                   AND NOT EXISTS (SELECT 1 FROM ai_organise_failures x WHERE x.file_id = f.id AND x.tries >= 2)
                 ORDER BY f.added_at DESC LIMIT $1",
        );
        let queries: [(&str, &str); 3] = [
            (
                "unmatched",
                "SELECT f.id, f.source_id, s.name AS source, f.path, f.release, f.title_id, NULL::text AS library FROM files f JOIN sources s ON s.id = f.source_id
                 WHERE f.title_id IS NULL AND f.state = 'available' AND coalesce(f.release->>'kind', '') <> 'Extra'
                   AND NOT f.release ? 'course' AND NOT EXISTS (SELECT 1 FROM ai_proposals p WHERE p.file_id = f.id)
                   AND NOT EXISTS (SELECT 1 FROM ai_organise_failures x WHERE x.file_id = f.id AND x.tries >= 2)
                 ORDER BY f.added_at DESC LIMIT $1",
            ),
            (
                "misfiled",
                "SELECT f.id, f.source_id, s.name AS source, f.path, f.release, f.title_id, l.name AS library FROM files f JOIN sources s ON s.id = f.source_id
                 JOIN titles t ON t.id = f.title_id JOIN libraries l ON l.id = t.library_id
                 WHERE f.state = 'available' AND ((t.kind = 'episode' AND l.kind = 'movies') OR (t.kind = 'movie' AND l.kind IN ('shows', 'anime')))
                   AND NOT f.release ? 'course' AND NOT EXISTS (SELECT 1 FROM ai_proposals p WHERE p.file_id = f.id)
                   AND NOT EXISTS (SELECT 1 FROM ai_organise_failures x WHERE x.file_id = f.id AND x.tries >= 2)
                 ORDER BY f.added_at DESC LIMIT $1",
            ),
            (
                "low-confidence",
                &low_confidence,
            ),
        ];
        for (reason, sql) in queries {
            let left = limit - out.len() as i64;
            if left <= 0 {
                break;
            }
            for r in sqlx::query(sql).bind(left).fetch_all(&self.pool).await? {
                if out.iter().any(|p| p.file_id == r.get::<i64, _>("id")) {
                    continue;
                }
                out.push(Pending {
                    file_id: r.get("id"),
                    source_id: r.get("source_id"),
                    source: r.get("source"),
                    path: r.get("path"),
                    release: r.get("release"),
                    title_id: r.get("title_id"),
                    reason,
                    library: r.get("library"),
                });
            }
        }
        out.truncate(limit as usize);
        Ok(out)
    }

    async fn candidates_for(
        &self,
        release: &Value,
        path: &str,
    ) -> Result<Vec<Candidate>, sqlx::Error> {
        let name = release
            .get("title")
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let file = path.rsplit('/').next().unwrap_or(path);
                tachyon_release_parser::parse(file).title
            });
        let rows = sqlx::query(
            "SELECT id, kind, name, year FROM titles WHERE kind IN ('movie', 'show') AND name % $1
             ORDER BY similarity(lower(name), lower($1)) DESC, id LIMIT 8",
        )
        .bind(&name)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| Candidate {
                id: r.get("id"),
                kind: r.get("kind"),
                name: r.get("name"),
                year: r.get("year"),
            })
            .collect())
    }

    async fn title_candidate(&self, id: i64) -> Option<Candidate> {
        let r = sqlx::query("SELECT t.id, t.kind, t.name, t.year, p.name AS parent FROM titles t LEFT JOIN titles p ON p.id = t.parent_id WHERE t.id = $1").bind(id).fetch_optional(&self.pool).await.ok()??;
        Some(Candidate {
            id: r.get("id"),
            kind: r.get("kind"),
            name: r
                .get::<Option<String>, _>("parent")
                .map(|p| format!("{p}: {}", r.get::<String, _>("name")))
                .unwrap_or_else(|| r.get("name")),
            year: r.get("year"),
        })
    }

    /// Proposals still waiting for a decision about a file whose title is in no library (queued
    /// before such files were left alone): they are removed. Returns how many.
    pub async fn drop_proposals_outside_libraries(&self) -> Result<u64, AiError> {
        let r = sqlx::query(&format!(
            "DELETE FROM ai_proposals p WHERE p.status = 'pending' AND p.reason = 'low-confidence'
               AND EXISTS (SELECT 1 FROM titles t WHERE t.id = p.current_title_id AND NOT {})",
            tachyon_catalog::in_a_library("t")
        ))
        .execute(&self.pool)
        .await?;
        Ok(r.rows_affected())
    }

    /// Review up to `limit` files and queue proposals. Returns a summary; only one scan runs at a time.
    pub async fn scan(self: &Arc<Self>, limit: i64) -> Result<Value, AiError> {
        let s = self.gate(Feature::Organise)?;
        {
            let mut st = self.scan.lock().unwrap();
            if st.running {
                return Err(AiError::Other("a scan is already running".into()));
            }
            st.running = true;
        }
        let r = self.scan_inner(&s, limit.clamp(1, 100)).await;
        let mut st = self.scan.lock().unwrap();
        st.running = false;
        if let Ok(v) = &r {
            st.last = Some(v.clone());
        }
        r
    }

    pub fn scan_status(&self) -> Value {
        let st = self.scan.lock().unwrap();
        json!({ "running": st.running, "last": st.last })
    }

    async fn scan_inner(
        self: &Arc<Self>,
        s: &crate::config::Settings,
        limit: i64,
    ) -> Result<Value, AiError> {
        if let Err(e) = self.drop_proposals_outside_libraries().await {
            tracing::warn!("removing review items outside every library failed: {e}");
        }
        let files = self.files_to_review(limit).await?;
        let (mut queued, mut applied, mut undecided, mut failed) = (0, 0, 0, 0);
        let mut stopped: Option<String> = None;
        for f in &files {
            let cands = self.candidates_for(&f.release, &f.path).await?;
            let current = match f.title_id {
                Some(id) => self.title_candidate(id).await,
                None => None,
            };
            let user = user_prompt(
                &f.path,
                &f.source,
                f.reason,
                &f.release,
                current.as_ref(),
                f.library.as_deref(),
                &cands,
            );
            let got = self
                .complete_json(Feature::Organise, SYSTEM, &user, 500, 2, |v| {
                    parse_proposal(v, &cands)
                })
                .await;
            let prop = match got {
                Ok(p) => p,
                Err(AiError::Invalid(m)) => {
                    tracing::info!(path = %f.path, "organisation proposal rejected: {m}");
                    // asked twice it is left alone, instead of again in every scan
                    sqlx::query("INSERT INTO ai_organise_failures (file_id, reason) VALUES ($1, $2) ON CONFLICT (file_id) DO UPDATE SET tries = ai_organise_failures.tries + 1, reason = EXCLUDED.reason, last_at = now()")
                        .bind(f.file_id)
                        .bind(&m)
                        .execute(&self.pool)
                        .await?;
                    failed += 1;
                    continue;
                }
                Err(e) if e.is_stop() => {
                    stopped = Some(e.to_string());
                    break;
                }
                Err(e) => {
                    tracing::warn!(path = %f.path, "organisation proposal failed: {e}");
                    failed += 1;
                    stopped = Some(e.to_string());
                    break;
                }
            };
            if prop.action == Action::None {
                undecided += 1;
            }
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO ai_proposals (file_id, source_id, path, reason, current_title_id, proposal, confidence, explanation, model) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
            )
            .bind(f.file_id)
            .bind(f.source_id)
            .bind(&f.path)
            .bind(f.reason)
            .bind(f.title_id)
            .bind(serde_json::to_value(&prop).unwrap_or(Value::Null))
            .bind(prop.confidence as f32)
            .bind(&prop.explanation)
            .bind(&s.llm.model)
            .fetch_one(&self.pool)
            .await?;
            queued += 1;
            if s.auto_apply
                && prop.action != Action::None
                && prop.confidence >= s.auto_apply_threshold
            {
                match self.accept(id, None, true).await {
                    Ok(_) => applied += 1,
                    Err(e) => tracing::info!(proposal = id, "auto-apply skipped: {e:?}"),
                }
            }
        }
        Ok(
            json!({ "reviewed": files.len(), "queued": queued, "autoApplied": applied, "undecided": undecided, "failed": failed, "stopped": stopped }),
        )
    }

    pub async fn proposal_counts(&self) -> Result<Value, AiError> {
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT status, count(*) FROM ai_proposals GROUP BY status")
                .fetch_all(&self.pool)
                .await?;
        let mut m = json!({ "pending": 0, "accepted": 0, "rejected": 0, "undone": 0 });
        for (s, n) in rows {
            m[s] = json!(n);
        }
        Ok(m)
    }

    pub async fn proposals(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Value>, AiError> {
        let rows = sqlx::query(
            "SELECT p.id, p.status, p.reason, p.file_id, p.path, s.name AS source, p.current_title_id, ct.name AS current_name, ct.kind AS current_kind, ct.year AS current_year,
                    p.proposal, p.confidence, p.explanation, p.model, p.auto, p.created_at, p.decided_at
             FROM ai_proposals p LEFT JOIN sources s ON s.id = p.source_id LEFT JOIN titles ct ON ct.id = p.current_title_id
             WHERE ($1::text IS NULL OR p.status = $1)
             ORDER BY (p.status = 'pending') DESC, CASE WHEN p.status = 'pending' THEN p.confidence END DESC NULLS LAST, p.id DESC LIMIT $2 OFFSET $3",
        )
        .bind(status)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let cur: Option<i64> = r.get("current_title_id");
                json!({
                    "id": r.get::<i64, _>("id"),
                    "status": r.get::<String, _>("status"),
                    "reason": r.get::<String, _>("reason"),
                    "fileId": r.get::<i64, _>("file_id"),
                    "path": r.get::<String, _>("path"),
                    "source": r.get::<Option<String>, _>("source"),
                    "current": cur.map(|id| json!({ "id": id, "name": r.get::<Option<String>, _>("current_name"), "kind": r.get::<Option<String>, _>("current_kind"), "year": r.get::<Option<i32>, _>("current_year") })),
                    "proposal": r.get::<Value, _>("proposal"),
                    "confidence": r.get::<f32, _>("confidence"),
                    "explanation": r.get::<String, _>("explanation"),
                    "model": r.get::<Option<String>, _>("model"),
                    "auto": r.get::<bool, _>("auto"),
                    "createdAt": r.get::<chrono::DateTime<chrono::Utc>, _>("created_at"),
                    "decidedAt": r.get::<Option<chrono::DateTime<chrono::Utc>>, _>("decided_at"),
                })
            })
            .collect())
    }

    async fn find_top(
        &self,
        kind: &str,
        name: &str,
        year: Option<i32>,
    ) -> Result<Option<i64>, sqlx::Error> {
        // an existing title counts only if it sits in a library that suits it (a show in the
        // Movies library is exactly what a mis-filing fix must not reuse)
        let suits: &[&str] = if kind == "movie" {
            &["movies", "mixed"]
        } else {
            &["shows", "anime", "mixed"]
        };
        sqlx::query_scalar(
            "SELECT t.id FROM titles t LEFT JOIN libraries l ON l.id = t.library_id
             WHERE t.kind = $1 AND t.match_key = $2 AND ($3::int IS NULL OR coalesce(t.year, 0) IN (0, $3)) AND (l.id IS NULL OR l.kind = ANY($4))
             ORDER BY (t.year = $3) DESC NULLS LAST, t.id LIMIT 1",
        )
        .bind(kind)
        .bind(normalize_title(name))
        .bind(year)
        .bind(suits)
        .fetch_optional(&self.pool)
        .await
    }

    async fn library_for(
        &self,
        kind: &str,
        current: Option<i64>,
    ) -> Result<Option<i64>, sqlx::Error> {
        if let Some(c) = current {
            if let Some(Some(l)) =
                sqlx::query_scalar::<_, Option<i64>>("SELECT library_id FROM titles WHERE id = $1")
                    .bind(c)
                    .fetch_optional(&self.pool)
                    .await?
            {
                let want_movies = kind == "movie";
                let lk: Option<String> =
                    sqlx::query_scalar("SELECT kind FROM libraries WHERE id = $1")
                        .bind(l)
                        .fetch_optional(&self.pool)
                        .await?;
                if matches!(
                    (lk.as_deref(), want_movies),
                    (Some("mixed"), _) | (Some("movies"), true) | (Some("shows" | "anime"), false)
                ) {
                    return Ok(Some(l));
                }
            }
        }
        let kinds: &[&str] = if kind == "movie" {
            &["movies", "mixed"]
        } else {
            &["shows", "anime", "mixed"]
        };
        sqlx::query_scalar("SELECT id FROM libraries WHERE kind = ANY($1) ORDER BY id LIMIT 1")
            .bind(kinds)
            .fetch_optional(&self.pool)
            .await
    }

    /// The episode `season`x`episode` of `show`, created if missing; ids of what was created are pushed.
    async fn ensure_episode(
        &self,
        show: i64,
        season: i32,
        episode: i32,
        name: Option<&str>,
        created: &mut Vec<i64>,
    ) -> Result<i64, OrgError> {
        let cat = tachyon_catalog::Catalog::from_pool(self.pool.clone());
        let sid: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM titles WHERE parent_id = $1 AND kind = 'season' AND season_number = $2",
        )
        .bind(show)
        .bind(season)
        .fetch_optional(&self.pool)
        .await?;
        let sid = match sid {
            Some(s) => s,
            None => {
                let s = cat
                    .upsert_season(TitleId(show), season, &NewTitle::new(""))
                    .await?
                    .0;
                created.push(s);
                s
            }
        };
        let eid: Option<i64> = sqlx::query_scalar("SELECT id FROM titles WHERE parent_id = $1 AND kind = 'episode' AND episode_number = $2").bind(sid).bind(episode).fetch_optional(&self.pool).await?;
        Ok(match eid {
            Some(e) => e,
            None => {
                let e = cat
                    .upsert_episode(
                        TitleId(sid),
                        episode,
                        &NewTitle {
                            name: name.unwrap_or("").to_owned(),
                            ..NewTitle::new("")
                        },
                    )
                    .await?
                    .0;
                created.push(e);
                e
            }
        })
    }

    /// A pending proposal that can never be applied (its title or file is gone, or the file was
    /// matched since): it is deleted so it stops sitting in To review, and the caller gets
    /// `message` as the conflict. The next scan proposes afresh if the file still needs it.
    async fn drop_stale(&self, id: i64, message: &str) -> Result<Value, OrgError> {
        sqlx::query("DELETE FROM ai_proposals WHERE id = $1 AND status = 'pending'")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Err(OrgError::Conflict(message.into()))
    }

    /// Apply a pending proposal: relink the file (creating titles if the proposal says so).
    pub async fn accept(&self, id: i64, actor: Option<i64>, auto: bool) -> Result<Value, OrgError> {
        let row = sqlx::query("SELECT file_id, source_id, status, current_title_id, proposal FROM ai_proposals WHERE id = $1").bind(id).fetch_optional(&self.pool).await?.ok_or(OrgError::NotFound)?;
        if row.get::<String, _>("status") != "pending" {
            return Err(OrgError::Conflict(
                "this proposal was already decided".into(),
            ));
        }
        let (file_id, source_id): (i64, i64) = (row.get("file_id"), row.get("source_id"));
        let was: Option<i64> = row.get("current_title_id");
        let prop: Proposal = serde_json::from_value(row.get("proposal"))
            .map_err(|e| OrgError::Conflict(format!("unreadable proposal: {e}")))?;
        let file: Option<(Option<i64>, String)> =
            sqlx::query_as("SELECT title_id, state FROM files WHERE source_id = $1 AND id = $2")
                .bind(source_id)
                .bind(file_id)
                .fetch_optional(&self.pool)
                .await?;
        let Some((now, _)) = file else {
            return self
                .drop_stale(
                    id,
                    "the file no longer exists, so this proposal was removed",
                )
                .await;
        };
        if now != was {
            return self
                .drop_stale(
                    id,
                    "the file was re-matched since this was proposed, so this proposal was removed; the next scan makes a fresh one if the file still needs a match",
                )
                .await;
        }
        let mut created: Vec<i64> = vec![];
        let target: i64 = match prop.action {
            Action::None => {
                return Err(OrgError::Conflict(
                    "there is nothing to apply: the model could not decide".into(),
                ))
            }
            Action::Match => {
                let tid = prop
                    .title_id
                    .ok_or_else(|| OrgError::Conflict("no title in the proposal".into()))?;
                let kind: Option<String> =
                    sqlx::query_scalar("SELECT kind FROM titles WHERE id = $1")
                        .bind(tid)
                        .fetch_optional(&self.pool)
                        .await?;
                let Some(kind) = kind else {
                    return self
                        .drop_stale(
                            id,
                            "the proposed title no longer exists, so this proposal was removed; the next scan makes a fresh one",
                        )
                        .await;
                };
                match kind.as_str() {
                    "movie" | "episode" => tid,
                    "show" => {
                        self.ensure_episode(
                            tid,
                            prop.season.unwrap_or(1),
                            prop.episode.unwrap_or(1),
                            prop.episode_name.as_deref(),
                            &mut created,
                        )
                        .await?
                    }
                    _ => {
                        return Err(OrgError::Conflict(
                            "a file cannot be linked to a season".into(),
                        ))
                    }
                }
            }
            Action::Create => {
                let cat = tachyon_catalog::Catalog::from_pool(self.pool.clone());
                if prop.kind.as_deref() == Some("movie") {
                    let name = prop.name.clone().unwrap_or_default();
                    match self.find_top("movie", &name, prop.year).await? {
                        Some(m) => m,
                        None => {
                            let lib = self.library_for("movie", was).await?;
                            let m = cat
                                .upsert_movie(&NewTitle {
                                    year: prop.year,
                                    library_id: lib.map(tachyon_catalog::LibraryId),
                                    match_key: Some(normalize_title(&name)),
                                    ..NewTitle::new(&name)
                                })
                                .await?
                                .0;
                            created.push(m);
                            m
                        }
                    }
                } else {
                    let show = prop
                        .show
                        .clone()
                        .ok_or_else(|| OrgError::Conflict("no show in the proposal".into()))?;
                    let sid = match self.find_top("show", &show.name, show.year).await? {
                        Some(s) => s,
                        None => {
                            let lib = self.library_for("episode", was).await?;
                            let s = cat
                                .upsert_show(&NewTitle {
                                    year: show.year,
                                    library_id: lib.map(tachyon_catalog::LibraryId),
                                    match_key: Some(normalize_title(&show.name)),
                                    ..NewTitle::new(&show.name)
                                })
                                .await?
                                .0;
                            created.push(s);
                            s
                        }
                    };
                    self.ensure_episode(
                        sid,
                        prop.season.unwrap_or(1),
                        prop.episode.unwrap_or(1),
                        prop.episode_name.as_deref(),
                        &mut created,
                    )
                    .await?
                }
            }
        };
        sqlx::query("UPDATE files SET title_id = $3 WHERE source_id = $1 AND id = $2")
            .bind(source_id)
            .bind(file_id)
            .bind(target)
            .execute(&self.pool)
            .await?;
        let before = json!({ "titleId": was });
        let after = json!({ "titleId": target, "created": created });
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE ai_proposals SET status = 'accepted', decided_at = now(), decided_by = $2, auto = $3 WHERE id = $1").bind(id).bind(actor).bind(auto).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO ai_audit (proposal_id, file_id, action, before, after, actor) VALUES ($1, $2, $3, $4, $5, $6)")
            .bind(id)
            .bind(file_id)
            .bind(if auto { "auto-apply" } else { "accept" })
            .bind(&before)
            .bind(&after)
            .bind(actor)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(json!({ "before": before, "after": after }))
    }

    pub async fn reject(&self, id: i64, actor: Option<i64>) -> Result<(), OrgError> {
        let r = sqlx::query("UPDATE ai_proposals SET status = 'rejected', decided_at = now(), decided_by = $2 WHERE id = $1 AND status = 'pending'").bind(id).bind(actor).execute(&self.pool).await?;
        if r.rows_affected() == 0 {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ai_proposals WHERE id = $1)")
                    .bind(id)
                    .fetch_one(&self.pool)
                    .await?;
            return Err(if exists {
                OrgError::Conflict("this proposal was already decided".into())
            } else {
                OrgError::NotFound
            });
        }
        Ok(())
    }

    /// Put the file back as it was, and remove titles the accept created if nothing else uses them.
    pub async fn undo(&self, id: i64, actor: Option<i64>) -> Result<Value, OrgError> {
        let row = sqlx::query("SELECT file_id, source_id, status FROM ai_proposals WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(OrgError::NotFound)?;
        if row.get::<String, _>("status") != "accepted" {
            return Err(OrgError::Conflict(
                "only accepted proposals can be undone".into(),
            ));
        }
        let (file_id, source_id): (i64, i64) = (row.get("file_id"), row.get("source_id"));
        let (before, after): (Value, Value) = sqlx::query_as("SELECT before, after FROM ai_audit WHERE proposal_id = $1 AND action IN ('accept', 'auto-apply') ORDER BY id DESC LIMIT 1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| OrgError::Conflict("no audit record for this change".into()))?;
        let was = before.get("titleId").and_then(Value::as_i64);
        let applied = after.get("titleId").and_then(Value::as_i64);
        let now: Option<Option<i64>> =
            sqlx::query_scalar("SELECT title_id FROM files WHERE source_id = $1 AND id = $2")
                .bind(source_id)
                .bind(file_id)
                .fetch_optional(&self.pool)
                .await?;
        match now {
            None => return Err(OrgError::Conflict("the file no longer exists".into())),
            Some(t) if t != applied => {
                return Err(OrgError::Conflict(
                    "the file was re-matched since; nothing was changed".into(),
                ))
            }
            _ => {}
        }
        sqlx::query("UPDATE files SET title_id = $3 WHERE source_id = $1 AND id = $2")
            .bind(source_id)
            .bind(file_id)
            .bind(was)
            .execute(&self.pool)
            .await?;
        let mut removed = vec![];
        for t in after
            .get("created")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_i64)
            .rev()
        {
            let r = sqlx::query("DELETE FROM titles WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM files WHERE title_id = $1) AND NOT EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = $1)").bind(t).execute(&self.pool).await?;
            if r.rows_affected() > 0 {
                removed.push(t);
            }
        }
        let result = json!({ "titleId": was, "removed": removed });
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE ai_proposals SET status = 'undone', decided_at = now(), decided_by = $2 WHERE id = $1").bind(id).bind(actor).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO ai_audit (proposal_id, file_id, action, before, after, actor) VALUES ($1, $2, 'undo', $3, $4, $5)").bind(id).bind(file_id).bind(&after).bind(&result).bind(actor).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(json!({ "before": after, "after": result }))
    }

    pub async fn audit_log(&self, limit: i64) -> Result<Vec<Value>, AiError> {
        let rows = sqlx::query(
            "SELECT a.id, a.proposal_id, a.file_id, a.action, a.before, a.after, a.at, u.name AS actor, p.path FROM ai_audit a
             LEFT JOIN users u ON u.id = a.actor LEFT JOIN ai_proposals p ON p.id = a.proposal_id ORDER BY a.id DESC LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                json!({ "id": r.get::<i64, _>("id"), "proposalId": r.get::<Option<i64>, _>("proposal_id"), "fileId": r.get::<i64, _>("file_id"), "path": r.get::<Option<String>, _>("path"),
                        "action": r.get::<String, _>("action"), "before": r.get::<Value, _>("before"), "after": r.get::<Value, _>("after"),
                        "at": r.get::<chrono::DateTime<chrono::Utc>, _>("at"), "actor": r.get::<Option<String>, _>("actor") })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cands() -> Vec<Candidate> {
        vec![
            Candidate {
                id: 7,
                kind: "movie".into(),
                name: "Heat".into(),
                year: Some(1995),
            },
            Candidate {
                id: 9,
                kind: "show".into(),
                name: "Breaking Bad".into(),
                year: Some(2008),
            },
        ]
    }

    #[test]
    fn accepts_good_proposals() {
        let p = parse_proposal(&json!({"action": "match", "titleId": 7, "confidence": 0.93, "explanation": "Same title\nand year."}), &cands()).unwrap();
        assert_eq!(
            (p.action, p.title_id, p.title_name.as_deref()),
            (Action::Match, Some(7), Some("Heat"))
        );
        assert_eq!(p.explanation, "Same title and year.");
        let p = parse_proposal(&json!({"action": "match", "titleId": "9", "season": 2, "episode": 5, "confidence": 0.8, "explanation": "x"}), &cands()).unwrap();
        assert_eq!((p.season, p.episode), (Some(2), Some(5)));
        let p = parse_proposal(&json!({"action": "create", "kind": "episode", "show": {"name": "Severance", "year": 2022}, "season": 1, "episode": 3, "confidence": 0.7, "explanation": "x"}), &cands()).unwrap();
        assert_eq!(p.show.unwrap().name, "Severance");
        let p = parse_proposal(&json!({"action": "create", "kind": "movie", "name": "Ronin", "year": 1998, "confidence": 0.6, "explanation": "x"}), &cands()).unwrap();
        assert_eq!((p.name.as_deref(), p.year), (Some("Ronin"), Some(1998)));
        assert_eq!(
            parse_proposal(
                &json!({"action": "none", "confidence": 0.1, "explanation": "unclear"}),
                &cands()
            )
            .unwrap()
            .action,
            Action::None
        );
    }

    #[test]
    fn rejects_bad_proposals() {
        let bad = |v: Value| parse_proposal(&v, &cands()).unwrap_err();
        assert!(bad(
            json!({"action": "match", "titleId": 99, "confidence": 0.9, "explanation": "x"})
        )
        .contains("not one of the candidates"));
        assert!(bad(
            json!({"action": "match", "titleId": 9, "confidence": 0.9, "explanation": "x"})
        )
        .contains("season"));
        assert!(bad(
            json!({"action": "match", "titleId": 7, "confidence": 1.5, "explanation": "x"})
        )
        .contains("confidence"));
        assert!(
            bad(json!({"action": "match", "titleId": 7, "confidence": 0.5}))
                .contains("explanation")
        );
        assert!(
            bad(json!({"action": "delete", "confidence": 0.5, "explanation": "x"}))
                .contains("action")
        );
        assert!(bad(json!({"action": "create", "kind": "movie", "name": "X", "year": 3, "confidence": 0.5, "explanation": "x"})).contains("year"));
        assert!(bad(json!({"action": "create", "kind": "episode", "show": {"name": "X"}, "season": 1, "confidence": 0.5, "explanation": "x"})).contains("episode"));
    }

    #[test]
    fn prompt_carries_the_context() {
        let rel = json!({"kind": "Episode", "title": "Show", "season": 1, "episodes": [2], "year": null, "languages": []});
        let u: Value = serde_json::from_str(&user_prompt(
            "Movies/Show.S01E02.mkv",
            "nas",
            "misfiled",
            &rel,
            None,
            Some("Movies"),
            &cands(),
        ))
        .unwrap();
        assert_eq!(u["problem"], "misfiled");
        assert_eq!(u["parsedRelease"]["episodes"][0], 2);
        assert!(
            u["parsedRelease"].get("year").is_none()
                && u["parsedRelease"].get("languages").is_none()
        );
        assert_eq!(u["candidates"].as_array().unwrap().len(), 2);
    }
}
