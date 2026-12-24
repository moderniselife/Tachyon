//! Provider request/response shapes against mock HTTP servers: Anthropic, OpenAI, compatible
//! endpoints, retries on 429/5xx, error mapping, speech-to-text, and that keys never leak.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tachyon_ai::config::{apply_update, FileConfig, Settings};
use tachyon_ai::provider::{LlmClient, LlmRequest};
use tachyon_ai::stt::SttClient;
use tachyon_ai::tts::{CloneVoice, TtsClient};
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

// ---- text-to-speech ----------------------------------------------------------------------------

fn wav() -> Vec<u8> {
    let mut v = b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec();
    v.extend_from_slice(&[0u8; 32]);
    v
}

/// A fake speech server for every wire format; records what it was sent and answers like the
/// real ones do.
async fn serve_tts(script: Vec<u16>) -> (String, Mock) {
    use axum::response::IntoResponse;
    let m = Mock {
        seen: Default::default(),
        calls: Default::default(),
        script: Arc::new(script.into_iter().map(|c| (c, json!(null))).collect()),
    };
    async fn record(
        m: &Mock,
        uri: &axum::http::Uri,
        headers: HeaderMap,
        body: axum::body::Bytes,
    ) -> u16 {
        let n = m.calls.fetch_add(1, Ordering::SeqCst);
        let mut s = m.seen.lock().unwrap();
        s.headers.push(headers);
        s.bodies.push(
            format!("{uri}\n")
                .into_bytes()
                .into_iter()
                .chain(body.to_vec())
                .collect(),
        );
        drop(s);
        m.script
            .get(n)
            .or(m.script.last())
            .map(|x| x.0)
            .unwrap_or(200)
    }
    macro_rules! audio {
        ($body:expr) => {{
            |State(m): State<Mock>, uri: axum::http::Uri, h: HeaderMap, b: axum::body::Bytes| async move {
                let code = record(&m, &uri, h, b).await;
                if code != 200 {
                    return (StatusCode::from_u16(code).unwrap(), Json(json!({"error": {"message": "nope"}}))).into_response();
                }
                (StatusCode::OK, $body).into_response()
            }
        }};
    }
    let app = Router::new()
        .route("/v1/audio/speech", post(audio!(wav())))
        .route("/v1/text-to-speech/:voice", post(audio!(b"ID3mp3data".to_vec())))
        .route("/cognitiveservices/v1", post(audio!(wav())))
        .route(
            "/v1/text:synthesize",
            post(audio!(Json(json!({"audioContent": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, wav())})))),
        )
        .route("/piper", post(audio!(wav())))
        .route(
            "/v1/audio/voices",
            get(|| async { Json(json!({"voices": ["af_bella", "bm_george"]})) }).post(
                |State(m): State<Mock>, uri: axum::http::Uri, h: HeaderMap, b: axum::body::Bytes| async move {
                    record(&m, &uri, h, b).await;
                    Json(json!({"id": "local-voice-1"}))
                },
            ),
        )
        .route(
            "/v1/audio/voices/:id",
            axum::routing::delete(|State(m): State<Mock>, uri: axum::http::Uri, h: HeaderMap| async move {
                record(&m, &uri, h, axum::body::Bytes::new()).await;
                Json(json!({"deleted": true}))
            }),
        )
        .route(
            "/v1/voices/:id",
            axum::routing::delete(|State(m): State<Mock>, uri: axum::http::Uri, h: HeaderMap| async move {
                record(&m, &uri, h, axum::body::Bytes::new()).await;
                Json(json!({"status": "ok"}))
            }),
        )
        .route("/v1/voices", get(|| async {
            Json(json!({"voices": [
                {"voice_id": "v1", "name": "Rachel", "labels": {"gender": "female"}},
                {"name": "en-US-Standard-A", "languageCodes": ["en-US"], "ssmlGender": "FEMALE"},
                {"name": "ar-XA-Standard-A", "languageCodes": ["ar-XA"], "ssmlGender": "FEMALE"}]}))
        }))
        .route("/cognitiveservices/voices/list", get(|| async {
            Json(json!([
                {"ShortName": "ar-EG-SalmaNeural", "Locale": "ar-EG", "Gender": "Female", "LocalName": "Salma"},
                {"ShortName": "de-DE-KatjaNeural", "Locale": "de-DE", "Gender": "Female", "LocalName": "Katja"}]))
        }))
        .route("/piper/voices", get(|| async { Json(json!({"en_US-lessac-medium": {}, "ar_JO-kareem-medium": {}})) }))
        .route("/v1/voices/add", post(|State(m): State<Mock>, uri: axum::http::Uri, h: HeaderMap, b: axum::body::Bytes| async move {
            record(&m, &uri, h, b).await;
            Json(json!({"voice_id": "cloned-1"}))
        }))
        .with_state(m.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}"), m)
}

fn tts(s: &Settings) -> TtsClient {
    TtsClient::new(reqwest::Client::new(), s).unwrap()
}

fn last_request(m: &Mock) -> (String, Value, HeaderMap) {
    let s = m.seen.lock().unwrap();
    let raw = String::from_utf8_lossy(s.bodies.last().unwrap()).into_owned();
    let (uri, body) = raw.split_once('\n').unwrap();
    (
        uri.to_owned(),
        serde_json::from_str(body).unwrap_or(Value::String(body.to_owned())),
        s.headers.last().unwrap().clone(),
    )
}

#[tokio::test]
async fn text_to_speech_openai_compatible_covers_openai_kokoro_and_gateways() {
    let (base, m) = serve_tts(vec![200]).await;
    let s = fast(settings(
        json!({"tts": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "kokoro", "apiKey": "tts-key"}}),
    ));
    let a = tts(&s)
        .synthesize("Bonjour", "ff_siwis", "fr", 1.1)
        .await
        .unwrap();
    assert_eq!((a.mime, a.ext), ("audio/wav", "wav"));
    assert!(a.bytes.starts_with(b"RIFF"));
    let (uri, body, h) = last_request(&m);
    assert_eq!(uri, "/v1/audio/speech");
    assert_eq!(h["authorization"], "Bearer tts-key");
    assert_eq!(body["model"], "kokoro");
    assert_eq!(body["input"], "Bonjour");
    assert_eq!(body["voice"], "ff_siwis");
    assert_eq!(body["response_format"], "wav");
    assert!((body["speed"].as_f64().unwrap() - 1.1).abs() < 1e-6);
    // no key and a bare base address (a local server)
    let s = fast(settings(
        json!({"tts": {"provider": "openai-compatible", "baseUrl": base}}),
    ));
    tts(&s).synthesize("Hi", "", "en", 1.0).await.unwrap();
    let (uri, body, h) = last_request(&m);
    assert_eq!(uri, "/v1/audio/speech");
    assert!(h.get("authorization").is_none());
    assert_eq!(body["voice"], "alloy");
    // voices come from the server's list
    let v = tts(&s).voices("en").await.unwrap();
    assert_eq!(v.len(), 2);
}

#[tokio::test]
async fn text_to_speech_elevenlabs() {
    let (base, m) = serve_tts(vec![200]).await;
    let s = fast(settings(
        json!({"tts": {"provider": "elevenlabs", "baseUrl": base, "apiKey": "xi-key"}}),
    ));
    let a = tts(&s)
        .synthesize("Marhaba", "voice123", "ar-EG", 1.0)
        .await
        .unwrap();
    assert_eq!((a.mime, a.ext), ("audio/mpeg", "mp3"));
    let (uri, body, h) = last_request(&m);
    assert!(
        uri.starts_with("/v1/text-to-speech/voice123?output_format=mp3"),
        "{uri}"
    );
    assert_eq!(h["xi-api-key"], "xi-key");
    assert_eq!(body["text"], "Marhaba");
    assert_eq!(body["language_code"], "ar");
    assert_eq!(body["model_id"], "eleven_multilingual_v2");
    let v = tts(&s).voices("ar-EG").await.unwrap();
    assert_eq!(v[0].name, "Rachel");
}

#[tokio::test]
async fn text_to_speech_azure_sends_ssml_with_the_dialect() {
    let (base, m) = serve_tts(vec![200]).await;
    let s = fast(settings(
        json!({"tts": {"provider": "azure", "baseUrl": base, "apiKey": "az-key"}}),
    ));
    tts(&s)
        .synthesize("a < b & c", "ar-EG-SalmaNeural", "ar-EG", 1.25)
        .await
        .unwrap();
    let (uri, body, h) = last_request(&m);
    assert_eq!(uri, "/cognitiveservices/v1");
    assert_eq!(h["ocp-apim-subscription-key"], "az-key");
    assert_eq!(h["content-type"], "application/ssml+xml");
    assert!(h["x-microsoft-outputformat"]
        .to_str()
        .unwrap()
        .starts_with("riff-"));
    let ssml = body.as_str().unwrap();
    for needle in [
        "xml:lang=\"ar-EG\"",
        "voice name=\"ar-EG-SalmaNeural\"",
        "rate=\"+25%\"",
        "a &lt; b &amp; c",
    ] {
        assert!(ssml.contains(needle), "{needle} in {ssml}");
    }
    let v = tts(&s).voices("ar-EG").await.unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].id, "ar-EG-SalmaNeural");
    // the region builds the address when there is no base URL
    let s = settings(json!({"tts": {"provider": "azure", "region": "westeurope", "apiKey": "k"}}));
    let p = tts(&s).prepare("x", "v", "en-US", 1.0);
    assert_eq!(
        p.url,
        "https://westeurope.tts.speech.microsoft.com/cognitiveservices/v1"
    );
}

#[tokio::test]
async fn text_to_speech_google_decodes_base64_audio() {
    let (base, m) = serve_tts(vec![200]).await;
    let s = fast(settings(
        json!({"tts": {"provider": "google", "baseUrl": base, "apiKey": "g-key"}}),
    ));
    let a = tts(&s)
        .synthesize("Hallo", "de-DE-Standard-A", "de-DE", 0.9)
        .await
        .unwrap();
    assert!(a.bytes.starts_with(b"RIFF") && a.ext == "wav");
    let (uri, body, h) = last_request(&m);
    assert_eq!(uri, "/v1/text:synthesize");
    assert_eq!(h["x-goog-api-key"], "g-key");
    assert_eq!(body["input"]["text"], "Hallo");
    assert_eq!(body["voice"]["languageCode"], "de-DE");
    assert_eq!(body["voice"]["name"], "de-DE-Standard-A");
    assert_eq!(body["audioConfig"]["audioEncoding"], "LINEAR16");
    let v = tts(&s).voices("ar").await.unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].id, "ar-XA-Standard-A");
}

#[tokio::test]
async fn text_to_speech_piper() {
    let (base, m) = serve_tts(vec![200]).await;
    let s = fast(settings(
        json!({"tts": {"provider": "piper", "baseUrl": format!("{base}/piper")}}),
    ));
    let a = tts(&s)
        .synthesize("Hello", "en_US-lessac-medium", "en", 1.0)
        .await
        .unwrap();
    assert!(a.bytes.starts_with(b"RIFF"));
    let (uri, body, _) = last_request(&m);
    assert_eq!(uri, "/piper");
    assert_eq!(body["text"], "Hello");
    assert_eq!(body["voice"], "en_US-lessac-medium");
    let v = tts(&s).voices("ar-JO").await.unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].lang, "ar-JO");
}

#[tokio::test]
async fn text_to_speech_retries_and_hides_the_key() {
    let (base, m) = serve_tts(vec![503, 200]).await;
    let s = fast(settings(
        json!({"tts": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "apiKey": "tts-key"}}),
    ));
    tts(&s).synthesize("x", "", "en", 1.0).await.unwrap();
    assert_eq!(m.calls.load(Ordering::SeqCst), 2);
    // a client error is not retried and does not leak the key
    let (base, m) = serve_tts(vec![401]).await;
    let s = fast(settings(
        json!({"tts": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "apiKey": "tts-key"}}),
    ));
    let e = tts(&s).synthesize("x", "", "en", 1.0).await.unwrap_err();
    assert!(matches!(e, AiError::Http { status: 401, .. }), "{e}");
    assert!(!e.to_string().contains("tts-key"));
    assert_eq!(m.calls.load(Ordering::SeqCst), 1);
    // an empty phrase is refused before any request
    assert!(tts(&s).synthesize("  ", "", "en", 1.0).await.is_err());
    assert_eq!(m.calls.load(Ordering::SeqCst), 1);
    // an unreachable server
    let s = fast(settings(
        json!({"tts": {"provider": "piper", "baseUrl": "http://127.0.0.1:1"}}),
    ));
    assert!(tts(&s).synthesize("x", "", "en", 1.0).await.is_err());
}

#[tokio::test]
async fn voice_cloning_is_for_elevenlabs_and_local_servers_and_off_unless_allowed() {
    let (base, m) = serve_tts(vec![200]).await;
    let eleven = |cloning: bool| {
        fast(settings(
            json!({"tts": {"provider": "elevenlabs", "baseUrl": base, "apiKey": "xi-key"}, "dubbing": {"voiceCloning": cloning}}),
        ))
    };
    let samples = vec![b"sample-audio".to_vec()];
    let e = tts(&eleven(false))
        .clone_voice("Actor", &samples)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("switched off"), "{e}");
    assert_eq!(m.calls.load(Ordering::SeqCst), 0);
    let id = tts(&eleven(true))
        .clone_voice("Actor", &samples)
        .await
        .unwrap();
    assert_eq!(id, "cloned-1");
    let (uri, body, h) = last_request(&m);
    assert_eq!(uri, "/v1/voices/add");
    assert_eq!(h["xi-api-key"], "xi-key");
    let body = body.as_str().unwrap().to_owned();
    assert!(body.contains("name=\"name\"\r\n\r\nActor") && body.contains("sample-audio"));
    // a cloned voice is deleted with the provider's own route
    tts(&eleven(true)).delete_voice("cloned-1").await.unwrap();
    let (uri, _, h) = last_request(&m);
    assert_eq!(uri, "/v1/voices/cloned-1");
    assert_eq!(h["xi-api-key"], "xi-key");
    // a WAV sample is sent as WAV
    let wav_sample = vec![[b"RIFF".as_slice(), &[0; 4], b"WAVE", &[0; 20]].concat()];
    tts(&eleven(true))
        .clone_voice("Actor", &wav_sample)
        .await
        .unwrap();
    let (_, body, _) = last_request(&m);
    let body = body.as_str().unwrap().to_owned();
    assert!(
        body.contains("sample0.wav") && body.contains("audio/wav"),
        "{body}"
    );

    // a local OpenAI-compatible server with the custom-voices route takes one reference sample
    let local = |cloning: bool| {
        fast(settings(
            json!({"tts": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "xtts"}, "dubbing": {"voiceCloning": cloning}}),
        ))
    };
    let e = tts(&local(false))
        .clone_voice("Actor", &wav_sample)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("switched off"), "{e}");
    assert!(tts(&local(true)).can_clone());
    let id = tts(&local(true))
        .clone_voice("Actor", &wav_sample)
        .await
        .unwrap();
    assert_eq!(id, "local-voice-1");
    let (uri, body, _) = last_request(&m);
    assert_eq!(uri, "/v1/audio/voices");
    let body = body.as_str().unwrap().to_owned();
    assert!(
        body.contains("name=\"audio_sample\"") && body.contains("name=\"name\"\r\n\r\nActor"),
        "{body}"
    );
    tts(&local(true))
        .delete_voice("local-voice-1")
        .await
        .unwrap();
    assert_eq!(last_request(&m).0, "/v1/audio/voices/local-voice-1");

    // other providers say so
    let s = fast(settings(
        json!({"tts": {"provider": "piper", "baseUrl": base}, "dubbing": {"voiceCloning": true}}),
    ));
    assert!(!tts(&s).can_clone());
    let e = tts(&s).clone_voice("Actor", &samples).await.unwrap_err();
    assert!(e.to_string().contains("not supported"), "{e}");
}
