//! One shared dub pipeline per (file, audio track, language, voice). Viewers attach to it; it
//! works through the film chunk by chunk a little ahead of the furthest-behind watcher, and
//! turns what it has into audio segments when they are asked for.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use serde_json::{json, Value};

use super::cache::{self, write_atomic};
use super::mixer::{self, MixLine, Run};
use super::plan::{self, Line, Placed, CHUNK_SECS, SEG_SECS};
use super::speakers;
use super::{DubInput, DubIo, DubParams, DubStatus, Mix};
use crate::error::{AiError, Result};
use crate::stt::Segment;
use crate::{transcribe, translate};

/// A viewer with no request for this long has gone: the pipeline stops working for them.
pub const IDLE_SECS: u64 = 60;
/// A segment that is not ready this long after it was asked for is answered with the original.
pub const LATE_SECS: u64 = 3;
const TRIES: u32 = 3;
/// Voice cloning: a line must be this long to be a sample, a chunk gives at most this much per
/// speaker, a voice needs at least [`REF_MIN_SECS`] of its speech and never uses more than
/// [`REF_MAX_SECS`].
const REF_MIN_LINE_SECS: f64 = 1.2;
const REF_PER_CHUNK_SECS: f64 = 10.0;
const REF_MIN_SECS: f64 = 8.0;
const REF_MAX_SECS: f64 = 30.0;

/// How a pre-dub run of one film ended.
#[derive(Debug, Clone, PartialEq)]
pub enum PreDubOutcome {
    /// Every chunk was worked through (`failed` of them could not be dubbed and keep the
    /// original sound).
    Done { total: usize, failed: usize },
    /// Someone started watching: `done` of `total` chunks are ready; the rest waits.
    Interrupted { done: usize, total: usize },
}

#[derive(Clone)]
enum ChunkState {
    Ready(Arc<Vec<Placed>>),
    /// Nothing to dub here (no speech, the budget is used up, or it failed too often): the
    /// original sound plays.
    Skipped,
}

struct Viewer {
    pos: f64,
    /// Started ahead of time (the viewer has not asked for the dub): only the first seconds
    /// are made, until the viewer does.
    warm: bool,
    paused: bool,
    seen: Instant,
    last_dub_request: Option<Instant>,
    mixes: HashSet<Mix>,
}

#[derive(Default)]
struct Inner {
    viewers: HashMap<String, Viewer>,
    chunks: HashMap<usize, ChunkState>,
    working: HashSet<usize>,
    tries: HashMap<usize, (u32, Instant)>,
    error: Option<String>,
    blocked: bool,
    avg_chunk_secs: Option<f64>,
}

pub struct Pipeline {
    pub key: String,
    track_key: String,
    io: Arc<dyn DubIo>,
    input: DubInput,
    params: DubParams,
    dir: PathBuf,
    inner: Mutex<Inner>,
    wake: tokio::sync::Notify,
    render_lock: tokio::sync::Mutex<()>,
    stt_locks: Mutex<HashMap<usize, Arc<tokio::sync::Mutex<()>>>>,
    tts_gate: Arc<tokio::sync::Semaphore>,
    init: tokio::sync::OnceCell<Bytes>,
    /// Bumped when a viewer jumps somewhere else: work for the old place is dropped.
    generation: AtomicU64,
    running: AtomicBool,
    /// Pre-dubbing: every chunk is wanted, whether or not anyone watches.
    forced: AtomicBool,
    /// Cloned voices by speaker cluster, and the clusters that could not be cloned.
    voices: Mutex<HashMap<u8, String>>,
    clone_failed: Mutex<HashSet<u8>>,
    clone_lock: tokio::sync::Mutex<()>,
    on_exit: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

fn other(e: impl std::fmt::Display) -> AiError {
    AiError::Other(e.to_string())
}

impl Pipeline {
    pub fn new(io: Arc<dyn DubIo>, input: DubInput, params: DubParams, dir: PathBuf) -> Arc<Self> {
        let key = cache::dub_key(
            &input.file_key,
            input.audio_stream,
            &params.lang,
            &params.voice,
        );
        let track_key = cache::track_key(&input.file_key, input.audio_stream);
        Arc::new(Self {
            key,
            track_key,
            io,
            input,
            params,
            dir,
            inner: Default::default(),
            wake: Default::default(),
            render_lock: Default::default(),
            stt_locks: Default::default(),
            tts_gate: Arc::new(tokio::sync::Semaphore::new(3)),
            init: Default::default(),
            generation: AtomicU64::new(0),
            running: AtomicBool::new(false),
            forced: AtomicBool::new(false),
            voices: Default::default(),
            clone_failed: Default::default(),
            clone_lock: Default::default(),
            on_exit: Default::default(),
        })
    }

    pub fn set_on_exit(&self, f: impl FnOnce() + Send + 'static) {
        *self.on_exit.lock().unwrap() = Some(Box::new(f));
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn total_secs(&self) -> f64 {
        self.input.total_secs
    }

    fn lead(&self) -> f64 {
        plan::clamp_lead(self.params.lead_secs)
    }

    // ---- viewers --------------------------------------------------------------------------

    /// A viewer starts (or restarts) watching from `pos` seconds, wanting `mix`.
    pub fn attach(self: &Arc<Self>, session: &str, pos: f64, mix: Mix) {
        self.attach_as(session, pos, mix, false);
    }

    /// A viewer who has not asked for the dub yet (a play started with a dub language set):
    /// the first seconds are made so that it starts at once if they do.
    pub fn warm(self: &Arc<Self>, session: &str, pos: f64) {
        self.attach_as(session, pos, Mix::Original, true);
    }

    fn attach_as(self: &Arc<Self>, session: &str, pos: f64, mix: Mix, warm: bool) {
        {
            let mut i = self.inner.lock().unwrap();
            let v = i
                .viewers
                .entry(session.to_owned())
                .or_insert_with(|| Viewer {
                    pos,
                    warm,
                    paused: false,
                    seen: Instant::now(),
                    last_dub_request: None,
                    mixes: HashSet::new(),
                });
            v.seen = Instant::now();
            if !warm {
                v.warm = false;
            }
            if mix != Mix::Original {
                v.mixes.insert(mix);
            }
        }
        self.position(session, pos, true);
        if !self.running.swap(true, Ordering::SeqCst) {
            let me = self.clone();
            tokio::spawn(async move { me.run().await });
        }
        self.wake.notify_waiters();
    }

    pub fn detach(&self, session: &str) {
        self.inner.lock().unwrap().viewers.remove(session);
        self.wake.notify_waiters();
    }

    pub fn has_viewer(&self, session: &str) -> bool {
        self.inner.lock().unwrap().viewers.contains_key(session)
    }

    fn touch(&self, session: &str, mix: Mix) {
        if let Some(v) = self.inner.lock().unwrap().viewers.get_mut(session) {
            v.seen = Instant::now();
            v.warm = false;
            if mix != Mix::Original {
                v.mixes.insert(mix);
            }
        }
    }

    /// The viewer is at `pos`. `from_dub`: the request was for the dub itself (the video's own
    /// segment requests only count when the dub has been quiet). A jump away from the planned
    /// window is a seek: the generation moves on and work for the old place is dropped.
    pub fn position(&self, session: &str, pos: f64, from_dub: bool) {
        let lead = self.lead();
        let mut seek = false;
        {
            let mut i = self.inner.lock().unwrap();
            let Some(v) = i.viewers.get_mut(session) else {
                return;
            };
            let now = Instant::now();
            if !from_dub
                && v.last_dub_request
                    .is_some_and(|t| now.duration_since(t) < Duration::from_secs(8))
            {
                return;
            }
            if from_dub {
                v.last_dub_request = Some(now);
            }
            v.seen = if from_dub { now } else { v.seen };
            let forward = pos > v.pos + lead + CHUNK_SECS;
            let back = pos + 2.0 * SEG_SECS < v.pos;
            if forward || back {
                seek = true;
                v.pos = pos;
            } else {
                v.pos = v.pos.max(pos);
            }
        }
        if seek {
            self.generation.fetch_add(1, Ordering::SeqCst);
            self.wake.notify_waiters();
        }
    }

    pub fn set_paused(&self, session: &str, paused: bool) {
        if let Some(v) = self.inner.lock().unwrap().viewers.get_mut(session) {
            v.paused = paused;
        }
        self.wake.notify_waiters();
    }

    pub fn status(&self, session: &str) -> DubStatus {
        let i = self.inner.lock().unwrap();
        let Some(v) = i.viewers.get(session) else {
            return DubStatus {
                state: "idle",
                lead_secs: 0.0,
                eta_secs: None,
                error: i.error.clone(),
            };
        };
        let mut seg = (v.pos / SEG_SECS).floor() as usize;
        let n = plan::seg_count(self.input.total_secs);
        let mut ready = 0usize;
        while seg < n
            && matches!(
                i.chunks.get(&plan::chunk_of_seg(seg)),
                Some(ChunkState::Ready(_))
            )
        {
            ready += 1;
            seg += 1;
        }
        let lead_secs = ready as f64 * SEG_SECS;
        let here = i.chunks.get(&plan::chunk_of_time(v.pos));
        let need = plan::LEAD_FLOOR as f64;
        if lead_secs >= need.min(self.input.total_secs - v.pos).max(SEG_SECS) {
            return DubStatus {
                state: "ready",
                lead_secs,
                eta_secs: Some(0.0),
                error: i.error.clone(),
            };
        }
        if matches!(here, Some(ChunkState::Skipped))
            || (i.blocked && !i.working.contains(&plan::chunk_of_time(v.pos)))
        {
            let stopped = i.blocked;
            return DubStatus {
                state: if stopped { "stopped" } else { "failed" },
                lead_secs,
                eta_secs: None,
                error: i.error.clone(),
            };
        }
        let first = plan::chunk_of_time(v.pos);
        let last = plan::chunk_of_time(v.pos + need);
        let missing = (first..=last)
            .filter(|c| !matches!(i.chunks.get(c), Some(ChunkState::Ready(_))))
            .count() as f64;
        let each = i.avg_chunk_secs.unwrap_or(10.0);
        DubStatus {
            state: "preparing",
            lead_secs,
            eta_secs: Some((missing * each / missing.clamp(1.0, 3.0)).round()),
            error: i.error.clone(),
        }
    }

    // ---- the worker -----------------------------------------------------------------------

    fn wanted(&self, c: usize) -> bool {
        if self.forced.load(Ordering::SeqCst) {
            return true;
        }
        let lead = self.lead();
        let i = self.inner.lock().unwrap();
        i.viewers.values().any(|v| {
            let lo = plan::chunk_of_time(v.pos).saturating_sub(1);
            let hi = plan::chunk_of_time(v.pos + lead) + 1;
            (lo..=hi).contains(&c)
        })
    }

    /// The chunks to work on next, or None when nobody is watching any more.
    fn next_chunks(&self) -> Option<Vec<usize>> {
        let lead = self.lead();
        let first_secs = self.params.first_secs as f64;
        let total = plan::chunk_count(self.input.total_secs);
        let mut i = self.inner.lock().unwrap();
        let idle = Duration::from_secs(IDLE_SECS);
        i.viewers.retain(|_, v| v.seen.elapsed() < idle);
        if i.viewers.is_empty() {
            return None;
        }
        let mut order: Vec<(f64, bool)> = i
            .viewers
            .values()
            .filter(|v| !v.paused)
            .map(|v| (v.pos, v.warm))
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = vec![];
        let mut cold = false;
        for (pos, warm) in order {
            let here = plan::chunk_of_time(pos);
            // nothing ready yet at this place: make the first stretch fast, in parallel
            let started = matches!(i.chunks.get(&here), Some(ChunkState::Ready(_)));
            cold |= !started;
            let reach = if warm {
                first_secs
            } else if started {
                lead
            } else {
                lead.max(first_secs)
            };
            let last = plan::chunk_of_time(pos + reach).min(total.saturating_sub(1));
            for c in here..=last {
                if i.chunks.contains_key(&c) || i.working.contains(&c) || out.contains(&c) {
                    continue;
                }
                if let Some((n, at)) = i.tries.get(&c) {
                    if *n > 0 && at.elapsed() < Duration::from_secs(8) {
                        continue;
                    }
                }
                out.push(c);
            }
        }
        out.truncate(if cold { 3 } else { 2 });
        for c in &out {
            i.working.insert(*c);
        }
        Some(out)
    }

    async fn run(self: Arc<Self>) {
        while let Some(todo) = self.next_chunks() {
            if todo.is_empty() {
                tokio::select! {
                    _ = self.wake.notified() => {}
                    _ = tokio::time::sleep(Duration::from_millis(1000)) => {}
                }
                continue;
            }
            let mut tasks = vec![];
            for c in todo {
                let me = self.clone();
                tasks.push(tokio::spawn(async move { me.do_chunk(c).await }));
            }
            for t in tasks {
                let _ = t.await;
            }
        }
        self.running.store(false, Ordering::SeqCst);
        if let Some(f) = self.on_exit.lock().unwrap().take() {
            f();
        }
    }

    async fn do_chunk(self: Arc<Self>, c: usize) {
        let t0 = Instant::now();
        let r = self.process_chunk(c).await;
        {
            let mut i = self.inner.lock().unwrap();
            i.working.remove(&c);
            match r {
                Ok(Some(placed)) => {
                    i.chunks.insert(c, ChunkState::Ready(Arc::new(placed)));
                    i.tries.remove(&c);
                    let took = t0.elapsed().as_secs_f64();
                    i.avg_chunk_secs =
                        Some(i.avg_chunk_secs.map_or(took, |a| a * 0.7 + took * 0.3));
                }
                Ok(None) => {}
                Err(e) if e.is_stop() => {
                    tracing::warn!("dubbing stopped: {e}");
                    i.blocked = true;
                    i.error = Some(e.to_string());
                    i.chunks.insert(c, ChunkState::Skipped);
                }
                Err(e) => {
                    tracing::warn!(chunk = c, "dubbing a chunk failed: {e}");
                    i.error = Some(e.to_string());
                    let n = i.tries.get(&c).map_or(0, |t| t.0) + 1;
                    i.tries.insert(c, (n, Instant::now()));
                    if n >= TRIES {
                        i.chunks.insert(c, ChunkState::Skipped);
                    }
                }
            }
        }
        self.wake.notify_waiters();
        // make the audio for what the viewers asked for, while the next chunk is worked on
        let ready = matches!(
            self.inner.lock().unwrap().chunks.get(&c),
            Some(ChunkState::Ready(_))
        );
        if ready {
            let mixes: Vec<Mix> = {
                let i = self.inner.lock().unwrap();
                let mut m: Vec<Mix> = i
                    .viewers
                    .values()
                    .flat_map(|v| v.mixes.iter().copied())
                    .collect();
                m.sort_by_key(|m| m.bit());
                m.dedup();
                m
            };
            for mix in mixes {
                let first = c * plan::CHUNK_SEGS;
                let n = plan::seg_count(self.input.total_secs);
                if first < n {
                    let _ = self.ensure_segments(first, mix).await;
                }
            }
        }
    }

    // ---- one chunk: hear, translate, speak ------------------------------------------------

    fn rel(&self, kind: &str, name: &str) -> String {
        let key = if kind == "stt" {
            &self.track_key
        } else {
            &self.key
        };
        format!("{key}/{kind}/{name}")
    }

    async fn read_json(&self, rel: &str) -> Option<Value> {
        let t = tokio::fs::read(self.dir.join(rel)).await.ok()?;
        serde_json::from_slice(&t).ok()
    }

    async fn save_json(
        &self,
        key: &str,
        kind: &str,
        idx: usize,
        rel: &str,
        v: &Value,
    ) -> Result<()> {
        let data = v.to_string();
        write_atomic(&self.dir.join(rel), data.as_bytes())
            .await
            .map_err(other)?;
        self.io
            .index_put(key, kind, idx as i32, rel, data.len() as i64)
            .await;
        Ok(())
    }

    /// What speech-to-text heard in chunk `c`'s window (cached): segments with times from the
    /// window start.
    async fn heard(&self, c: usize) -> Result<Option<Vec<Segment>>> {
        let lock = self.stt_locks.lock().unwrap().entry(c).or_default().clone();
        let _g = lock.lock().await;
        let rel = self.rel("stt", &format!("{c}.json"));
        if let Some(v) = self.read_json(&rel).await {
            self.io.index_touch(&self.track_key, "stt", c as i32).await;
            let segs = v["segs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| {
                    Some(Segment {
                        start: s["s"].as_f64()?,
                        end: s["e"].as_f64()?,
                        text: s["t"].as_str()?.to_owned(),
                    })
                })
                .collect();
            return Ok(Some(segs));
        }
        if !self.wanted(c) {
            return Ok(None);
        }
        let (start, len) = plan::stt_window(c, self.input.total_secs);
        let work = self.work_dir().await?;
        let wav_path = work.join(format!("w{c}.wav"));
        let args = transcribe::ffmpeg_args(
            &self.input.url,
            self.input.audio_stream,
            start,
            len,
            &wav_path.to_string_lossy(),
        );
        let r = mixer::run(&self.input.ffmpeg, &args, None, "extract the audio").await;
        let wav = match r {
            Ok(_) => tokio::fs::read(&wav_path).await.map_err(other),
            Err(e) => Err(e),
        };
        let _ = tokio::fs::remove_file(&wav_path).await;
        let wav = wav?;
        let secs = transcribe::wav_seconds(&wav);
        let segs = if secs < 0.3 || transcribe::is_silent(&wav) {
            vec![]
        } else {
            self.io
                .stt(&wav, self.input.source_lang.as_deref(), secs)
                .await?
                .segments
        };
        // who speaks each segment (a pitch band), and clean samples of each voice for cloning
        let spk = self.label_speakers(c, &wav, &segs).await;
        let v = json!({
            "segs": segs.iter().map(|s| json!({"s": s.start, "e": s.end, "t": s.text})).collect::<Vec<_>>(),
            "spk": spk,
        });
        self.save_json(&self.track_key, "stt", c, &rel, &v).await?;
        Ok(Some(segs))
    }

    /// The speaker cluster of each segment (parallel to `segs`), measured on the window's audio.
    /// While cloning is on, short clean samples of each cluster's speech are kept for it.
    async fn label_speakers(&self, c: usize, wav: &[u8], segs: &[Segment]) -> Vec<Option<u8>> {
        let Some((samples, rate)) = speakers::read_wav(wav) else {
            return vec![None; segs.len()];
        };
        // samples are only kept until a voice has been made from them
        let cloning =
            self.io.can_clone() && self.voices.lock().unwrap().len() < speakers::CLUSTERS as usize;
        let mut kept = [0.0f64; speakers::CLUSTERS as usize];
        let mut pcm: [Vec<i16>; speakers::CLUSTERS as usize] = Default::default();
        let out: Vec<Option<u8>> = segs
            .iter()
            .map(|s| {
                let part = speakers::slice(&samples, rate, s.start, s.end);
                let k = speakers::label(part, rate)?;
                let secs = part.len() as f64 / rate as f64;
                // lines that start in this chunk, long enough to hear a voice in, not too much per chunk
                if cloning
                    && plan::speakable(&s.text)
                    && s.start < CHUNK_SECS
                    && secs >= REF_MIN_LINE_SECS
                    && kept[k as usize] < REF_PER_CHUNK_SECS
                {
                    kept[k as usize] += secs;
                    pcm[k as usize].extend_from_slice(part);
                }
                Some(k)
            })
            .collect();
        for (k, p) in pcm.iter().enumerate() {
            if p.is_empty() {
                continue;
            }
            let rel = format!("{}/ref/{c}-{k}.wav", self.track_key);
            let w = speakers::wav16k(p);
            if write_atomic(&self.dir.join(&rel), &w).await.is_ok() {
                self.io
                    .index_put(
                        &self.track_key,
                        "ref",
                        (c * speakers::CLUSTERS as usize + k) as i32,
                        &rel,
                        w.len() as i64,
                    )
                    .await;
            }
        }
        out
    }

    /// The speaker cluster of each of `lines`, by the segments they came from.
    async fn line_speakers(&self, c: usize, lines: &[Line]) -> Vec<Option<u8>> {
        let rel = self.rel("stt", &format!("{c}.json"));
        let Some(v) = self.read_json(&rel).await else {
            return vec![None; lines.len()];
        };
        let c0 = c as f64 * CHUNK_SECS;
        let segs: Vec<(f64, f64, Option<u8>)> = v["segs"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(i, s)| {
                Some((
                    c0 + s["s"].as_f64()?,
                    c0 + s["e"].as_f64()?,
                    v["spk"][i].as_u64().map(|k| k as u8),
                ))
            })
            .collect();
        lines
            .iter()
            .map(|l| {
                segs.iter()
                    .map(|(a, b, k)| ((l.end.min(*b) - l.start.max(*a)), *k))
                    .filter(|(o, _)| *o > 0.0)
                    .max_by(|x, y| x.0.total_cmp(&y.0))
                    .and_then(|(_, k)| k)
            })
            .collect()
    }

    /// The cloned voice for speaker cluster `k` of this film, made from its own audio the first
    /// time enough of that voice has been heard (cached for the file, language-free). None
    /// while there is too little of it, when cloning is off or unsupported, or when it failed:
    /// the line is then spoken in the ordinary voice.
    async fn cloned_voice(&self, k: u8) -> Option<String> {
        if !self.io.settings().dubbing.voice_cloning || !self.io.can_clone() {
            return None;
        }
        if let Some(v) = self.voices.lock().unwrap().get(&k) {
            return Some(v.clone());
        }
        let _g = self.clone_lock.lock().await;
        if let Some(v) = self.voices.lock().unwrap().get(&k) {
            return Some(v.clone());
        }
        let rel = format!("{}/voice/{k}.json", self.track_key);
        if let Some(v) = self.read_json(&rel).await {
            if let Some(id) = v["voiceId"].as_str() {
                self.io
                    .index_touch(&self.track_key, "voice", k as i32)
                    .await;
                self.voices.lock().unwrap().insert(k, id.to_owned());
                return Some(id.to_owned());
            }
        }
        if self.clone_failed.lock().unwrap().contains(&k) {
            return None;
        }
        // the earliest samples of this voice, up to a limit
        let dir = self.dir.join(&self.track_key).join("ref");
        let mut found: Vec<(usize, PathBuf)> = vec![];
        let mut rd = tokio::fs::read_dir(&dir).await.ok()?;
        while let Ok(Some(e)) = rd.next_entry().await {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(&format!("-{k}.wav")) else {
                continue;
            };
            if let Ok(n) = stem.parse::<usize>() {
                found.push((n, e.path()));
            }
        }
        found.sort();
        let mut pcm: Vec<i16> = vec![];
        for (_, path) in &found {
            if pcm.len() as f64 / speakers::STT_RATE as f64 >= REF_MAX_SECS {
                break;
            }
            if let Some((s, _)) = tokio::fs::read(path)
                .await
                .ok()
                .and_then(|b| speakers::read_wav(&b))
            {
                pcm.extend(s);
            }
        }
        if (pcm.len() as f64 / speakers::STT_RATE as f64) < REF_MIN_SECS {
            return None;
        }
        let sample = speakers::wav16k(&pcm);
        let name = format!(
            "Tachyon dub {} {k}",
            &self.track_key[..8.min(self.track_key.len())]
        );
        match self.io.clone_voice(&name, sample).await {
            Ok(id) => {
                let v = json!({ "voiceId": id, "cluster": k });
                if self
                    .save_json(&self.track_key, "voice", k as usize, &rel, &v)
                    .await
                    .is_err()
                {
                    // without the record the voice could not be deleted later: delete it now
                    tracing::warn!("a cloned voice could not be recorded");
                    return None;
                }
                self.voices.lock().unwrap().insert(k, id.clone());
                // the samples have done their job
                for (n, path) in &found {
                    let _ = tokio::fs::remove_file(path).await;
                    let idx = n * speakers::CLUSTERS as usize + k as usize;
                    self.io
                        .index_forget(&self.track_key, "ref", idx as i32)
                        .await;
                }
                Some(id)
            }
            Err(e) => {
                tracing::warn!("voice cloning failed, the ordinary voice is used: {e}");
                self.clone_failed.lock().unwrap().insert(k);
                None
            }
        }
    }

    async fn work_dir(&self) -> Result<PathBuf> {
        let d = self.dir.join("work").join(&self.key);
        tokio::fs::create_dir_all(&d).await.map_err(other)?;
        Ok(d)
    }

    async fn lines_of(&self, c: usize) -> Result<Option<Vec<Line>>> {
        let prev_end = if c > 0 {
            match self.heard(c - 1).await? {
                Some(p) => plan::assign(c - 1, &p, None).last().map(|l| l.end),
                None => return Ok(None),
            }
        } else {
            None
        };
        let Some(segs) = self.heard(c).await? else {
            return Ok(None);
        };
        Ok(Some(plan::assign(c, &segs, prev_end)))
    }

    fn language_name(&self) -> String {
        crate::config::DUB_LANGUAGES
            .iter()
            .find(|(t, _)| t.eq_ignore_ascii_case(&self.params.lang))
            .map(|(_, n)| (*n).to_owned())
            .unwrap_or_else(|| self.params.lang.clone())
    }

    fn system_prompt(&self) -> String {
        let name = self.language_name();
        let tag = &self.params.lang;
        let from = self
            .input
            .source_lang
            .as_deref()
            .map(|s| format!("from {s} "))
            .unwrap_or_default();
        let dialect = if tag.eq_ignore_ascii_case("ar-EG") {
            " Write colloquial Egyptian Arabic (Masri) in Arabic script, the way people talk in Cairo, not Modern Standard Arabic."
        } else if tag.contains('-') {
            " Use the vocabulary and spelling of that region."
        } else {
            ""
        };
        format!(
            "You write the spoken lines for dubbing a film or TV episode {from}into {name} ({tag}).{dialect} \
The user message is JSON: \"context\" holds earlier lines as {{\"from\", \"to\"}} pairs, for continuity only (do not translate them); \
\"lines\" is an array of {{\"n\": <number>, \"t\": <what is said>, \"secs\": <how long it takes>}}. \
Answer with ONLY a JSON array of the same length and order, each item {{\"n\": <the same number>, \"t\": <the line to speak>}}. \
Rules: write what an actor would SAY: short, natural and speakable, taking about as long as \"secs\" (shorten rather than run over); \
keep the meaning and tone, keep names; numbers, abbreviations and symbols written the way they are spoken; \
no stage directions, no sound effects, no brackets, no quotation marks, no explanations; never merge, split, drop or add items."
        )
    }

    /// The lines of chunk `c` in the target language (cached).
    async fn translated(&self, c: usize, lines: &[Line]) -> Result<Vec<String>> {
        let rel = self.rel("tx", &format!("{c}.json"));
        if let Some(v) = self.read_json(&rel).await {
            let t: Vec<(String, String)> = v["lines"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|l| {
                    (
                        l["src"].as_str().unwrap_or("").to_owned(),
                        l["t"].as_str().unwrap_or("").to_owned(),
                    )
                })
                .collect();
            if t.len() == lines.len() && t.iter().zip(lines).all(|(a, b)| a.0 == b.text) {
                self.io.index_touch(&self.key, "tx", c as i32).await;
                return Ok(t.into_iter().map(|a| a.1).collect());
            }
        }
        // the end of the previous chunk, for continuity
        let mut context = vec![];
        if c > 0 {
            if let Some(v) = self
                .read_json(&self.rel("tx", &format!("{}.json", c - 1)))
                .await
            {
                let all: Vec<&Value> = v["lines"].as_array().into_iter().flatten().collect();
                for l in all.iter().rev().take(3).rev() {
                    context.push(json!({"from": l["src"], "to": l["t"]}));
                }
            }
        }
        let user = json!({
            "context": context,
            "lines": lines.iter().enumerate().map(|(k, l)| json!({"n": k + 1, "t": l.text, "secs": ((l.end - l.start) * 10.0).round() / 10.0})).collect::<Vec<_>>(),
        })
        .to_string();
        let system = self.system_prompt();
        let expected: Vec<usize> = (1..=lines.len()).collect();
        let chars: usize = lines.iter().map(|l| l.text.len()).sum();
        let max_tokens = (chars as u32 * 3 + 300).clamp(512, 4000);
        let mut complaint: Option<String> = None;
        let mut last = String::new();
        for _ in 0..3 {
            let u = match &complaint {
                Some(c) => format!("{user}\n\nYour previous answer was rejected: {c}. Answer again with only the corrected JSON array."),
                None => user.clone(),
            };
            let text = self.io.llm(&system, &u, max_tokens).await?;
            match translate::parse_answer(&text, &expected) {
                Ok(t) => {
                    let t: Vec<String> = t
                        .into_iter()
                        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
                        .collect();
                    let v = json!({ "lines": lines.iter().zip(&t).map(|(l, t)| json!({"s": l.start, "e": l.end, "src": l.text, "t": t})).collect::<Vec<_>>() });
                    self.save_json(&self.key, "tx", c, &rel, &v).await?;
                    return Ok(t);
                }
                Err(e) => {
                    last = e.clone();
                    complaint = Some(e);
                }
            }
        }
        Err(AiError::Invalid(last))
    }

    /// Speech for `text`: `(file relative to the dub folder, seconds)`. Cached by language,
    /// voice and words, so a repeated line costs nothing.
    async fn spoken(&self, text: &str, voice: &str) -> Result<(String, f64)> {
        let (rel, vkey, idx) = cache::tts_entry(&self.params.lang, voice, text);
        let path = self.dir.join(&rel);
        if let Ok(m) = tokio::fs::metadata(&path).await {
            if m.len() > 44 {
                self.io.index_touch(&vkey, "tts", idx).await;
                return Ok((rel, mixer::wav_secs(m.len())));
            }
        }
        let _permit = self.tts_gate.acquire().await.map_err(other)?;
        let audio = self.io.tts(text, voice, &self.params.lang).await?;
        let pcm = mixer::run(
            &self.input.ffmpeg,
            &mixer::decode_args(),
            Some(audio.bytes),
            "read the speech",
        )
        .await?;
        let secs = pcm.len() as f64 / (mixer::TTS_RATE as f64 * 2.0);
        if secs < 0.05 {
            return Err(AiError::Invalid("the speech is empty".into()));
        }
        let wav = mixer::wav(&pcm);
        write_atomic(&path, &wav).await.map_err(other)?;
        self.io
            .index_put(&vkey, "tts", idx, &rel, wav.len() as i64)
            .await;
        Ok((rel, secs))
    }

    /// Everything for chunk `c`. None: nobody needs it any more.
    async fn process_chunk(self: &Arc<Self>, c: usize) -> Result<Option<Vec<Placed>>> {
        let Some(lines) = self.lines_of(c).await? else {
            return Ok(None);
        };
        if lines.is_empty() {
            return Ok(Some(vec![]));
        }
        if !self.wanted(c) {
            return Ok(None);
        }
        let texts = self.translated(c, &lines).await?;
        if !self.wanted(c) {
            return Ok(None);
        }
        // each line in the voice of its speaker when cloning is on (else the language's voice)
        let mut voices = vec![self.params.voice.clone(); texts.len()];
        if self.io.settings().dubbing.voice_cloning {
            for (k, who) in self.line_speakers(c, &lines).await.into_iter().enumerate() {
                if let Some(v) = match who {
                    Some(who) => self.cloned_voice(who).await,
                    None => None,
                } {
                    voices[k] = v;
                }
            }
        }
        let mut tasks = vec![];
        for (t, voice) in texts.iter().zip(voices) {
            let me = self.clone();
            let t = t.clone();
            tasks.push(tokio::spawn(async move {
                if !plan::speakable(&t) {
                    return Err(AiError::Invalid("nothing to say".into()));
                }
                me.spoken(&t, &voice).await
            }));
        }
        let mut kept: Vec<Line> = vec![];
        let (mut durs, mut files) = (vec![], vec![]);
        let mut hard: Option<AiError> = None;
        for (k, t) in tasks.into_iter().enumerate() {
            match t.await.map_err(other)? {
                Ok((f, d)) => {
                    kept.push(lines[k].clone());
                    files.push(f);
                    durs.push(d);
                }
                // a line that could not be spoken is left in the original sound; a stop
                // (budget) or a provider that is down fails the chunk
                Err(e) if e.is_stop() || e.is_transient() => hard = hard.or(Some(e)),
                Err(e) => tracing::debug!(chunk = c, "line left out: {e}"),
            }
        }
        if let Some(e) = hard {
            return Err(e);
        }
        Ok(Some(plan::place(&kept, &durs, &files, None)))
    }

    // ---- pre-dubbing ------------------------------------------------------------------------

    /// Make the whole film's dub ahead of time: every chunk's transcript, translation and
    /// speech go into the cache (audio segments are mixed when someone plays, which is cheap).
    /// What is cached is skipped, so a run that was cut off resumes where it stopped.
    /// `busy` says someone is watching: the work gives way within a couple of seconds and
    /// `Interrupted` is returned. A budget stop or a provider that is down is an error.
    /// `progress(done, total)` is called after each chunk.
    pub async fn pre_dub(
        self: &Arc<Self>,
        busy: &(dyn Fn() -> bool + Send + Sync),
        progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> Result<PreDubOutcome> {
        self.forced.store(true, Ordering::SeqCst);
        let total = plan::chunk_count(self.input.total_secs);
        let mut failed = 0;
        for c in 0..total {
            if busy() {
                return Ok(PreDubOutcome::Interrupted { done: c, total });
            }
            let work = self.process_chunk(c);
            tokio::pin!(work);
            let r = loop {
                tokio::select! {
                    r = &mut work => break Some(r),
                    _ = tokio::time::sleep(Duration::from_secs(2)) => {
                        if busy() {
                            break None;
                        }
                    }
                }
            };
            match r {
                None => return Ok(PreDubOutcome::Interrupted { done: c, total }),
                Some(Ok(_)) => {}
                Some(Err(e)) if e.is_stop() || e.is_transient() => return Err(e),
                Some(Err(e)) => {
                    tracing::warn!(chunk = c, "pre-dubbing a chunk failed: {e}");
                    failed += 1;
                }
            }
            progress(c + 1, total);
        }
        Ok(PreDubOutcome::Done { total, failed })
    }

    // ---- audio segments -------------------------------------------------------------------

    fn seg_rel(&self, n: usize, mix: Mix) -> String {
        format!("{}/seg/{n}-{}.m4s", self.key, mix.as_str())
    }

    async fn read_seg(&self, n: usize, mix: Mix) -> Option<Bytes> {
        let b = tokio::fs::read(self.dir.join(self.seg_rel(n, mix)))
            .await
            .ok()?;
        self.io
            .index_touch(&self.key, "seg", n as i32 * 3 + mix.bit())
            .await;
        Some(Bytes::from(b))
    }

    fn chunk_state(&self, c: usize) -> Option<ChunkState> {
        self.inner.lock().unwrap().chunks.get(&c).cloned()
    }

    /// The speech lines sounding in segments `first..first + count`.
    fn mix_lines(&self, first: usize, count: usize) -> Vec<MixLine> {
        let i = self.inner.lock().unwrap();
        let lo = plan::chunk_of_seg(first).saturating_sub(1);
        let hi = plan::chunk_of_seg(first + count - 1);
        let mut out = vec![];
        for c in lo..=hi {
            if let Some(ChunkState::Ready(p)) = i.chunks.get(&c) {
                out.extend(p.iter().map(|p| MixLine::of(p, &self.dir)));
            }
        }
        out
    }

    /// Mix and encode `count` segments from `first`. Returns the media segments.
    async fn render(&self, first: usize, count: usize, mix: Mix) -> Result<Vec<Bytes>> {
        let lines = if mix == Mix::Original {
            vec![]
        } else {
            self.mix_lines(first, count)
        };
        let out = self
            .work_dir()
            .await?
            .join(format!("r{:08x}", rand::random::<u32>()));
        tokio::fs::create_dir_all(&out).await.map_err(other)?;
        let run = Run {
            ffmpeg: &self.input.ffmpeg,
            url: &self.input.url,
            audio_stream: self.input.audio_stream,
            mix,
            first_seg: first,
            count,
            lines: &lines,
            out_dir: &out,
        };
        let args = mixer::run_args(&run);
        let r = mixer::run(&self.input.ffmpeg, &args, None, "mix the dub").await;
        let mut raws = vec![];
        if r.is_ok() {
            for k in 0..count {
                match tokio::fs::read(out.join(format!("s_{k}.mp4"))).await {
                    Ok(b) => raws.push(b),
                    Err(_) => break,
                }
            }
        }
        let _ = tokio::fs::remove_dir_all(&out).await;
        r?;
        if raws.len() < count {
            return Err(AiError::Other("ffmpeg made too few audio segments".into()));
        }
        let (init, media) = mixer::finish_run(&raws, first)?;
        let _ = self.init.set(init);
        Ok(media)
    }

    /// Make the segments of the chunk `first` is in, from `first` on, for `mix`, unless they are
    /// already made. Returns the segment `first`.
    async fn ensure_segments(&self, first: usize, mix: Mix) -> Result<Bytes> {
        let _g = self.render_lock.lock().await;
        if let Some(b) = self.read_seg(first, mix).await {
            return Ok(b);
        }
        let n = plan::seg_count(self.input.total_secs);
        let end = ((plan::chunk_of_seg(first) + 1) * plan::CHUNK_SEGS).min(n);
        let count = (end - first).max(1);
        let media = self.render(first, count, mix).await?;
        for (k, m) in media.iter().enumerate() {
            let rel = self.seg_rel(first + k, mix);
            write_atomic(&self.dir.join(&rel), m).await.map_err(other)?;
            self.io
                .index_put(
                    &self.key,
                    "seg",
                    (first + k) as i32 * 3 + mix.bit(),
                    &rel,
                    m.len() as i64,
                )
                .await;
        }
        Ok(media[0].clone())
    }

    /// The init segment shared by every rendition.
    pub async fn init_segment(&self) -> Result<Bytes> {
        if let Some(i) = self.init.get() {
            return Ok(i.clone());
        }
        let file = self.dir.join("init.mp4");
        if let Ok(b) = tokio::fs::read(&file).await {
            let b = Bytes::from(b);
            let _ = self.init.set(b.clone());
            return Ok(b);
        }
        // the header is the same for every segment: make one of silence
        let _g = self.render_lock.lock().await;
        if self.init.get().is_none() {
            self.render(0, 1, Mix::Voice).await?;
        }
        let b = self
            .init
            .get()
            .cloned()
            .ok_or_else(|| other("no init segment"))?;
        let _ = write_atomic(&file, &b).await;
        Ok(b)
    }

    async fn original_segment(&self, n: usize) -> Result<Bytes> {
        let _g = self.render_lock.lock().await;
        Ok(self.render(n, 1, Mix::Original).await?.remove(0))
    }

    /// Segment `n` of the rendition `mix`. A segment that is not ready within [`LATE_SECS`], or
    /// that there is nothing to dub in, is the original sound instead.
    pub async fn segment(self: &Arc<Self>, session: &str, mix: Mix, n: usize) -> Result<Bytes> {
        if n >= plan::seg_count(self.input.total_secs) {
            return Err(AiError::Other("no such segment".into()));
        }
        self.touch(session, mix);
        self.position(session, plan::seg_start(n), true);
        if mix == Mix::Original {
            return self.original_segment(n).await;
        }
        if let Some(b) = self.read_seg(n, mix).await {
            return Ok(b);
        }
        let deadline = Instant::now() + Duration::from_secs(LATE_SECS);
        loop {
            match self.chunk_state(plan::chunk_of_seg(n)) {
                Some(ChunkState::Ready(_)) => {
                    if let Ok(b) = self.ensure_segments(n, mix).await {
                        return Ok(b);
                    }
                    break;
                }
                Some(ChunkState::Skipped) => break,
                None => {}
            }
            if Instant::now() >= deadline || !self.running.load(Ordering::SeqCst) {
                break;
            }
            tokio::select! {
                _ = self.wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(150)) => {}
            }
        }
        self.original_segment(n).await
    }

    /// Stop working (the pipeline's worker ends when no viewer is left).
    pub fn cancel(&self) {
        self.inner.lock().unwrap().viewers.clear();
        self.wake.notify_waiters();
    }
}
