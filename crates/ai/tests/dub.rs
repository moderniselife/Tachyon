//! The dubbing pipeline end to end with fake speech-to-text, language model and text-to-speech
//! servers on localhost and real ffmpeg: real audio segments come out. Skipped, with a note,
//! when ffmpeg is not installed (nothing of the mix is checked then).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use tachyon_ai::config::{apply_update, FileConfig, Settings};
use tachyon_ai::dub::plan::{SEG_SAMPLES, SEG_SECS};
use tachyon_ai::dub::{DubInput, DubIo, DubParams, Mix, Pipeline, PreDubOutcome};
use tachyon_ai::provider::{LlmClient, LlmRequest};
use tachyon_ai::stt::{SttClient, Transcript};
use tachyon_ai::tts::{Audio, TtsClient};
use tachyon_ai::AiError;

#[derive(Default)]
struct Counts {
    stt: Arc<AtomicUsize>,
    llm: AtomicUsize,
    tts: AtomicUsize,
    prompts: Mutex<Vec<String>>,
}

fn have_ffmpeg() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok()
}

/// 16-bit mono WAV of a sine tone.
fn tone_wav(hz: f64, secs: f64) -> Vec<u8> {
    let rate = 24_000u32;
    let n = (secs * rate as f64) as usize;
    let mut pcm = Vec::with_capacity(n * 2);
    for i in 0..n {
        let v =
            (f64::sin(2.0 * std::f64::consts::PI * hz * i as f64 / rate as f64) * 12_000.0) as i16;
        pcm.extend_from_slice(&v.to_le_bytes());
    }
    let mut h = b"RIFF".to_vec();
    h.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * 2).to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    h.extend_from_slice(&pcm);
    h
}

async fn serve(counts: Arc<Counts>) -> String {
    let app = Router::new()
        .route(
            "/v1/audio/transcriptions",
            post(|State(c): State<Arc<Counts>>| async move {
                c.stt.fetch_add(1, Ordering::SeqCst);
                Json(json!({"language": "english", "segments": [
                    {"start": 0.5, "end": 2.0, "text": " Hello there."},
                    {"start": 4.0, "end": 6.5, "text": " How are you today?"},
                ]}))
            }),
        )
        .route(
            "/v1/chat/completions",
            post(|State(c): State<Arc<Counts>>, Json(b): Json<Value>| async move {
                c.llm.fetch_add(1, Ordering::SeqCst);
                let user = b["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .rev()
                    .find(|m| m["role"] == "user")
                    .unwrap()["content"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                let system = b["messages"][0]["content"].as_str().unwrap_or("").to_owned();
                c.prompts.lock().unwrap().push(format!("{system}\n{user}"));
                let v: Value = serde_json::from_str(user.split("\n\n").next().unwrap()).unwrap();
                let out: Vec<Value> = v["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|l| json!({"n": l["n"], "t": format!("[ar] {}", l["t"].as_str().unwrap())}))
                    .collect();
                Json(json!({"choices": [{"message": {"content": Value::Array(out).to_string()}}],
                            "usage": {"prompt_tokens": 10, "completion_tokens": 10}}))
            }),
        )
        .route(
            "/v1/audio/speech",
            post(|State(c): State<Arc<Counts>>| async move {
                c.tts.fetch_add(1, Ordering::SeqCst);
                // 1.2 s of 440 Hz; leading and trailing silence the pipeline cuts off
                let mut w = tone_wav(440.0, 1.2);
                w.splice(44..44, std::iter::repeat_n(0u8, 24_000));
                w.extend(std::iter::repeat_n(0u8, 24_000));
                // fix the sizes after splicing
                let data = (w.len() - 44) as u32;
                w[40..44].copy_from_slice(&data.to_le_bytes());
                w[4..8].copy_from_slice(&(36 + data).to_le_bytes());
                ([("content-type", "audio/wav")], w)
            }),
        )
        .with_state(counts);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

struct Io {
    s: Arc<Settings>,
    http: reqwest::Client,
    /// Once set, the language model says the monthly budget is used up.
    out_of_budget: AtomicBool,
    index: Mutex<Vec<(String, String, i32)>>,
    /// Voice cloning offered by the provider (the settings must also switch it on).
    cloning: bool,
    /// The voice each line was spoken in, and the samples (bytes) each clone was made from.
    voices_used: Mutex<Vec<String>>,
    clones: Mutex<Vec<usize>>,
}

#[async_trait::async_trait]
impl DubIo for Io {
    fn settings(&self) -> Arc<Settings> {
        self.s.clone()
    }
    async fn stt(&self, wav: &[u8], lang: Option<&str>, secs: f64) -> Result<Transcript, AiError> {
        SttClient::new(self.http.clone(), &self.s)?
            .transcribe(wav, "c.wav", "audio/wav", lang, secs)
            .await
    }
    async fn llm(&self, system: &str, user: &str, max_tokens: u32) -> Result<String, AiError> {
        if self.out_of_budget.load(Ordering::SeqCst) {
            return Err(AiError::Budget("dubbing"));
        }
        Ok(LlmClient::new(self.http.clone(), &self.s)?
            .complete(&LlmRequest {
                system,
                user,
                max_tokens,
                json: true,
                images: &[],
            })
            .await?
            .text)
    }
    fn can_clone(&self) -> bool {
        self.cloning && self.s.dubbing.voice_cloning
    }
    async fn clone_voice(&self, _name: &str, sample: Vec<u8>) -> Result<String, AiError> {
        let mut c = self.clones.lock().unwrap();
        c.push(sample.len());
        Ok(format!("clone-{}", c.len()))
    }
    async fn tts(&self, text: &str, voice: &str, lang: &str) -> Result<Audio, AiError> {
        self.voices_used.lock().unwrap().push(voice.to_owned());
        TtsClient::new(self.http.clone(), &self.s)?
            .synthesize(text, voice, lang, 1.0)
            .await
    }
    async fn index_put(&self, key: &str, kind: &str, idx: i32, _path: &str, _bytes: i64) {
        self.index
            .lock()
            .unwrap()
            .push((key.to_owned(), kind.to_owned(), idx));
    }
    async fn index_touch(&self, _key: &str, _kind: &str, _idx: i32) {}
}

fn settings_with(base: &str, cloning: bool) -> Arc<Settings> {
    let v = apply_update(
        None,
        &json!({
            "dubbing": {"voiceCloning": cloning},
            "llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": "k"},
            "stt": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "whisper-1", "apiKey": "k"},
            "tts": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "kokoro", "apiKey": "k"},
            "retries": 0,
        }),
    )
    .unwrap();
    Arc::new(Settings::build(&FileConfig::default(), Some(&v)))
}

fn make_io(base: &str) -> Arc<Io> {
    make_io_cloning(base, false)
}

fn make_io_cloning(base: &str, cloning: bool) -> Arc<Io> {
    Arc::new(Io {
        s: settings_with(base, cloning),
        http: reqwest::Client::new(),
        out_of_budget: AtomicBool::new(false),
        index: Default::default(),
        cloning,
        voices_used: Default::default(),
        clones: Default::default(),
    })
}

fn pipeline(io: Arc<Io>, src: &std::path::Path, dir: &std::path::Path) -> Arc<Pipeline> {
    Pipeline::new(
        io,
        DubInput {
            ffmpeg: "ffmpeg".into(),
            url: src.to_string_lossy().into_owned(),
            audio_stream: None,
            total_secs: 30.0,
            source_lang: Some("en".into()),
            file_key: "local\0film.wav".into(),
        },
        DubParams {
            lang: "ar-EG".into(),
            voice: "v1".into(),
            lead_secs: 12,
            first_secs: 12,
        },
        dir.to_owned(),
    )
}

/// Decode init + segments with ffmpeg to mono 16-bit samples at 48 kHz.
fn decode(init: &[u8], segs: &[&[u8]], dir: &std::path::Path) -> Vec<i16> {
    let f = dir.join(format!("d{}.mp4", rand_name()));
    let mut b = init.to_vec();
    for s in segs {
        b.extend_from_slice(s);
    }
    std::fs::write(&f, b).unwrap();
    let out = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&f)
        .args(["-ac", "1", "-ar", "48000", "-f", "s16le", "-"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes(*c))
        .collect()
}

fn rand_name() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn rms(s: &[i16], from: f64, to: f64) -> f64 {
    let a = (from * 48_000.0) as usize;
    let b = ((to * 48_000.0) as usize).min(s.len());
    let v = &s[a..b];
    (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
}

#[tokio::test]
async fn pipeline_makes_real_segments_caches_them_and_stops_at_the_budget() {
    if !have_ffmpeg() {
        eprintln!("SKIP: ffmpeg is not installed, so no audio was mixed or checked");
        return;
    }
    let work = tempfile::tempdir().unwrap();
    let src = work.path().join("film.wav");
    // 30 s of a quiet 220 Hz tone: the "original" sound
    let ok = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=220:sample_rate=48000:duration=30",
            "-af",
            "volume=4",
            "-ac",
            "2",
        ])
        .arg(&src)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let counts = Arc::new(Counts::default());
    let base = serve(counts.clone()).await;
    let cache = work.path().join("dub");
    let io = make_io(&base);
    let p = pipeline(io.clone(), &src, &cache);
    p.attach("s1", 0.0, Mix::Duck);

    // the first stretch is made, then the segments of both mixes come out
    let init = p.init_segment().await.unwrap();
    assert!(init.len() > 100 && &init[4..8] == b"ftyp");
    let duck0 = p.segment("s1", Mix::Duck, 0).await.unwrap();
    let duck1 = p.segment("s1", Mix::Duck, 1).await.unwrap();
    let voice0 = p.segment("s1", Mix::Voice, 0).await.unwrap();
    assert!(duck0.len() > 1000 && voice0.len() > 1000);
    assert_eq!(
        &duck0[4..8],
        b"moof",
        "a media segment starts with its fragment, not a header"
    );

    let d = decode(&init, &[&duck0, &duck1], work.path());
    let v = decode(&init, &[&voice0], work.path());
    // two 4.096 s segments of audio (the encoder's delay adds a frame at most)
    assert!(
        (d.len() as f64 / 48_000.0 - 2.0 * SEG_SECS).abs() < 0.1,
        "{} samples",
        d.len()
    );
    assert!(d.len() as f64 >= 2.0 * SEG_SAMPLES as f64 - 4096.0);
    // before the first line (0.5 s): the original is heard in the ducked mix, silence in the voice mix
    assert!(
        rms(&d, 0.1, 0.4) > 3000.0,
        "duck start {}",
        rms(&d, 0.1, 0.4)
    );
    assert!(
        rms(&v, 0.1, 0.4) < 300.0,
        "voice start {}",
        rms(&v, 0.1, 0.4)
    );
    // while the first line is spoken (0.5 s to about 1.7 s): voices in both
    assert!(
        rms(&v, 0.7, 1.4) > 3000.0,
        "voice speech {}",
        rms(&v, 0.7, 1.4)
    );
    assert!(rms(&d, 0.7, 1.4) > 3000.0);
    // in the gap between lines (3 s) the voice mix is silent again
    assert!(rms(&v, 2.5, 3.5) < 300.0, "voice gap {}", rms(&v, 2.5, 3.5));

    // the language model was told the dialect and given the lines with their length
    let prompt = counts.prompts.lock().unwrap().first().cloned().unwrap();
    assert!(
        prompt.contains("Egyptian Arabic") && prompt.contains("\"secs\""),
        "{prompt}"
    );

    // fragments carry the dub's timeline: segment 1 starts at 4.096 s
    let one = decode(&init, &[&duck1], work.path());
    assert!((one.len() as f64 / 48_000.0 - SEG_SECS).abs() < 0.1);

    // a segment far ahead: a seek, the generation moves on, and the chunk there gets dubbed
    let g = p.generation();
    let late = p.segment("s1", Mix::Duck, 6).await.unwrap();
    assert!(late.len() > 1000);
    assert!(p.generation() > g, "a jump is a seek");

    // what is cached plays without a model: a second pipeline on the same folder asks nobody
    p.cancel();
    // let work still in flight for the old place finish before counting
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let before = (
        counts.stt.load(Ordering::SeqCst),
        counts.llm.load(Ordering::SeqCst),
        counts.tts.load(Ordering::SeqCst),
    );
    let io2 = make_io(&base);
    io2.out_of_budget.store(true, Ordering::SeqCst);
    let p2 = pipeline(io2.clone(), &src, &cache);
    p2.attach("s2", 0.0, Mix::Duck);
    let again = p2.segment("s2", Mix::Duck, 0).await.unwrap();
    assert_eq!(
        again, duck0,
        "the finished segment comes straight from the cache"
    );
    let st = p2.status("s2");
    assert!(matches!(st.state, "ready" | "preparing"), "{st:?}");
    // a chunk that is not cached needs the model, the budget is used up: original sound, and a status
    let t = std::time::Instant::now();
    let fallback = p2.segment("s2", Mix::Duck, 5).await.unwrap();
    assert!(
        fallback.len() > 1000,
        "the original sound is served instead"
    );
    assert!(t.elapsed() < Duration::from_secs(8));
    let st = p2.status("s2");
    assert_eq!(st.state, "stopped", "{st:?}");
    assert!(st.error.unwrap().contains("budget"));
    // the speech was cached once per line: a second run made none
    assert_eq!(
        before.2,
        counts.tts.load(Ordering::SeqCst),
        "no speech was made again"
    );
    assert_eq!(
        before.0,
        counts.stt.load(Ordering::SeqCst),
        "heard chunks are not heard again"
    );
    // and the cache index got every kind
    let kinds: std::collections::HashSet<String> = io
        .index
        .lock()
        .unwrap()
        .iter()
        .map(|k| k.1.clone())
        .collect();
    for k in ["stt", "tx", "tts", "seg"] {
        assert!(kinds.contains(k), "no {k} in the index: {kinds:?}");
    }
}

#[tokio::test]
async fn late_segment_falls_back_to_the_original_and_pause_stops_work() {
    if !have_ffmpeg() {
        eprintln!("SKIP: ffmpeg is not installed, so no audio was mixed or checked");
        return;
    }
    let work = tempfile::tempdir().unwrap();
    let src = work.path().join("film.wav");
    assert!(std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=220:sample_rate=48000:duration=30",
            "-ac",
            "2"
        ])
        .arg(&src)
        .status()
        .unwrap()
        .success());
    let counts = Arc::new(Counts::default());
    // a speech server that never answers in time
    let app = Router::new().route(
        "/v1/audio/speech",
        post(|| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            "x"
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let slow = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let base = serve(counts.clone()).await;
    let mut io = Arc::try_unwrap(make_io(&base)).ok().unwrap();
    io.s = {
        let v = apply_update(
            None,
            &json!({
                "llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": "k"},
                "stt": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "w", "apiKey": "k"},
                "tts": {"provider": "openai-compatible", "baseUrl": format!("{slow}/v1"), "model": "k", "apiKey": "k"},
                "retries": 0,
            }),
        )
        .unwrap();
        Arc::new(Settings::build(&FileConfig::default(), Some(&v)))
    };
    let p = pipeline(Arc::new(io), &src, &work.path().join("dub"));
    // paused viewers are not admitted: nothing is heard
    p.attach("s1", 0.0, Mix::Duck);
    p.set_paused("s1", true);
    let t = std::time::Instant::now();
    let seg = p.segment("s1", Mix::Duck, 0).await.unwrap();
    // late after 3 s: the original sound
    assert!(t.elapsed() >= Duration::from_secs(3) && t.elapsed() < Duration::from_secs(10));
    assert!(seg.len() > 1000);
    p.cancel();
}

/// A mono 48 kHz WAV of a voice-like tone (a fundamental with harmonics) for `secs`.
fn voice_film(path: &std::path::Path, hz: f64, secs: f64) {
    let rate = 48_000u32;
    let pcm: Vec<u8> = (0..(secs * rate as f64) as usize)
        .flat_map(|i| {
            let t = i as f64 / rate as f64;
            let v: f64 = (1..=5)
                .map(|h| (2.0 * std::f64::consts::PI * hz * h as f64 * t).sin() / h as f64)
                .sum();
            ((v * 6000.0) as i16).to_le_bytes()
        })
        .collect();
    let mut w = b"RIFF".to_vec();
    w.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(&pcm);
    std::fs::write(path, w).unwrap();
}

#[tokio::test]
async fn pre_dubbing_makes_the_whole_film_resumes_and_gives_way() {
    if !have_ffmpeg() {
        eprintln!("SKIP: ffmpeg is not installed, so no audio was read");
        return;
    }
    let work = tempfile::tempdir().unwrap();
    let src = work.path().join("film.wav");
    voice_film(&src, 120.0, 30.0);
    let counts = Arc::new(Counts::default());
    let base = serve(counts.clone()).await;
    let cache = work.path().join("dub");
    let never = || false;
    let seen = Mutex::new(vec![]);
    let progress = |d: usize, t: usize| seen.lock().unwrap().push((d, t));

    // someone starts watching after the second chunk was heard: it lets go and says how far it got
    let stt_calls = counts.stt.clone();
    let busy = move || stt_calls.load(Ordering::SeqCst) >= 2;
    let p = pipeline(make_io(&base), &src, &cache);
    let r = p.pre_dub(&busy, &progress).await.unwrap();
    let PreDubOutcome::Interrupted { done, total } = r else {
        panic!("expected an interruption, got {r:?}");
    };
    assert_eq!(total, 4);
    assert!(done >= 1 && done < total, "{done} of {total}");
    let (stt_1, tts_1) = (
        counts.stt.load(Ordering::SeqCst),
        counts.tts.load(Ordering::SeqCst),
    );
    assert!(stt_1 >= 2 && tts_1 >= 1);

    // later it resumes: what was made is not made again, and the film is done
    let r = pipeline(make_io(&base), &src, &cache)
        .pre_dub(&never, &progress)
        .await
        .unwrap();
    assert_eq!(
        r,
        PreDubOutcome::Done {
            total: 4,
            failed: 0
        }
    );
    assert_eq!(
        counts.stt.load(Ordering::SeqCst),
        4,
        "every chunk heard once in all"
    );
    assert_eq!(seen.lock().unwrap().last(), Some(&(4, 4)));

    // done is done: a third run asks no model at all, not even with the budget used up
    let io = make_io(&base);
    io.out_of_budget.store(true, Ordering::SeqCst);
    let before = (
        counts.stt.load(Ordering::SeqCst),
        counts.llm.load(Ordering::SeqCst),
        counts.tts.load(Ordering::SeqCst),
    );
    let r = pipeline(io, &src, &cache)
        .pre_dub(&never, &progress)
        .await
        .unwrap();
    assert_eq!(
        r,
        PreDubOutcome::Done {
            total: 4,
            failed: 0
        }
    );
    assert_eq!(
        before,
        (
            counts.stt.load(Ordering::SeqCst),
            counts.llm.load(Ordering::SeqCst),
            counts.tts.load(Ordering::SeqCst)
        )
    );

    // a film that is not cached, with the budget used up: an error that says stop
    let io = make_io(&base);
    io.out_of_budget.store(true, Ordering::SeqCst);
    let e = pipeline(io, &src, &work.path().join("other"))
        .pre_dub(&never, &progress)
        .await
        .unwrap_err();
    assert!(e.is_stop(), "{e}");
}

#[tokio::test]
async fn voices_are_cloned_from_the_films_own_audio_once_enough_is_heard() {
    if !have_ffmpeg() {
        eprintln!("SKIP: ffmpeg is not installed, so no audio was read");
        return;
    }
    let work = tempfile::tempdir().unwrap();
    let src = work.path().join("film.wav");
    // one low voice all through: one speaker cluster
    voice_film(&src, 115.0, 30.0);
    let counts = Arc::new(Counts::default());
    let base = serve(counts.clone()).await;
    let cache = work.path().join("dub");
    let never = || false;
    let nothing = |_: usize, _: usize| {};

    let io = make_io_cloning(&base, true);
    let r = pipeline(io.clone(), &src, &cache)
        .pre_dub(&never, &nothing)
        .await
        .unwrap();
    assert_eq!(
        r,
        PreDubOutcome::Done {
            total: 4,
            failed: 0
        }
    );
    // one voice, made once, from 8 to 30 seconds of the speaker (16 kHz mono 16-bit)
    let clones = io.clones.lock().unwrap().clone();
    assert_eq!(clones.len(), 1, "{clones:?}");
    let secs = (clones[0] - 44) as f64 / 32_000.0;
    assert!((8.0..=30.5).contains(&secs), "{secs} s of sample");
    // the first lines, before there was enough of the voice, are in the ordinary voice, the
    // later ones in the cloned one
    let used = io.voices_used.lock().unwrap().clone();
    assert_eq!(&used[..2], ["v1", "v1"], "{used:?}");
    assert!(used[2..].iter().all(|v| v == "clone-1"), "{used:?}");
    assert!(used.len() >= 4);
    // the voice is remembered next to the film's audio, and the samples are gone
    let key = tachyon_ai::dub::cache::track_key("local\0film.wav", None);
    let rec = std::fs::read_to_string(cache.join(&key).join("voice/0.json")).unwrap();
    assert!(rec.contains("clone-1"), "{rec}");
    assert!(!cache.join(&key).join("ref/0-0.wav").exists());
    let kinds: Vec<String> = io
        .index
        .lock()
        .unwrap()
        .iter()
        .map(|k| k.1.clone())
        .collect();
    assert!(kinds.contains(&"voice".to_owned()) && kinds.contains(&"ref".to_owned()));

    // a new run (a restart) finds the voice and does not clone again
    let io2 = make_io_cloning(&base, true);
    pipeline(io2.clone(), &src, &cache)
        .pre_dub(&never, &nothing)
        .await
        .unwrap();
    assert!(io2.clones.lock().unwrap().is_empty());

    // switched off, or a provider that cannot: ordinary voices only, no samples kept
    for (io, dir) in [
        (make_io_cloning(&base, false), "off"),
        (
            {
                let mut io = Arc::try_unwrap(make_io_cloning(&base, true)).ok().unwrap();
                io.cloning = false;
                Arc::new(io)
            },
            "unsupported",
        ),
    ] {
        let d = work.path().join(dir);
        pipeline(io.clone(), &src, &d)
            .pre_dub(&never, &nothing)
            .await
            .unwrap();
        assert!(io.clones.lock().unwrap().is_empty());
        assert!(io.voices_used.lock().unwrap().iter().all(|v| v == "v1"));
        assert!(!d.join(&key).join("ref").exists(), "{dir}");
    }
}
