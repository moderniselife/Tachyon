//! Provider request/response shapes against mock HTTP servers: Anthropic, OpenAI, compatible
//! endpoints, retries on 429/5xx, error mapping, speech-to-text, and that keys never leak.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use tachyon_ai::config::{apply_update, FileConfig, Settings};
use tachyon_ai::provider::{LlmClient, LlmRequest};
use tachyon_ai::stt::SttClient;
use tachyon_ai::AiError;

#[derive(Default)]
struct Seen {
    headers: Vec<HeaderMap>,
    bodies: Vec<Vec<u8>>,
}

#[derive(Clone)]
struct Mock {
    seen: Arc<Mutex<Seen>>,
    calls: Arc<AtomicUsize>,
    /// (status, body, retry-after) per call number (0-based); the last entry repeats.
    script: Arc<Vec<(u16, Value)>>,
}

async fn handle(
    State(m): State<Mock>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> (StatusCode, HeaderMap, Json<Value>) {
    let n = m.calls.fetch_add(1, Ordering::SeqCst);
    {
        let mut s = m.seen.lock().unwrap();
        s.headers.push(headers);
        s.bodies.push(body.to_vec());
    }
    let (status, v) = m.script.get(n).or(m.script.last()).cloned().unwrap();
    let mut h = HeaderMap::new();
    if status == 429 {
        h.insert("retry-after", "0".parse().unwrap());
    }
    (StatusCode::from_u16(status).unwrap(), h, Json(v))
}

async fn serve(script: Vec<(u16, Value)>) -> (String, Mock) {
    let m = Mock {
        seen: Default::default(),
        calls: Default::default(),
        script: Arc::new(script),
    };
    let app = Router::new()
        .route("/v1/messages", post(handle))
        .route("/v1/chat/completions", post(handle))
        .route("/v1/audio/transcriptions", post(handle))
        .route("/inference", post(handle))
        .with_state(m.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}"), m)
}

fn settings(body: Value) -> Settings {
    let mut b = body;
    b["retries"] = json!(2);
    Settings::build(
        &FileConfig::default(),
        Some(&apply_update(None, &b).unwrap()),
    )
}

fn llm(s: &Settings) -> LlmClient {
    LlmClient::new(reqwest::Client::new(), s).unwrap()
}

fn fast(mut s: Settings) -> Settings {
    s.retry_base_ms = 1;
    s
}

const REQ: LlmRequest<'static> = LlmRequest {
    system: "be brief",
    user: "say ok",
    max_tokens: 50,
    json: false,
    images: &[],
};

#[tokio::test]
async fn anthropic_round_trip() {
    let (base, m) = serve(vec![(200, json!({"content": [{"type": "text", "text": "ok"}], "usage": {"input_tokens": 9, "output_tokens": 2}}))]).await;
    let s = fast(settings(
        json!({"llm": {"provider": "anthropic-compatible", "baseUrl": base, "model": "claude-sonnet-4-5", "apiKey": "sk-ant-abc"}}),
    ));
    let c = llm(&s).complete(&REQ).await.unwrap();
    assert_eq!(
        (c.text.as_str(), c.input_tokens, c.output_tokens),
        ("ok", 9, 2)
    );
    let seen = m.seen.lock().unwrap();
    assert_eq!(seen.headers[0]["x-api-key"], "sk-ant-abc");
    assert_eq!(seen.headers[0]["anthropic-version"], "2023-06-01");
    let body: Value = serde_json::from_slice(&seen.bodies[0]).unwrap();
    assert_eq!(body["model"], "claude-sonnet-4-5");
    assert_eq!(body["system"], "be brief");
    assert_eq!(
        body["messages"][0],
        json!({"role": "user", "content": "say ok"})
    );
    assert_eq!(body["max_tokens"], 50);
}

#[tokio::test]
async fn openai_round_trip_and_keyless_compatible() {
    let ok = json!({"choices": [{"message": {"content": "ok"}}], "usage": {"prompt_tokens": 4, "completion_tokens": 1}});
    let (base, m) = serve(vec![(200, ok.clone())]).await;
    let s = fast(settings(
        json!({"llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "qwen2.5", "apiKey": "lm-key"}}),
    ));
    let c = llm(&s)
        .complete(&LlmRequest { json: true, ..REQ })
        .await
        .unwrap();
    assert_eq!((c.input_tokens, c.output_tokens), (4, 1));
    {
        let seen = m.seen.lock().unwrap();
        assert_eq!(seen.headers[0]["authorization"], "Bearer lm-key");
        let body: Value = serde_json::from_slice(&seen.bodies[0]).unwrap();
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["max_tokens"], 50);
        assert!(
            body.get("response_format").is_none(),
            "compatible endpoints get no JSON mode"
        );
    }
    // Ollama / LM Studio need no key, and a bare host gets /v1
    let (base, m) = serve(vec![(200, ok)]).await;
    let s = fast(settings(
        json!({"llm": {"provider": "openai-compatible", "baseUrl": base, "model": "llama3"}}),
    ));
    llm(&s).complete(&REQ).await.unwrap();
    assert!(m.seen.lock().unwrap().headers[0]
        .get("authorization")
        .is_none());
}

#[tokio::test]
async fn retries_429_and_server_errors_then_succeeds() {
    let ok = json!({"content": [{"type": "text", "text": "fine"}], "usage": {}});
    let (base, m) = serve(vec![
        (429, json!({"error": {"message": "slow down"}})),
        (529, json!({"error": {"message": "overloaded"}})),
        (200, ok),
    ])
    .await;
    let s = fast(settings(
        json!({"llm": {"provider": "anthropic-compatible", "baseUrl": base, "model": "m", "apiKey": "k"}}),
    ));
    let c = llm(&s).complete(&REQ).await.unwrap();
    assert_eq!(c.text, "fine");
    assert_eq!(m.calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn gives_up_after_the_retries_and_reports_the_provider_message() {
    let (base, m) = serve(vec![(
        429,
        json!({"error": {"message": "rate limit reached"}}),
    )])
    .await;
    let s = fast(settings(
        json!({"llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": "k"}}),
    ));
    match llm(&s).complete(&REQ).await.unwrap_err() {
        AiError::Http { status, message } => {
            assert_eq!((status, message.as_str()), (429, "rate limit reached"))
        }
        e => panic!("{e:?}"),
    }
    assert_eq!(m.calls.load(Ordering::SeqCst), 3, "one try and two retries");
}

#[tokio::test]
async fn client_errors_are_not_retried() {
    let (base, m) = serve(vec![(
        401,
        json!({"error": {"message": "invalid x-api-key"}}),
    )])
    .await;
    let s = fast(settings(
        json!({"llm": {"provider": "anthropic-compatible", "baseUrl": base, "model": "m", "apiKey": "k"}}),
    ));
    assert!(matches!(
        llm(&s).complete(&REQ).await.unwrap_err(),
        AiError::Http { status: 401, .. }
    ));
    assert_eq!(m.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn unreachable_server_is_a_transport_error() {
    let s = fast(settings(
        json!({"llm": {"provider": "openai-compatible", "baseUrl": "http://127.0.0.1:1/v1", "model": "m"}}),
    ));
    assert!(matches!(
        llm(&s).complete(&REQ).await.unwrap_err(),
        AiError::Transport(_)
    ));
}

#[tokio::test]
async fn bad_answers_are_invalid() {
    let (base, _) = serve(vec![(200, json!({"choices": []}))]).await;
    let s = fast(settings(
        json!({"llm": {"provider": "openai-compatible", "baseUrl": base, "model": "m"}}),
    ));
    assert!(llm(&s).complete(&REQ).await.unwrap_err().is_invalid());
}

#[tokio::test]
async fn keys_are_redacted_from_errors_and_logs() {
    // a provider that echoes the key back in its error text
    let secret = "sk-live-SUPERSECRET123";
    let (base, _) = serve(vec![(
        500,
        json!({"error": {"message": format!("bad key {secret} for this account")}}),
    )])
    .await;
    let s = fast(settings(
        json!({"llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": secret}}),
    ));

    let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    #[derive(Clone)]
    struct W(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for W {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for W {
        type Writer = W;
        fn make_writer(&'a self) -> W {
            self.clone()
        }
    }
    let sub = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(W(buf.clone()))
        .finish();
    let _g = tracing::subscriber::set_default(sub);
    let err = llm(&s).complete(&REQ).await.unwrap_err();
    tracing::info!("settings: {:?}", s);
    let shown = format!("{err} {err:?}");
    assert!(!shown.contains(secret), "{shown}");
    assert!(shown.contains("[redacted]"));
    let logs = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
    assert!(!logs.contains(secret), "{logs}");
    assert!(!s.public().to_string().contains(secret));
}

#[tokio::test]
async fn speech_to_text_openai_and_whisper_cpp() {
    let answer = json!({"language": "english", "segments": [{"start": 0.5, "end": 2.0, "text": " Hi there. "}]});
    let (base, m) = serve(vec![(200, answer.clone())]).await;
    let s = fast(settings(
        json!({"stt": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "whisper-1", "apiKey": "stt-key", "language": "en"}}),
    ));
    let t = SttClient::new(reqwest::Client::new(), &s)
        .unwrap()
        .transcribe(b"RIFFdata", "c.wav", "audio/wav", None, 60.0)
        .await
        .unwrap();
    assert_eq!(t.segments[0].text, "Hi there.");
    {
        let seen = m.seen.lock().unwrap();
        assert_eq!(seen.headers[0]["authorization"], "Bearer stt-key");
        assert!(seen.headers[0]["content-type"]
            .to_str()
            .unwrap()
            .starts_with("multipart/form-data; boundary="));
        let body = String::from_utf8_lossy(&seen.bodies[0]).into_owned();
        for needle in [
            "name=\"model\"\r\n\r\nwhisper-1",
            "name=\"response_format\"\r\n\r\nverbose_json",
            "name=\"language\"\r\n\r\nen",
            "filename=\"c.wav\"",
            "RIFFdata",
        ] {
            assert!(body.contains(needle), "missing {needle} in {body}");
        }
    }
    let (base, m) = serve(vec![(200, answer)]).await;
    let s = fast(settings(
        json!({"stt": {"provider": "whisper-cpp", "baseUrl": base}}),
    ));
    SttClient::new(reqwest::Client::new(), &s)
        .unwrap()
        .transcribe(b"x", "c.wav", "audio/wav", Some("de"), 5.0)
        .await
        .unwrap();
    let body = String::from_utf8_lossy(&m.seen.lock().unwrap().bodies[0]).into_owned();
    assert!(
        body.contains("name=\"language\"\r\n\r\nde") && !body.contains("name=\"model\""),
        "{body}"
    );
}

#[tokio::test]
async fn speech_to_text_retries() {
    let (base, m) = serve(vec![
        (503, json!({"error": "busy"})),
        (200, json!({"text": "hello"})),
    ])
    .await;
    let s = fast(settings(
        json!({"stt": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "apiKey": "k"}}),
    ));
    let t = SttClient::new(reqwest::Client::new(), &s)
        .unwrap()
        .transcribe(b"x", "c.wav", "audio/wav", None, 9.0)
        .await
        .unwrap();
    assert_eq!(t.segments[0].text, "hello");
    assert_eq!(m.calls.load(Ordering::SeqCst), 2);
}
