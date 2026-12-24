//! Text-to-speech for AI dubbing. One client, several wire formats:
//!
//! - `openai` and `openai-compatible`: `POST {base}/audio/speech` (OpenAI, OpenRouter-style
//!   gateways, Kokoro-FastAPI, LocalAI, openedai-speech, or any separate local stack that copies
//!   the OpenAI shape);
//! - `elevenlabs`: `POST /v1/text-to-speech/{voice}`;
//! - `azure`: SSML to the Speech service's `cognitiveservices/v1`;
//! - `google`: Cloud Text-to-Speech `text:synthesize`;
//! - `piper`: Piper's own HTTP server (`POST /` with `{"text": ...}`, answers WAV).
//!
//! Every call goes through [`http::send`]-style retries with the key blanked out of errors.
//! Voice cloning is a separate hook ([`CloneVoice`]): only ElevenLabs implements it, and only
//! when the owner switched it on.

use std::time::Duration;

use base64::Engine;
use serde_json::{json, Value};

use crate::config::{Secret, Settings, TtsKind};
use crate::error::{AiError, Result};
use crate::http::{self, join_v1, Retry};

/// Speech, ready to be decoded by ffmpeg.
#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    /// File extension without the dot (`wav`, `mp3`).
    pub ext: &'static str,
}

/// One voice a provider offers.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// BCP 47 tag when the provider says (`en-US`, `ar-EG`), else empty.
    pub lang: String,
    pub gender: Option<String>,
}

pub struct TtsClient {
    http: reqwest::Client,
    kind: TtsKind,
    base: String,
    model: String,
    key: Secret,
    default_voice: String,
    region: String,
    cloning_allowed: bool,
    retry: Retry,
}

/// The two-letter part of a language tag, lower case: `ar-EG` gives `ar`.
pub fn base_lang(tag: &str) -> String {
    tag.split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// A language tag in its usual spelling: `ar_eg` gives `ar-EG`.
pub fn normalise_lang(tag: &str) -> String {
    let mut parts = tag.trim().split(['-', '_']);
    let lang = parts.next().unwrap_or("").to_ascii_lowercase();
    let rest: Vec<String> = parts
        .map(|p| {
            if p.len() == 2 {
                p.to_ascii_uppercase()
            } else {
                let mut c = p.chars();
                c.next()
                    .map(|f| f.to_ascii_uppercase().to_string() + &c.as_str().to_ascii_lowercase())
                    .unwrap_or_default()
            }
        })
        .collect();
    std::iter::once(lang)
        .chain(rest)
        .collect::<Vec<_>>()
        .join("-")
}

/// WAV bytes around 16-bit mono PCM (Google answers raw LINEAR16 with its own header; this is
/// for providers that answer bare PCM).
fn looks_like_wav(b: &[u8]) -> bool {
    b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE"
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

const OPENAI_VOICES: [&str; 11] = [
    "alloy", "ash", "ballad", "coral", "echo", "fable", "nova", "onyx", "sage", "shimmer", "verse",
];

/// A prepared HTTP request (pure, so the wire formats can be checked without a server).
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// JSON or SSML text.
    pub body: String,
    pub content_type: &'static str,
}

impl TtsClient {
    pub fn new(http: reqwest::Client, s: &Settings) -> Result<Self> {
        if !s.tts_configured() {
            return Err(AiError::NotConfigured(
                "choose a text-to-speech provider and fill in what it needs".into(),
            ));
        }
        let kind = s
            .tts
            .kind
            .ok_or_else(|| AiError::NotConfigured("no text-to-speech provider".into()))?;
        let base = if s.tts.base_url.is_empty() {
            match kind {
                TtsKind::OpenAi | TtsKind::OpenAiCompatible => "https://api.openai.com/v1",
                TtsKind::ElevenLabs => "https://api.elevenlabs.io",
                TtsKind::Azure => "",
                TtsKind::Google => "https://texttospeech.googleapis.com",
                TtsKind::Piper => "",
            }
            .to_owned()
        } else {
            s.tts.base_url.trim_end_matches('/').to_owned()
        };
        Ok(Self {
            http,
            kind,
            base,
            model: s.tts.model.clone(),
            key: s.tts_key(),
            default_voice: s.tts.voice.clone(),
            region: s.tts.region.clone(),
            cloning_allowed: s.dubbing.voice_cloning,
            retry: Retry {
                timeout: Duration::from_secs(s.timeout_secs),
                retries: s.retries,
                base: Duration::from_millis(s.retry_base_ms),
                pace: None,
            },
        })
    }

    pub fn kind(&self) -> TtsKind {
        self.kind
    }

    fn voice_or_default(&self, voice: &str) -> String {
        if !voice.trim().is_empty() {
            voice.trim().to_owned()
        } else if !self.default_voice.is_empty() {
            self.default_voice.clone()
        } else {
            match self.kind {
                TtsKind::OpenAi | TtsKind::OpenAiCompatible => "alloy".into(),
                _ => String::new(),
            }
        }
    }

    fn azure_origin(&self) -> String {
        if !self.base.is_empty() {
            self.base.clone()
        } else {
            format!("https://{}.tts.speech.microsoft.com", self.region)
        }
    }

    /// The request for one phrase (pure). `speed` is 1.0 for normal.
    pub fn prepare(&self, text: &str, voice: &str, lang: &str, speed: f32) -> Prepared {
        let voice = self.voice_or_default(voice);
        let speed = speed.clamp(0.5, 2.0);
        let mut headers: Vec<(&'static str, String)> = vec![];
        match self.kind {
            TtsKind::OpenAi | TtsKind::OpenAiCompatible => {
                if self.key.is_set() {
                    headers.push(("authorization", format!("Bearer {}", self.key.expose())));
                }
                let b = self.base.trim_end_matches('/');
                let url = if b.ends_with("/audio/speech") {
                    b.to_owned()
                } else {
                    join_v1(b, "/audio/speech")
                };
                let model = if self.model.is_empty() {
                    "tts-1"
                } else {
                    &self.model
                };
                Prepared {
                    url,
                    headers,
                    body: json!({ "model": model, "input": text, "voice": voice, "response_format": "wav", "speed": speed }).to_string(),
                    content_type: "application/json",
                }
            }
            TtsKind::ElevenLabs => {
                headers.push(("xi-api-key", self.key.expose().to_owned()));
                let model = if self.model.is_empty() {
                    "eleven_multilingual_v2"
                } else {
                    &self.model
                };
                let mut body = json!({
                    "text": text,
                    "model_id": model,
                    "voice_settings": { "speed": speed },
                });
                let l = base_lang(lang);
                if !l.is_empty() {
                    body["language_code"] = json!(l);
                }
                Prepared {
                    url: format!(
                        "{}/v1/text-to-speech/{}?output_format=mp3_44100_128",
                        self.base,
                        voice.replace(['/', '?', '#'], "")
                    ),
                    headers,
                    body: body.to_string(),
                    content_type: "application/json",
                }
            }
            TtsKind::Azure => {
                headers.push(("ocp-apim-subscription-key", self.key.expose().to_owned()));
                headers.push((
                    "x-microsoft-outputformat",
                    "riff-24khz-16bit-mono-pcm".to_owned(),
                ));
                let lang = if lang.is_empty() { "en-US" } else { lang };
                let pct = ((speed - 1.0) * 100.0).round() as i32;
                let ssml = format!(
                    "<speak version=\"1.0\" xmlns=\"http://www.w3.org/2001/10/synthesis\" xml:lang=\"{}\"><voice name=\"{}\"><prosody rate=\"{:+}%\">{}</prosody></voice></speak>",
                    xml_escape(lang),
                    xml_escape(&voice),
                    pct,
                    xml_escape(text)
                );
                Prepared {
                    url: format!("{}/cognitiveservices/v1", self.azure_origin()),
                    headers,
                    body: ssml,
                    content_type: "application/ssml+xml",
                }
            }
            TtsKind::Google => {
                headers.push(("x-goog-api-key", self.key.expose().to_owned()));
                let mut v = json!({ "languageCode": if lang.is_empty() { "en-US" } else { lang } });
                if !voice.is_empty() {
                    v["name"] = json!(voice);
                }
                Prepared {
                    url: format!("{}/v1/text:synthesize", self.base),
                    headers,
                    body: json!({
                        "input": { "text": text },
                        "voice": v,
                        "audioConfig": { "audioEncoding": "LINEAR16", "speakingRate": speed },
                    })
                    .to_string(),
                    content_type: "application/json",
                }
            }
            TtsKind::Piper => {
                if self.key.is_set() {
                    headers.push(("authorization", format!("Bearer {}", self.key.expose())));
                }
                let mut body = json!({ "text": text, "length_scale": 1.0 / speed });
                if !voice.is_empty() {
                    body["voice"] = json!(voice);
                }
                Prepared {
                    url: self.base.clone(),
                    headers,
                    body: body.to_string(),
                    content_type: "application/json",
                }
            }
        }
    }

    async fn post_bytes(&self, p: &Prepared) -> Result<Vec<u8>> {
        // `http::send` returns text; speech is binary, so this is the same loop for bytes.
        let mut attempt = 0u32;
        loop {
            let delay = self
                .retry
                .base
                .saturating_mul(1u32 << attempt.min(6))
                .min(Duration::from_secs(20));
            let mut rb = self
                .http
                .post(&p.url)
                .header("content-type", p.content_type)
                .body(p.body.clone())
                .timeout(self.retry.timeout);
            for (k, v) in &p.headers {
                rb = rb.header(*k, v);
            }
            match rb.send().await {
                Ok(res) => {
                    let status = res.status();
                    let wait = res
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.trim().parse::<u64>().ok())
                        .map(|s| Duration::from_secs(s.min(30)))
                        .unwrap_or(delay);
                    match res.bytes().await {
                        Ok(b) if status.is_success() => return Ok(b.to_vec()),
                        Ok(b) => {
                            let retryable = status.as_u16() == 429 || status.is_server_error();
                            if retryable && attempt < self.retry.retries {
                                attempt += 1;
                                tokio::time::sleep(wait).await;
                                continue;
                            }
                            return Err(AiError::Http {
                                status: status.as_u16(),
                                message: http::error_message(
                                    &String::from_utf8_lossy(&b),
                                    &self.key,
                                ),
                            });
                        }
                        Err(e) if attempt < self.retry.retries => {
                            tracing::debug!(
                                "reading the speech answer failed: {}",
                                self.key.redact(&e.without_url().to_string())
                            );
                            attempt += 1;
                            tokio::time::sleep(delay).await;
                        }
                        Err(e) => {
                            return Err(AiError::Transport(
                                self.key.redact(&e.without_url().to_string()),
                            ))
                        }
                    }
                }
                Err(e) => {
                    let transient = e.is_timeout() || e.is_connect() || e.is_request();
                    if transient && attempt < self.retry.retries {
                        attempt += 1;
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(if e.is_timeout() {
                        AiError::Timeout
                    } else {
                        AiError::Transport(self.key.redact(&e.without_url().to_string()))
                    });
                }
            }
        }
    }

    /// Say `text` in `voice` (empty = the default voice) in language `lang` (a tag such as
    /// `ar-EG`) at `speed` (1.0 = normal).
    pub async fn synthesize(
        &self,
        text: &str,
        voice: &str,
        lang: &str,
        speed: f32,
    ) -> Result<Audio> {
        if text.trim().is_empty() {
            return Err(AiError::Invalid("there is nothing to say".into()));
        }
        let p = self.prepare(text, voice, lang, speed);
        let raw = self.post_bytes(&p).await?;
        match self.kind {
            TtsKind::ElevenLabs => Ok(Audio {
                bytes: raw,
                mime: "audio/mpeg",
                ext: "mp3",
            }),
            TtsKind::Google => {
                let v: Value = serde_json::from_slice(&raw)
                    .map_err(|_| AiError::Invalid("the speech answer is not JSON".into()))?;
                let b64 = v
                    .get("audioContent")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AiError::Invalid("the speech answer has no audio".into()))?;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map_err(|_| AiError::Invalid("the speech audio is not valid base64".into()))?;
                Ok(Audio {
                    bytes,
                    mime: "audio/wav",
                    ext: "wav",
                })
            }
            _ => {
                if raw.is_empty() {
                    return Err(AiError::Invalid("the speech answer is empty".into()));
                }
                if looks_like_wav(&raw) {
                    Ok(Audio {
                        bytes: raw,
                        mime: "audio/wav",
                        ext: "wav",
                    })
                } else if raw.starts_with(b"ID3") || raw.starts_with(&[0xFF, 0xFB]) {
                    Ok(Audio {
                        bytes: raw,
                        mime: "audio/mpeg",
                        ext: "mp3",
                    })
                } else {
                    // a JSON error body with a 200, or something else we cannot play
                    let msg = http::error_message(&String::from_utf8_lossy(&raw), &self.key);
                    Err(AiError::Invalid(format!(
                        "the speech answer is not audio: {msg}"
                    )))
                }
            }
        }
    }

    async fn get_json(&self, url: &str, extra: &[(&'static str, String)]) -> Result<Value> {
        let text = http::send(
            || {
                let mut rb = self.http.get(url);
                for (k, v) in extra {
                    rb = rb.header(*k, v);
                }
                rb
            },
            &self.retry,
            &self.key,
        )
        .await?;
        serde_json::from_str(&text)
            .map_err(|_| AiError::Invalid("the voice list is not JSON".into()))
    }

    /// The voices for language `lang` (a tag; empty = all). Providers that cannot list voices
    /// give what is known (OpenAI's fixed set) or an empty list.
    pub async fn voices(&self, lang: &str) -> Result<Vec<Voice>> {
        let want = base_lang(lang);
        let keep = |v: &Voice| want.is_empty() || v.lang.is_empty() || base_lang(&v.lang) == want;
        let mut out: Vec<Voice> = match self.kind {
            TtsKind::OpenAi => OPENAI_VOICES
                .iter()
                .map(|n| Voice {
                    id: (*n).into(),
                    name: (*n).into(),
                    lang: String::new(),
                    gender: None,
                })
                .collect(),
            TtsKind::OpenAiCompatible => {
                let b = self.base.trim_end_matches('/');
                let url = join_v1(b.trim_end_matches("/audio/speech"), "/audio/voices");
                let mut h = vec![];
                if self.key.is_set() {
                    h.push(("authorization", format!("Bearer {}", self.key.expose())));
                }
                match self.get_json(&url, &h).await {
                    Ok(v) => parse_simple_voices(&v),
                    Err(_) => vec![],
                }
            }
            TtsKind::ElevenLabs => {
                let v = self
                    .get_json(
                        &format!("{}/v1/voices", self.base),
                        &[("xi-api-key", self.key.expose().to_owned())],
                    )
                    .await?;
                v.get("voices")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| {
                                let id = x.get("voice_id")?.as_str()?.to_owned();
                                Some(Voice {
                                    name: x
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .unwrap_or(&id)
                                        .to_owned(),
                                    id,
                                    // ElevenLabs voices are multilingual
                                    lang: String::new(),
                                    gender: x
                                        .pointer("/labels/gender")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            }
            TtsKind::Azure => {
                let v = self
                    .get_json(
                        &format!("{}/cognitiveservices/voices/list", self.azure_origin()),
                        &[("ocp-apim-subscription-key", self.key.expose().to_owned())],
                    )
                    .await?;
                v.as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| {
                                let id = x.get("ShortName")?.as_str()?.to_owned();
                                Some(Voice {
                                    name: x
                                        .get("LocalName")
                                        .and_then(Value::as_str)
                                        .unwrap_or(&id)
                                        .to_owned(),
                                    lang: x
                                        .get("Locale")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_owned(),
                                    gender: x
                                        .get("Gender")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                    id,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            }
            TtsKind::Google => {
                let mut url = format!("{}/v1/voices", self.base);
                if !lang.is_empty() {
                    url.push_str(&format!("?languageCode={}", normalise_lang(lang)));
                }
                let v = self
                    .get_json(&url, &[("x-goog-api-key", self.key.expose().to_owned())])
                    .await?;
                v.get("voices")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| {
                                let id = x.get("name")?.as_str()?.to_owned();
                                let lang = x
                                    .get("languageCodes")
                                    .and_then(Value::as_array)
                                    .and_then(|l| l.first())
                                    .and_then(Value::as_str)?
                                    .to_owned();
                                Some(Voice {
                                    name: id.clone(),
                                    lang,
                                    gender: x
                                        .get("ssmlGender")
                                        .and_then(Value::as_str)
                                        .map(|g| g.to_ascii_lowercase()),
                                    id,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            }
            TtsKind::Piper => {
                let url = format!("{}/voices", self.base.trim_end_matches('/'));
                match self.get_json(&url, &[]).await {
                    Ok(v) => parse_simple_voices(&v),
                    Err(_) => vec![],
                }
            }
        };
        out.retain(keep);
        Ok(out)
    }
}

/// A list of ids, `{"voices": [...]}` or an object keyed by voice id. Piper names look like
/// `en_US-lessac-medium`: the part before the first dash is the language.
fn parse_simple_voices(v: &Value) -> Vec<Voice> {
    let list = v.get("voices").unwrap_or(v);
    let ids: Vec<(String, Option<String>)> = match list {
        Value::Array(a) => a
            .iter()
            .filter_map(|x| match x {
                Value::String(s) => Some((s.clone(), None)),
                Value::Object(o) => {
                    let id = o
                        .get("id")
                        .or_else(|| o.get("name"))
                        .and_then(Value::as_str)?
                        .to_owned();
                    let lang = o
                        .get("language")
                        .or_else(|| o.get("lang"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    Some((id, lang))
                }
                _ => None,
            })
            .collect(),
        Value::Object(o) => o.keys().map(|k| (k.clone(), None)).collect(),
        _ => vec![],
    };
    ids.into_iter()
        .map(|(id, lang)| {
            let lang = lang.unwrap_or_else(|| {
                id.split('-')
                    .next()
                    .filter(|p| {
                        p.len() >= 2
                            && p.len() <= 5
                            && p.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
                    })
                    .map(normalise_lang)
                    .unwrap_or_default()
            });
            Voice {
                name: id.clone(),
                id,
                lang,
                gender: None,
            }
        })
        .collect()
}

/// Cloning a voice from recorded samples, so a dub can sound like the actor.
#[allow(async_fn_in_trait)]
pub trait CloneVoice {
    /// Make a voice from `samples` (audio files) and return its id.
    async fn clone_voice(&self, name: &str, samples: &[Vec<u8>]) -> Result<String>;
    /// Remove a voice made by [`CloneVoice::clone_voice`].
    async fn delete_voice(&self, id: &str) -> Result<()>;
}

/// The multipart body of an upload: text fields, then the files as `(field, file name, bytes)`.
fn multipart(
    boundary: &str,
    fields: &[(&str, &str)],
    files: &[(&str, String, &Vec<u8>)],
) -> Vec<u8> {
    let mut body = Vec::new();
    for (k, v) in fields {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    for (field, name, bytes) in files {
        let mime = if looks_like_wav(bytes) {
            "audio/wav"
        } else {
            "audio/mpeg"
        };
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: {mime}\r\n\r\n").as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

impl TtsClient {
    /// Whether this provider can make a voice from a sample: ElevenLabs (instant voice cloning),
    /// or an OpenAI-compatible server that has the custom-voices route `POST /audio/voices`
    /// (a local cloning model behind such a server).
    pub fn can_clone(&self) -> bool {
        matches!(self.kind, TtsKind::ElevenLabs | TtsKind::OpenAiCompatible)
    }

    fn clone_ready(&self) -> Result<()> {
        if !self.can_clone() {
            return Err(AiError::Other(format!(
                "voice cloning is not supported by {}",
                self.kind.as_str()
            )));
        }
        if !self.cloning_allowed {
            return Err(AiError::Other(
                "voice cloning is switched off in the dubbing settings".into(),
            ));
        }
        Ok(())
    }

    /// The voices route of an OpenAI-compatible server (`.../v1/audio/voices`).
    fn voices_url(&self) -> String {
        let b = self.base.trim_end_matches('/');
        let b = b.strip_suffix("/audio/speech").unwrap_or(b);
        join_v1(b, "/audio/voices")
    }

    fn authorised(&self, r: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if self.kind == TtsKind::ElevenLabs {
            r.header("xi-api-key", self.key.expose())
        } else if self.key.is_set() {
            r.header("authorization", format!("Bearer {}", self.key.expose()))
        } else {
            r
        }
    }
}

impl CloneVoice for TtsClient {
    async fn clone_voice(&self, name: &str, samples: &[Vec<u8>]) -> Result<String> {
        self.clone_ready()?;
        if samples.is_empty() {
            return Err(AiError::Invalid("voice cloning needs a sample".into()));
        }
        let boundary = format!("tachyon{}", hex::encode(rand::random::<[u8; 12]>()));
        let ext = |b: &Vec<u8>| if looks_like_wav(b) { "wav" } else { "mp3" };
        let (url, body) = if self.kind == TtsKind::ElevenLabs {
            let files: Vec<_> = samples
                .iter()
                .enumerate()
                .map(|(i, s)| ("files", format!("sample{i}.{}", ext(s)), s))
                .collect();
            (
                format!("{}/v1/voices/add", self.base),
                multipart(&boundary, &[("name", name)], &files),
            )
        } else {
            // the first sample is the reference (these servers take one)
            let files = [(
                "audio_sample",
                format!("sample.{}", ext(&samples[0])),
                &samples[0],
            )];
            (
                self.voices_url(),
                multipart(&boundary, &[("name", name)], &files),
            )
        };
        let ctype = format!("multipart/form-data; boundary={boundary}");
        let text = http::send(
            || {
                self.authorised(
                    self.http
                        .post(&url)
                        .header("content-type", ctype.as_str())
                        .body(body.clone()),
                )
            },
            &self.retry,
            &self.key,
        )
        .await?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|_| AiError::Invalid("the cloning answer is not JSON".into()))?;
        ["voice_id", "id", "name"]
            .iter()
            .find_map(|k| v.get(*k).and_then(Value::as_str))
            .map(str::to_owned)
            .ok_or_else(|| AiError::Invalid("the cloning answer has no voice id".into()))
    }

    async fn delete_voice(&self, id: &str) -> Result<()> {
        if !self.can_clone() {
            return Ok(());
        }
        let id = id.replace(['/', '?', '#'], "");
        let url = if self.kind == TtsKind::ElevenLabs {
            format!("{}/v1/voices/{id}", self.base)
        } else {
            format!("{}/{id}", self.voices_url())
        };
        http::send(
            || self.authorised(self.http.delete(&url)),
            &self.retry,
            &self.key,
        )
        .await
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags() {
        assert_eq!(base_lang("ar-EG"), "ar");
        assert_eq!(normalise_lang("ar_eg"), "ar-EG");
        assert_eq!(normalise_lang("zh-hant-tw"), "zh-Hant-TW");
        assert_eq!(normalise_lang("EN"), "en");
    }

    #[test]
    fn voice_lists_parse() {
        let v = parse_simple_voices(&json!({"voices": ["af_bella", "en_US-lessac-medium"]}));
        assert_eq!(v[1].lang, "en-US");
        let v = parse_simple_voices(&json!({"ar_JO-kareem-medium": {}, "de_DE-thorsten-low": {}}));
        assert!(v.iter().any(|x| x.lang == "ar-JO"));
    }
}
