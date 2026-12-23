//! Speech-to-text: OpenAI-compatible `/v1/audio/transcriptions` (Whisper, `verbose_json` with
//! segments) or a local whisper.cpp server (`/inference`). Anthropic has no speech-to-text API.

use std::time::Duration;

use serde_json::Value;

use crate::config::{Secret, Settings, SttKind};
use crate::error::{AiError, Result};
use crate::http::{self, join_v1, Retry};

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transcript {
    pub segments: Vec<Segment>,
    /// The language the provider heard (as it reports it: `english` or `en`).
    pub language: Option<String>,
}

pub struct SttClient {
    http: reqwest::Client,
    kind: SttKind,
    base: String,
    model: String,
    key: Secret,
    language: String,
    retry: Retry,
}

/// A `multipart/form-data` body.
pub fn multipart(
    boundary: &str,
    fields: &[(&str, String)],
    file_field: &str,
    filename: &str,
    mime: &str,
    data: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 1024);
    for (k, v) in fields {
        out.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{file_field}\"; filename=\"{filename}\"\r\nContent-Type: {mime}\r\n\r\n").as_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

/// Segments from a `verbose_json` answer; a bare `text` becomes one segment of `fallback_secs`.
pub fn parse_transcript(v: &Value, fallback_secs: f64) -> Result<Transcript> {
    let language = v
        .get("language")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|l| !l.is_empty());
    let mut segments = vec![];
    if let Some(list) = v.get("segments").and_then(Value::as_array) {
        for s in list {
            let (Some(start), Some(end)) = (
                s.get("start").and_then(Value::as_f64),
                s.get("end").and_then(Value::as_f64),
            ) else {
                continue;
            };
            let text = s
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            segments.push(Segment { start, end, text });
        }
    } else if let Some(t) = v.get("text").and_then(Value::as_str) {
        if !t.trim().is_empty() {
            segments.push(Segment {
                start: 0.0,
                end: fallback_secs,
                text: t.trim().to_owned(),
            });
        }
    } else {
        return Err(AiError::Invalid(
            "the transcription answer has neither segments nor text".into(),
        ));
    }
    Ok(Transcript { segments, language })
}

impl SttClient {
    pub fn new(http: reqwest::Client, s: &Settings) -> Result<Self> {
        if !s.stt_configured() {
            return Err(AiError::NotConfigured(
                "choose a speech-to-text provider (OpenAI-compatible or whisper.cpp)".into(),
            ));
        }
        let kind = s
            .stt
            .kind
            .ok_or_else(|| AiError::NotConfigured("no speech-to-text provider".into()))?;
        let base = if s.stt.base_url.is_empty() {
            "https://api.openai.com/v1".to_owned()
        } else {
            s.stt.base_url.clone()
        };
        Ok(Self {
            http,
            kind,
            base,
            model: if s.stt.model.is_empty() {
                "whisper-1".into()
            } else {
                s.stt.model.clone()
            },
            key: s.stt_key(),
            language: s.stt.language.clone(),
            retry: Retry {
                timeout: Duration::from_secs(s.stt_timeout_secs),
                retries: s.retries,
                base: Duration::from_millis(s.retry_base_ms),
                pace: None,
            },
        })
    }

    /// URL and form fields for one request (pure).
    pub fn build(&self, language: Option<&str>) -> (String, Vec<(&'static str, String)>) {
        let lang = language
            .map(str::to_owned)
            .or_else(|| Some(self.language.clone()).filter(|l| !l.is_empty()));
        match self.kind {
            SttKind::WhisperCpp => {
                let b = self.base.trim_end_matches('/');
                let url = if b.ends_with("/inference") {
                    b.to_owned()
                } else {
                    format!("{b}/inference")
                };
                let mut f = vec![
                    ("response_format", "verbose_json".to_owned()),
                    ("temperature", "0.0".to_owned()),
                ];
                f.push(("language", lang.unwrap_or_else(|| "auto".into())));
                (url, f)
            }
            _ => {
                let b = self.base.trim_end_matches('/');
                let url = if b.ends_with("/audio/transcriptions") {
                    b.to_owned()
                } else {
                    join_v1(b, "/audio/transcriptions")
                };
                let mut f = vec![
                    ("model", self.model.clone()),
                    ("response_format", "verbose_json".to_owned()),
                    ("timestamp_granularities[]", "segment".to_owned()),
                    ("temperature", "0".to_owned()),
                ];
                if let Some(l) = lang {
                    f.push(("language", l));
                }
                (url, f)
            }
        }
    }

    /// Transcribe a WAV (or other audio) file; times are relative to its start.
    pub async fn transcribe(
        &self,
        audio: &[u8],
        filename: &str,
        mime: &str,
        language: Option<&str>,
        secs: f64,
    ) -> Result<Transcript> {
        let (url, fields) = self.build(language);
        let boundary = format!("tachyon{}", hex::encode(rand::random::<[u8; 12]>()));
        let body = multipart(&boundary, &fields, "file", filename, mime, audio);
        let ctype = format!("multipart/form-data; boundary={boundary}");
        let text = http::send(
            || {
                let mut rb = self
                    .http
                    .post(&url)
                    .header("content-type", ctype.as_str())
                    .body(body.clone());
                if self.key.is_set() {
                    rb = rb.header("authorization", format!("Bearer {}", self.key.expose()));
                }
                rb
            },
            &self.retry,
            &self.key,
        )
        .await?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|_| AiError::Invalid("the transcription answer is not JSON".into()))?;
        parse_transcript(&v, secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FileConfig;
    use serde_json::json;

    #[test]
    fn multipart_layout() {
        let b = multipart(
            "XX",
            &[("model", "whisper-1".into())],
            "file",
            "a.wav",
            "audio/wav",
            b"RIFF",
        );
        let s = String::from_utf8(b).unwrap();
        assert!(s.starts_with(
            "--XX\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nwhisper-1\r\n"
        ));
        assert!(s.contains("name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFF\r\n--XX--\r\n"));
    }

    #[test]
    fn parses_segments_and_plain_text() {
        let t = parse_transcript(&json!({"language": "english", "segments": [{"start": 0.0, "end": 2.5, "text": " Hello. "}, {"start": 2.5, "end": 4.0, "text": "There."}]}), 10.0).unwrap();
        assert_eq!(t.segments.len(), 2);
        assert_eq!(
            t.segments[0],
            Segment {
                start: 0.0,
                end: 2.5,
                text: "Hello.".into()
            }
        );
        assert_eq!(t.language.as_deref(), Some("english"));
        let t = parse_transcript(&json!({"text": "just text"}), 7.0).unwrap();
        assert_eq!(
            t.segments,
            vec![Segment {
                start: 0.0,
                end: 7.0,
                text: "just text".into()
            }]
        );
        assert!(parse_transcript(&json!({"nope": 1}), 1.0).is_err());
    }

    #[test]
    fn urls_for_each_kind() {
        let mk = |kind: &str, base: &str| {
            let v = crate::config::apply_update(None, &json!({"stt": {"provider": kind, "baseUrl": base, "model": "whisper-1", "apiKey": "k"}})).unwrap();
            SttClient::new(
                reqwest::Client::new(),
                &Settings::build(&FileConfig::default(), Some(&v)),
            )
            .unwrap()
        };
        assert_eq!(
            mk("openai", "").build(Some("en")).0,
            "https://api.openai.com/v1/audio/transcriptions"
        );
        assert_eq!(
            mk("whisper-cpp", "http://127.0.0.1:8080").build(None).0,
            "http://127.0.0.1:8080/inference"
        );
        let (_, f) = mk("openai-compatible", "http://localhost:9000").build(Some("de"));
        assert!(
            f.contains(&("language", "de".into()))
                && f.contains(&("response_format", "verbose_json".into()))
        );
    }
}
