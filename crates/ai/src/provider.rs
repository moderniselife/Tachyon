//! Language-model providers: the Anthropic Messages API, OpenAI Chat Completions, and anything
//! compatible with either through a base URL (LM Studio, Ollama's `/v1`, OpenRouter, vLLM).

use std::time::Duration;

use serde_json::{json, Value};

use crate::config::{default_base, LlmKind, Secret, Settings};
use crate::error::{AiError, Result};
use crate::http::{self, join_v1, Retry};

pub const ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Debug, Clone)]
pub struct LlmRequest<'a> {
    pub system: &'a str,
    pub user: &'a str,
    pub max_tokens: u32,
    /// The answer must be one JSON value (asked for in JSON mode where the API has one).
    pub json: bool,
    /// JPEG pictures shown to the model before the text (empty for most requests).
    pub images: &'a [Vec<u8>],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub text: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

pub struct LlmClient {
    http: reqwest::Client,
    kind: LlmKind,
    base: String,
    model: String,
    key: Secret,
    retry: Retry,
}

/// A request ready to send: URL, headers and JSON body.
#[derive(Debug, Clone)]
pub struct Built {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Value,
}

impl LlmClient {
    pub fn new(http: reqwest::Client, s: &Settings) -> Result<Self> {
        if !s.llm_configured() {
            return Err(AiError::NotConfigured(
                "choose a provider, a model and an API key (or a base URL)".into(),
            ));
        }
        Self::with(http, s, &s.llm)
    }

    /// A client for the model generated posters use: their own if set up, else the main one.
    pub fn for_posters(http: reqwest::Client, s: &Settings) -> Result<Self> {
        let l = s.poster_llm_effective().ok_or_else(|| {
            AiError::NotConfigured("no language model is set up for posters".into())
        })?;
        Self::with(http, s, l)
    }

    fn with(http: reqwest::Client, s: &Settings, l: &crate::config::LlmSettings) -> Result<Self> {
        let kind = l
            .kind
            .ok_or_else(|| AiError::NotConfigured("no provider".into()))?;
        let base = if l.base_url.is_empty() {
            default_base(kind).to_owned()
        } else {
            l.base_url.clone()
        };
        Ok(Self {
            http,
            kind,
            base,
            model: l.model.clone(),
            key: l.api_key.clone(),
            retry: Retry {
                timeout: Duration::from_secs(s.timeout_secs),
                retries: s.retries,
                base: Duration::from_millis(s.retry_base_ms),
                pace: None,
            },
        })
    }

    /// Report push-backs and rate-limit headers to `pace`.
    pub fn paced(mut self, pace: std::sync::Arc<crate::pacer::Pacer>) -> Self {
        self.retry.pace = Some(pace);
        self
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    /// The HTTP request for `req` (pure: no network).
    pub fn build(&self, req: &LlmRequest<'_>) -> Built {
        if self.kind.is_anthropic() {
            let b = self.base.trim_end_matches('/');
            let url = if b.ends_with("/v1") {
                format!("{b}/messages")
            } else {
                format!("{b}/v1/messages")
            };
            let mut headers = vec![("anthropic-version", ANTHROPIC_VERSION.to_owned())];
            if self.key.is_set() {
                headers.push(("x-api-key", self.key.expose().to_owned()));
            }
            let content = if req.images.is_empty() {
                json!(req.user)
            } else {
                let mut parts: Vec<Value> = req.images.iter().map(|j| json!({ "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": b64(j) } })).collect();
                parts.push(json!({ "type": "text", "text": req.user }));
                Value::Array(parts)
            };
            let mut body = json!({
                "model": self.model,
                "max_tokens": req.max_tokens,
                "messages": [{ "role": "user", "content": content }],
            });
            if !req.system.is_empty() {
                body["system"] = json!(req.system);
            }
            Built { url, headers, body }
        } else {
            let url = if self
                .base
                .trim_end_matches('/')
                .ends_with("/chat/completions")
            {
                self.base.clone()
            } else {
                join_v1(&self.base, "/chat/completions")
            };
            let mut headers = vec![];
            if self.key.is_set() {
                headers.push(("authorization", format!("Bearer {}", self.key.expose())));
            }
            let mut messages = vec![];
            if !req.system.is_empty() {
                messages.push(json!({ "role": "system", "content": req.system }));
            }
            if req.images.is_empty() {
                messages.push(json!({ "role": "user", "content": req.user }));
            } else {
                let mut parts: Vec<Value> = req.images.iter().map(|j| json!({ "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{}", b64(j)) } })).collect();
                parts.push(json!({ "type": "text", "text": req.user }));
                messages.push(json!({ "role": "user", "content": parts }));
            }
            let mut body = json!({ "model": self.model, "messages": messages });
            if self.kind == LlmKind::OpenAi {
                // newer OpenAI models reject max_tokens
                body["max_completion_tokens"] = json!(req.max_tokens);
                if req.json {
                    body["response_format"] = json!({ "type": "json_object" });
                }
            } else {
                body["max_tokens"] = json!(req.max_tokens);
            }
            Built { url, headers, body }
        }
    }

    /// The text and token counts of a provider's answer (pure).
    pub fn parse(&self, v: &Value) -> Result<Completion> {
        if self.kind.is_anthropic() {
            let text: String = v
                .get("content")
                .and_then(Value::as_array)
                .map(|parts| {
                    parts
                        .iter()
                        .filter(|p| {
                            p.get("type").and_then(Value::as_str).unwrap_or("text") == "text"
                        })
                        .filter_map(|p| p.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("")
                })
                .unwrap_or_default();
            if text.is_empty() {
                // Say why: a refusal, running out of tokens (thinking can use them all), …
                let stop = v
                    .get("stop_reason")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                let kinds: Vec<&str> = v
                    .get("content")
                    .and_then(Value::as_array)
                    .map(|p| {
                        p.iter()
                            .filter_map(|x| x.get("type").and_then(Value::as_str))
                            .collect()
                    })
                    .unwrap_or_default();
                return Err(AiError::Invalid(format!(
                    "the answer has no text (stop reason {stop}, blocks {kinds:?})"
                )));
            }
            let u = v.get("usage");
            let n = |k: &str| {
                u.and_then(|u| u.get(k))
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
            };
            Ok(Completion {
                text,
                input_tokens: n("input_tokens"),
                output_tokens: n("output_tokens"),
            })
        } else {
            let msg = v.pointer("/choices/0/message/content");
            let text = match msg {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(parts)) => parts
                    .iter()
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join(""),
                _ => String::new(),
            };
            if text.trim().is_empty() {
                return Err(AiError::Invalid("the answer has no text".into()));
            }
            let u = v.get("usage");
            let n = |k: &str| {
                u.and_then(|u| u.get(k))
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
            };
            Ok(Completion {
                text,
                input_tokens: n("prompt_tokens"),
                output_tokens: n("completion_tokens"),
            })
        }
    }

    pub async fn complete(&self, req: &LlmRequest<'_>) -> Result<Completion> {
        match self.complete_once(req).await {
            // Models that think before answering can spend a small budget on thinking alone:
            // give them room once, rather than fail.
            Err(AiError::Invalid(m))
                if self.kind.is_anthropic()
                    && m.contains("max_tokens")
                    && m.contains("thinking") =>
            {
                let more = LlmRequest {
                    max_tokens: req.max_tokens.saturating_mul(4).saturating_add(4096),
                    ..*req
                };
                self.complete_once(&more).await
            }
            r => r,
        }
    }

    async fn complete_once(&self, req: &LlmRequest<'_>) -> Result<Completion> {
        let built = self.build(req);
        let body = built.body.to_string();
        let text = http::send(
            || {
                let mut rb = self
                    .http
                    .post(&built.url)
                    .header("content-type", "application/json");
                for (k, v) in &built.headers {
                    rb = rb.header(*k, v.as_str());
                }
                rb.body(body.clone())
            },
            &self.retry,
            &self.key,
        )
        .await?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|_| AiError::Invalid("the provider's answer is not JSON".into()))?;
        self.parse(&v)
    }
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{apply_update, FileConfig};

    fn client(kind: &str, base: &str) -> LlmClient {
        let v = apply_update(None, &json!({"llm": {"provider": kind, "baseUrl": base, "model": "m1", "apiKey": "sk-test-key"}})).unwrap();
        LlmClient::new(
            reqwest::Client::new(),
            &Settings::build(&FileConfig::default(), Some(&v)),
        )
        .unwrap()
    }

    #[test]
    fn anthropic_shape() {
        let c = client("anthropic", "");
        let b = c.build(&LlmRequest {
            system: "sys",
            user: "hi",
            max_tokens: 100,
            json: true,
            images: &[],
        });
        assert_eq!(b.url, "https://api.anthropic.com/v1/messages");
        assert!(
            b.headers.contains(&("x-api-key", "sk-test-key".into()))
                && b.headers
                    .contains(&("anthropic-version", "2023-06-01".into()))
        );
        assert_eq!(b.body["system"], "sys");
        assert_eq!(b.body["messages"][0]["content"], "hi");
        let pics = [vec![1u8, 2, 3]];
        let with = c.build(&LlmRequest {
            system: "sys",
            user: "hi",
            max_tokens: 100,
            json: true,
            images: &pics,
        });
        assert_eq!(
            with.body["messages"][0]["content"][0]["source"]["data"],
            "AQID"
        );
        assert_eq!(with.body["messages"][0]["content"][1]["text"], "hi");
        assert_eq!(b.body["max_tokens"], 100);
        let c = client("anthropic-compatible", "https://openrouter.example/api/v1");
        assert_eq!(
            c.build(&LlmRequest {
                system: "",
                user: "x",
                max_tokens: 1,
                json: false,
                images: &[]
            })
            .url,
            "https://openrouter.example/api/v1/messages"
        );
    }

    #[test]
    fn openai_shapes() {
        let c = client("openai", "");
        let b = c.build(&LlmRequest {
            system: "sys",
            user: "hi",
            max_tokens: 100,
            json: true,
            images: &[],
        });
        assert_eq!(b.url, "https://api.openai.com/v1/chat/completions");
        assert!(b
            .headers
            .contains(&("authorization", "Bearer sk-test-key".into())));
        assert_eq!(b.body["messages"][0]["role"], "system");
        assert_eq!(b.body["max_completion_tokens"], 100);
        assert_eq!(b.body["response_format"]["type"], "json_object");
        let c = client("openai-compatible", "http://localhost:1234");
        let b = c.build(&LlmRequest {
            system: "s",
            user: "u",
            max_tokens: 7,
            json: true,
            images: &[],
        });
        let pics = [vec![1u8, 2, 3]];
        let with = c.build(&LlmRequest {
            system: "s",
            user: "u",
            max_tokens: 7,
            json: true,
            images: &pics,
        });
        let last = with.body["messages"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(
            last["content"][0]["image_url"]["url"],
            "data:image/jpeg;base64,AQID"
        );
        assert_eq!(last["content"][1]["text"], "u");
        assert_eq!(b.url, "http://localhost:1234/v1/chat/completions");
        assert_eq!(b.body["max_tokens"], 7);
        assert!(b.body.get("response_format").is_none());
        assert_eq!(
            client("openai-compatible", "http://localhost:11434/v1/")
                .build(&LlmRequest {
                    system: "",
                    user: "u",
                    max_tokens: 1,
                    json: false,
                    images: &[]
                })
                .url,
            "http://localhost:11434/v1/chat/completions"
        );
    }

    #[test]
    fn parses_answers() {
        let a = client("anthropic", "");
        let r = a.parse(&json!({"content": [{"type": "text", "text": "hel"}, {"type": "text", "text": "lo"}], "usage": {"input_tokens": 12, "output_tokens": 3}})).unwrap();
        assert_eq!(
            (r.text.as_str(), r.input_tokens, r.output_tokens),
            ("hello", 12, 3)
        );
        assert!(a.parse(&json!({"content": []})).is_err());
        let o = client("openai", "");
        let r = o.parse(&json!({"choices": [{"message": {"content": "yo"}}], "usage": {"prompt_tokens": 5, "completion_tokens": 1}})).unwrap();
        assert_eq!(
            (r.text.as_str(), r.input_tokens, r.output_tokens),
            ("yo", 5, 1)
        );
        assert!(o.parse(&json!({"choices": []})).is_err());
    }
}
