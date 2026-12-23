//! AI subtitles: transcription of a file's audio and translation of a subtitle track, both
//! as background jobs that write WebVTT progressively and cache the finished file on disk.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tachyon_playback::PlaybackService;

use crate::config::Feature;
use crate::error::{AiError, Result};
use crate::provider::LlmRequest;
use crate::service::AiService;
use crate::stt::SttClient;
use crate::transcribe;
use crate::translate::{self, Limits};
use crate::vtt::{self, Cue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Running,
    Done,
    Failed,
}

impl JobState {
    pub fn as_str(self) -> &'static str {
        match self {
            JobState::Running => "running",
            JobState::Done => "done",
            JobState::Failed => "failed",
        }
    }
}

pub struct JobShared {
    status: Mutex<(JobState, f64, Option<String>)>,
    vtt: Mutex<String>,
    finished: Mutex<Option<Instant>>,
}

impl JobShared {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            status: Mutex::new((JobState::Running, 0.0, None)),
            vtt: Mutex::new(vtt::write(&[])),
            finished: Mutex::new(None),
        })
    }
    fn progress(&self, p: f64, vtt_text: String) {
        self.status.lock().unwrap().1 = p.clamp(0.0, 1.0);
        *self.vtt.lock().unwrap() = vtt_text;
    }
    fn finish(&self, r: &Result<()>) {
        let mut s = self.status.lock().unwrap();
        match r {
            Ok(()) => *s = (JobState::Done, 1.0, None),
            Err(e) => {
                s.0 = JobState::Failed;
                s.2 = Some(e.to_string());
            }
        }
        *self.finished.lock().unwrap() = Some(Instant::now());
    }
    fn snapshot(&self) -> TrackResult {
        let s = self.status.lock().unwrap().clone();
        TrackResult {
            vtt: self.vtt.lock().unwrap().clone(),
            state: s.0,
            progress: s.1,
            error: s.2,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrackResult {
    pub vtt: String,
    pub state: JobState,
    pub progress: f64,
    pub error: Option<String>,
}

/// What to produce for a file.
#[derive(Debug, Clone)]
pub enum Track {
    /// Transcribe the audio in its spoken language.
    Transcribe,
    /// Translate the WebVTT `source_vtt` into `target_name` (`target_code` is its ISO 639-1 code).
    Translate {
        source_vtt: String,
        source_name: Option<String>,
        target_name: String,
        target_code: String,
    },
}

/// A 44-byte WAV header for 16-bit mono PCM (sizes left for the caller's data length of 0..).
pub fn wav_header(rate: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36u32 + 32_000).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * 2).to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&32_000u32.to_le_bytes());
    h
}

fn short_hash(s: &str, n: usize) -> String {
    hex::encode(&Sha256::digest(s.as_bytes())[..n])
}

async fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    tokio::fs::write(&tmp, data).await?;
    tokio::fs::rename(&tmp, path).await
}

impl AiService {
    /// Where the cached subtitles of a file live: one folder per file.
    pub fn file_dir(&self, source: &str, path: &str) -> PathBuf {
        self.cache_dir
            .join("subs")
            .join(short_hash(&format!("{source}\0{path}"), 12))
    }

    /// The file a finished track is cached in.
    pub fn track_file(&self, source: &str, path: &str, t: &Track) -> PathBuf {
        let dir = self.file_dir(source, path);
        match t {
            Track::Transcribe => dir.join("ai-transcribe.vtt"),
            Track::Translate {
                source_vtt,
                target_code,
                ..
            } => dir.join(format!(
                "ai-translate-{}-{}.vtt",
                short_hash(source_vtt, 6),
                target_code
            )),
        }
    }

    /// The finished transcription of a file, if there is one.
    pub async fn cached_transcript(&self, source: &str, path: &str) -> Option<String> {
        tokio::fs::read_to_string(self.track_file(source, path, &Track::Transcribe))
            .await
            .ok()
    }

    /// A track as far as it is generated; starts the job the first time it is asked for.
    /// Cached files are served even when the budget is used up, but not with the kill switch on.
    pub async fn track(
        self: &Arc<Self>,
        pb: &Arc<PlaybackService>,
        source: &str,
        path: &str,
        t: Track,
    ) -> Result<TrackResult> {
        let feature = match t {
            Track::Transcribe => Feature::Subtitles,
            Track::Translate { .. } => Feature::Translation,
        };
        let s = self.gate(feature)?;
        let file = self.track_file(source, path, &t);
        if let Ok(text) = tokio::fs::read_to_string(&file).await {
            return Ok(TrackResult {
                vtt: text,
                state: JobState::Done,
                progress: 1.0,
                error: None,
            });
        }
        let key = file.to_string_lossy().into_owned();
        let existing = self.jobs.lock().unwrap().get(&key).cloned();
        if let Some(j) = existing {
            let failed_long_ago = j.finished.lock().unwrap().is_some_and(|t| {
                j.status.lock().unwrap().0 == JobState::Failed
                    && t.elapsed() > Duration::from_secs(20)
            });
            if !failed_long_ago {
                return Ok(j.snapshot());
            }
        }
        self.check_budget(&s, feature).await?;
        let job = JobShared::new();
        self.jobs.lock().unwrap().insert(key.clone(), job.clone());
        let (me, pb, source, path) = (self.clone(), pb.clone(), source.to_owned(), path.to_owned());
        let j2 = job.clone();
        tokio::spawn(async move {
            let r = match t {
                Track::Transcribe => me.run_transcribe(&pb, &j2, &source, &path, &file).await,
                Track::Translate {
                    source_vtt,
                    source_name,
                    target_name,
                    target_code,
                } => {
                    me.run_translate(
                        &j2,
                        &file,
                        &source_vtt,
                        source_name.as_deref(),
                        &target_name,
                        &target_code,
                    )
                    .await
                }
            };
            if let Err(e) = &r {
                tracing::warn!(file = %path, "AI subtitle job failed: {e}");
            }
            j2.finish(&r);
            if r.is_ok() {
                me.jobs.lock().unwrap().remove(&key);
            }
        });
        Ok(job.snapshot())
    }

    async fn run_transcribe(
        &self,
        pb: &Arc<PlaybackService>,
        job: &Arc<JobShared>,
        source: &str,
        path: &str,
        final_path: &Path,
    ) -> Result<()> {
        let _permit = self
            .stt_gate
            .acquire()
            .await
            .map_err(|_| AiError::Other("shutting down".into()))?;
        let dir = final_path.parent().unwrap_or(Path::new(".")).to_owned();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| AiError::Other(e.to_string()))?;
        let probe = pb
            .probe(source, path)
            .await
            .map_err(|e| AiError::Other(format!("could not look at the file: {e}")))?;
        let total = probe
            .duration_ms
            .filter(|d| *d > 0)
            .map(|d| d as f64 / 1000.0);
        let audio = probe
            .streams
            .iter()
            .filter(|s| s.kind == "audio")
            .min_by_key(|s| !s.default);
        let stream = audio.map(|a| a.index);
        let tag_lang = audio
            .and_then(|a| a.language.as_deref())
            .and_then(tachyon_playback::subs::language_info)
            .map(|l| l.0.to_owned());
        let forced = Some(self.settings().stt.language.clone()).filter(|l| !l.is_empty());
        let lang = forced.or(tag_lang);
        let url = pb.loopback_url(source, path);
        let ffmpeg = pb.config().ffmpeg.path.clone();
        let part = dir.join("ai-transcribe.part.json");
        let wav_path = dir.join("chunk.wav");

        let (mut cues, mut at) = (Vec::<Cue>::new(), 0.0f64);
        if let Ok(text) = tokio::fs::read_to_string(&part).await {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                at = v.get("next").and_then(Value::as_f64).unwrap_or(0.0);
                for c in v
                    .get("cues")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let (Some(s), Some(e), Some(t)) = (
                        c.get("s").and_then(Value::as_i64),
                        c.get("e").and_then(Value::as_i64),
                        c.get("t").and_then(Value::as_str),
                    ) {
                        cues.push(Cue {
                            start_ms: s,
                            end_ms: e,
                            text: t.to_owned(),
                        });
                    }
                }
            }
        }
        if at > 0.0 {
            job.progress(total.map(|t| at / t).unwrap_or(0.0), vtt::write(&cues));
        }
        loop {
            if total.is_some_and(|t| at >= t - 0.05) {
                break;
            }
            let len = transcribe::chunk_len(at).min(total.map(|t| t - at).unwrap_or(f64::MAX));
            let args = transcribe::ffmpeg_args(&url, stream, at, len, &wav_path.to_string_lossy());
            let out = tokio::time::timeout(
                Duration::from_secs(600),
                tokio::process::Command::new(&ffmpeg)
                    .args(&args)
                    .stdin(std::process::Stdio::null())
                    .kill_on_drop(true)
                    .output(),
            )
            .await
            .map_err(|_| AiError::Other("extracting the audio timed out".into()))?
            .map_err(|e| AiError::Other(format!("could not run ffmpeg: {e}")))?;
            if !out.status.success() {
                if at > 0.0 && total.is_none() {
                    break; // ran past the end of a file of unknown length
                }
                let err = String::from_utf8_lossy(&out.stderr);
                return Err(AiError::Other(format!(
                    "ffmpeg could not extract the audio: {}",
                    err.trim().lines().last().unwrap_or("")
                )));
            }
            let wav = tokio::fs::read(&wav_path)
                .await
                .map_err(|e| AiError::Other(e.to_string()))?;
            let secs = transcribe::wav_seconds(&wav);
            if secs < 0.2 {
                break;
            }
            if !transcribe::is_silent(&wav) {
                let s = self.gate(Feature::Subtitles)?;
                self.check_budget(&s, Feature::Subtitles).await?;
                let stt = SttClient::new(self.http.clone(), &s)?;
                let tr = stt
                    .transcribe(&wav, "chunk.wav", "audio/wav", lang.as_deref(), secs)
                    .await?;
                self.record(Feature::Subtitles, 0, 0, secs.round() as i64, 0)
                    .await;
                transcribe::append(&mut cues, transcribe::stitch(at, at + secs, &tr.segments));
            }
            at += transcribe::chunk_len(at);
            let text = vtt::write(&cues);
            let saved = json!({ "next": at, "cues": cues.iter().map(|c| json!({"s": c.start_ms, "e": c.end_ms, "t": c.text})).collect::<Vec<_>>() });
            let _ = write_atomic(&part, saved.to_string().as_bytes()).await;
            job.progress(total.map(|t| (at / t).min(0.999)).unwrap_or(0.5), text);
        }
        write_atomic(final_path, vtt::write(&cues).as_bytes())
            .await
            .map_err(|e| AiError::Other(e.to_string()))?;
        let _ = tokio::fs::remove_file(&part).await;
        let _ = tokio::fs::remove_file(&wav_path).await;
        Ok(())
    }

    /// Translate `cues[range]`; the cues that could not be translated after retries and
    /// splitting keep their original text. Returns the texts and how many were left as they were.
    pub async fn translate_batch(
        &self,
        cues: &[Cue],
        range: Range<usize>,
        source_name: Option<&str>,
        target_name: &str,
    ) -> Result<(Vec<String>, usize)> {
        let system = translate::system_prompt(target_name, source_name);
        let mut out: Vec<Option<String>> = vec![None; range.len()];
        let mut fallback = 0usize;
        let mut work = vec![range.clone()];
        while let Some(r) = work.pop() {
            let expected: Vec<usize> = r.clone().map(|i| i + 1).collect();
            let mut complaint: Option<String> = None;
            let mut done = false;
            for _ in 0..3 {
                let user = translate::user_prompt(cues, r.clone(), complaint.as_deref().map(|c| format!("Your previous answer was rejected: {c}. Answer again with only the corrected JSON array.")).as_deref());
                let chars: usize = r.clone().map(|i| cues[i].text.len()).sum();
                let max_tokens = (chars as u32 / 2 + 300).clamp(512, 8000);
                let c = self
                    .complete(
                        Feature::Translation,
                        &LlmRequest {
                            system: &system,
                            user: &user,
                            max_tokens,
                            json: true,
                            images: &[],
                        },
                    )
                    .await?;
                match translate::parse_answer(&c.text, &expected) {
                    Ok(texts) => {
                        for (k, t) in texts.into_iter().enumerate() {
                            out[r.start - range.start + k] = Some(t);
                        }
                        done = true;
                        break;
                    }
                    Err(e) => complaint = Some(e),
                }
            }
            if !done {
                if r.len() > 1 {
                    let mid = r.start + r.len() / 2;
                    work.push(mid..r.end);
                    work.push(r.start..mid);
                } else {
                    out[r.start - range.start] = Some(cues[r.start].text.clone());
                    fallback += 1;
                }
            }
        }
        Ok((
            out.into_iter().map(|t| t.unwrap_or_default()).collect(),
            fallback,
        ))
    }

    async fn run_translate(
        &self,
        job: &Arc<JobShared>,
        final_path: &Path,
        source_vtt: &str,
        source_name: Option<&str>,
        target_name: &str,
        _code: &str,
    ) -> Result<()> {
        let _permit = self
            .translate_gate
            .acquire()
            .await
            .map_err(|_| AiError::Other("shutting down".into()))?;
        let dir = final_path.parent().unwrap_or(Path::new(".")).to_owned();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| AiError::Other(e.to_string()))?;
        let cues = vtt::parse(source_vtt);
        if cues.is_empty() {
            return Err(AiError::Other(
                "the subtitle track has no text to translate".into(),
            ));
        }
        let part = final_path.with_extension("part.json");
        let mut texts: Vec<Option<String>> = vec![None; cues.len()];
        if let Ok(text) = tokio::fs::read_to_string(&part).await {
            if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(&text) {
                if a.len() == cues.len() {
                    for (i, v) in a.iter().enumerate() {
                        texts[i] = v.as_str().map(str::to_owned);
                    }
                }
            }
        }
        let render = |texts: &[Option<String>]| -> String {
            let done: Vec<Cue> = cues
                .iter()
                .zip(texts)
                .filter_map(|(c, t)| {
                    t.as_ref().map(|t| Cue {
                        text: t.clone(),
                        ..c.clone()
                    })
                })
                .collect();
            vtt::write(&done)
        };
        let mut left_alone = 0usize;
        for r in translate::make_batches(&cues, Limits::default()) {
            if texts[r.clone()].iter().all(Option::is_some) {
                continue;
            }
            let (out, fb) = self
                .translate_batch(&cues, r.clone(), source_name, target_name)
                .await?;
            left_alone += fb;
            for (k, t) in out.into_iter().enumerate() {
                texts[r.start + k] = Some(t);
            }
            let done = texts.iter().filter(|t| t.is_some()).count();
            let _ = write_atomic(
                &part,
                serde_json::to_string(&texts).unwrap_or_default().as_bytes(),
            )
            .await;
            job.progress(done as f64 / cues.len() as f64 * 0.999, render(&texts));
        }
        if left_alone > 0 {
            tracing::info!(
                left_alone,
                "some cues could not be translated and kept their original text"
            );
        }
        write_atomic(final_path, render(&texts).as_bytes())
            .await
            .map_err(|e| AiError::Other(e.to_string()))?;
        let _ = tokio::fs::remove_file(&part).await;
        Ok(())
    }
}
