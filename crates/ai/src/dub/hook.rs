//! Dubbing as the rest of the server sees it: sessions that offer a dub, the shared pipelines,
//! the HLS files (`dub/<mix>/index.m3u8`, `init.mp4`, `N.m4s`), and the connection to the
//! playback crate and to the models.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use bytes::Bytes;
use tachyon_playback::dub::{DubHook, DubOffer, DubRendition};
use tachyon_playback::manager::FetchError;
use tachyon_playback::PlaybackService;

use super::pipeline::Pipeline;
use super::plan;
use super::{DubInput, DubIo, DubParams, DubStatus, Mix};
use crate::config::{Feature, Settings};
use crate::error::{AiError, Result};
use crate::provider::LlmRequest;
use crate::service::AiService;
use crate::stt::{SttClient, Transcript};
use crate::tts::{Audio, CloneVoice, TtsClient};

/// A play session that offers a dub.
#[derive(Debug)]
pub struct DubSession {
    pub source: String,
    pub path: String,
    pub audio_stream: Option<i32>,
    pub total_secs: f64,
    /// The language spoken in the film, if known.
    pub source_lang: Option<String>,
    pub lang: String,
    pub voice: String,
    /// The mix the person prefers (`duck` or `voice`).
    pub mix: Mix,
    last_pos: Mutex<f64>,
}

impl DubSession {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: &str,
        path: &str,
        audio_stream: Option<i32>,
        total_secs: f64,
        source_lang: Option<String>,
        lang: &str,
        voice: &str,
        mix: Mix,
    ) -> Self {
        Self {
            source: source.into(),
            path: path.into(),
            audio_stream,
            total_secs,
            source_lang,
            lang: lang.into(),
            voice: voice.into(),
            mix,
            last_pos: Mutex::new(0.0),
        }
    }
    fn file_key(&self) -> String {
        format!("{}\0{}", self.source, self.path)
    }
}

pub struct DubManager {
    ai: Weak<AiService>,
    pb: Weak<PlaybackService>,
    sessions: Mutex<HashMap<String, Arc<DubSession>>>,
    pipelines: Mutex<HashMap<String, Arc<Pipeline>>>,
}

/// The name of a language as shown in the player: `Arabic (Egyptian)`.
pub fn language_name(tag: &str) -> String {
    crate::config::DUB_LANGUAGES
        .iter()
        .find(|(t, _)| t.eq_ignore_ascii_case(tag))
        .map(|(_, n)| (*n).to_owned())
        .unwrap_or_else(|| tag.to_owned())
}

impl DubManager {
    pub fn new(ai: &Arc<AiService>, pb: &Arc<PlaybackService>) -> Arc<Self> {
        Arc::new(Self {
            ai: Arc::downgrade(ai),
            pb: Arc::downgrade(pb),
            sessions: Default::default(),
            pipelines: Default::default(),
        })
    }

    /// Offer a dub in `session`. Replaces an earlier offer (another language or mix).
    pub fn register(&self, session: &str, ds: DubSession) {
        let pb = self.pb.upgrade();
        let mut s = self.sessions.lock().unwrap();
        // forget the sessions that have ended
        if let Some(pb) = pb {
            s.retain(|id, _| pb.has_session(id));
        }
        s.insert(session.to_owned(), Arc::new(ds));
    }

    pub fn session(&self, id: &str) -> Option<Arc<DubSession>> {
        self.sessions.lock().unwrap().get(id).cloned()
    }

    fn pipeline(self: &Arc<Self>, ds: &DubSession) -> Option<Arc<Pipeline>> {
        let ai = self.ai.upgrade()?;
        let pb = self.pb.upgrade()?;
        let s = ai.settings();
        let input = DubInput {
            ffmpeg: pb.config().ffmpeg.path.clone(),
            url: pb.loopback_url(&ds.source, &ds.path),
            audio_stream: ds.audio_stream,
            total_secs: ds.total_secs,
            source_lang: ds.source_lang.clone(),
            file_key: ds.file_key(),
        };
        let key = super::cache::dub_key(&input.file_key, input.audio_stream, &ds.lang, &ds.voice);
        let mut map = self.pipelines.lock().unwrap();
        if let Some(p) = map.get(&key) {
            return Some(p.clone());
        }
        let io: Arc<dyn DubIo> = ai.clone();
        let p = Pipeline::new(
            io,
            input,
            DubParams {
                lang: ds.lang.clone(),
                voice: ds.voice.clone(),
                lead_secs: s.dubbing.lead_secs,
                first_secs: s.dubbing.first_seconds_on_demand,
            },
            ai.dub_cache_dir(),
        );
        let (me, k) = (Arc::downgrade(self), key.clone());
        let weak_p = Arc::downgrade(&p);
        p.set_on_exit(move || {
            if let Some(m) = me.upgrade() {
                let mut map = m.pipelines.lock().unwrap();
                if map
                    .get(&k)
                    .is_some_and(|c| weak_p.upgrade().is_some_and(|p| Arc::ptr_eq(c, &p)))
                {
                    map.remove(&k);
                }
            }
        });
        map.insert(key, p.clone());
        Some(p)
    }

    /// Start (or join) the dub of `session` and say where the viewer is.
    pub fn start(self: &Arc<Self>, session: &str, pos: f64) -> Option<Arc<Pipeline>> {
        let ds = self.session(session)?;
        let p = self.pipeline(&ds)?;
        let pos = if pos > 0.0 {
            pos
        } else {
            *ds.last_pos.lock().unwrap()
        };
        p.attach(session, pos, ds.mix);
        Some(p)
    }

    /// A play that offers a dub: make the first seconds now, before the viewer picks the track,
    /// so that picking it starts at once. `pos` is where the player starts.
    pub fn warm(self: &Arc<Self>, session: &str, pos: f64) {
        let Some(ds) = self.session(session) else {
            return;
        };
        if let Some(p) = self.pipeline(&ds) {
            p.warm(session, pos.max(0.0));
        }
    }

    pub fn status(self: &Arc<Self>, session: &str) -> Option<DubStatus> {
        let ds = self.session(session)?;
        let key = super::cache::dub_key(&ds.file_key(), ds.audio_stream, &ds.lang, &ds.voice);
        let p = self.pipelines.lock().unwrap().get(&key).cloned();
        Some(match p {
            Some(p) => p.status(session),
            None => DubStatus {
                state: "idle",
                lead_secs: 0.0,
                eta_secs: None,
                error: None,
            },
        })
    }

    pub fn end(&self, session: &str) {
        self.sessions.lock().unwrap().remove(session);
    }

    fn mix_of(mix: &str) -> std::result::Result<Mix, FetchError> {
        Mix::parse(mix).ok_or(FetchError::NotFound)
    }
}

fn fetch_err(e: AiError) -> FetchError {
    match e {
        AiError::Timeout => FetchError::Timeout,
        e => FetchError::Failed(e.to_string()),
    }
}

/// The text of `dub/<mix>/index.m3u8`: every segment of the film, listed up front.
pub fn media_playlist(total_secs: f64) -> String {
    let n = plan::seg_count(total_secs);
    let mut s = String::from(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:5\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-MAP:URI=\"init.mp4\"\n",
    );
    for i in 0..n {
        s += &format!(
            "#EXTINF:{:.3},\n{i}.m4s\n",
            plan::seg_listed_secs(i, total_secs)
        );
    }
    s += "#EXT-X-ENDLIST\n";
    s
}

/// Pre-dubbing runs through the same pipeline a viewer's dub uses, without a viewer.
#[async_trait::async_trait]
impl super::predub::PreDubRunner for DubManager {
    async fn dub(
        &self,
        file: &super::predub::PopularFile,
        lang: &str,
        voice: &str,
        busy: &(dyn Fn() -> bool + Send + Sync),
        progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> Result<super::PreDubOutcome> {
        let (Some(ai), Some(pb)) = (self.ai.upgrade(), self.pb.upgrade()) else {
            return Err(AiError::Other("the server is shutting down".into()));
        };
        let s = ai.settings();
        let input = DubInput {
            ffmpeg: pb.config().ffmpeg.path.clone(),
            url: pb.loopback_url(&file.source, &file.path),
            audio_stream: None,
            total_secs: file.duration_ms as f64 / 1000.0,
            source_lang: file.audio_lang.clone(),
            file_key: file.file_key(),
        };
        let io: Arc<dyn DubIo> = ai.clone();
        // its own pipeline, not one a viewer can join: a viewer starting must not wait for it
        let p = Pipeline::new(
            io,
            input,
            DubParams {
                lang: lang.to_owned(),
                voice: voice.to_owned(),
                lead_secs: s.dubbing.lead_secs,
                first_secs: s.dubbing.first_seconds_on_demand,
            },
            ai.dub_cache_dir(),
        );
        // a live viewer of any dub also means "busy"
        let live = || !self.pipelines.lock().unwrap().is_empty();
        p.pre_dub(&|| busy() || live(), progress).await
    }
}

/// What the playback crate talks to.
pub struct Hook(pub Arc<DubManager>);

#[async_trait::async_trait]
impl DubHook for Hook {
    fn offer(&self, session: &str) -> Option<DubOffer> {
        let ds = self.0.session(session)?;
        let ai = self.0.ai.upgrade()?;
        if !ai.feature_on(Feature::Dubbing) {
            return None;
        }
        let name = language_name(&ds.lang);
        let mut r = vec![
            DubRendition {
                mix: "duck".into(),
                name: format!("{name} (dub)"),
            },
            DubRendition {
                mix: "voice".into(),
                name: format!("{name} (dub, voice only)"),
            },
        ];
        // the person's preferred mix first
        if ds.mix == Mix::Voice {
            r.reverse();
        }
        Some(DubOffer {
            language: ds.lang.clone(),
            renditions: r,
            separate_original: false,
        })
    }

    async fn playlist(&self, session: &str, mix: &str) -> std::result::Result<String, FetchError> {
        let m = DubManager::mix_of(mix)?;
        let ds = self.0.session(session).ok_or(FetchError::NotFound)?;
        if m == Mix::Original {
            self.0.pipeline(&ds);
        } else {
            // a player that follows the master playlist starts the dub itself
            self.0.start(session, 0.0);
        }
        Ok(media_playlist(ds.total_secs))
    }

    async fn init(&self, session: &str, mix: &str) -> std::result::Result<Bytes, FetchError> {
        DubManager::mix_of(mix)?;
        let ds = self.0.session(session).ok_or(FetchError::NotFound)?;
        let p = self.0.pipeline(&ds).ok_or(FetchError::NotFound)?;
        p.init_segment().await.map_err(fetch_err)
    }

    async fn segment(
        &self,
        session: &str,
        mix: &str,
        n: usize,
    ) -> std::result::Result<Bytes, FetchError> {
        let m = DubManager::mix_of(mix)?;
        let ds = self.0.session(session).ok_or(FetchError::NotFound)?;
        let p = if m == Mix::Original {
            self.0.pipeline(&ds)
        } else {
            // (re)joins the pipeline: it may have wound down while the player was paused
            self.0.start(session, plan::seg_start(n))
        }
        .ok_or(FetchError::NotFound)?;
        if n >= plan::seg_count(ds.total_secs) {
            return Err(FetchError::NotFound);
        }
        let b = tokio::time::timeout(Duration::from_secs(60), p.segment(session, m, n))
            .await
            .map_err(|_| FetchError::Timeout)?
            .map_err(fetch_err)?;
        Ok(b)
    }

    fn video_position(&self, session: &str, start_s: f64) {
        let Some(ds) = self.0.session(session) else {
            return;
        };
        *ds.last_pos.lock().unwrap() = start_s;
        let key = super::cache::dub_key(&ds.file_key(), ds.audio_stream, &ds.lang, &ds.voice);
        let p = self.0.pipelines.lock().unwrap().get(&key).cloned();
        if let Some(p) = p {
            p.position(session, start_s, false);
        }
    }

    fn paused(&self, session: &str, paused: bool) {
        let Some(ds) = self.0.session(session) else {
            return;
        };
        let key = super::cache::dub_key(&ds.file_key(), ds.audio_stream, &ds.lang, &ds.voice);
        let p = self.0.pipelines.lock().unwrap().get(&key).cloned();
        if let Some(p) = p {
            p.set_paused(session, paused);
        }
    }
}

// ---- the models and the index, as the pipeline sees them ----------------------------------

#[async_trait::async_trait]
impl DubIo for AiService {
    fn settings(&self) -> Arc<Settings> {
        AiService::settings(self)
    }

    async fn stt(&self, wav: &[u8], lang: Option<&str>, secs: f64) -> Result<Transcript> {
        let s = self.gate(Feature::Dubbing)?;
        self.check_budget(&s, Feature::Dubbing).await?;
        let c = SttClient::new(self.http.clone(), &s)?;
        let t = c
            .transcribe(wav, "chunk.wav", "audio/wav", lang, secs)
            .await?;
        self.record_dub_stt(secs).await;
        Ok(t)
    }

    async fn llm(&self, system: &str, user: &str, max_tokens: u32) -> Result<String> {
        Ok(self
            .complete(
                Feature::Dubbing,
                &LlmRequest {
                    system,
                    user,
                    max_tokens,
                    json: true,
                    images: &[],
                },
            )
            .await?
            .text)
    }

    async fn tts(&self, text: &str, voice: &str, lang: &str) -> Result<Audio> {
        self.synthesize(text, voice, lang, 1.0).await
    }

    fn can_clone(&self) -> bool {
        let s = self.settings();
        s.dubbing.voice_cloning
            && TtsClient::new(self.http.clone(), &s)
                .map(|c| c.can_clone())
                .unwrap_or(false)
    }

    async fn clone_voice(&self, name: &str, sample: Vec<u8>) -> Result<String> {
        let s = self.gate(Feature::Dubbing)?;
        let c = TtsClient::new(self.http.clone(), &s)?;
        c.clone_voice(name, &[sample]).await
    }

    async fn index_put(&self, key: &str, kind: &str, idx: i32, path: &str, bytes: i64) {
        self.dub_index_put(key, kind, idx, path, bytes).await;
    }

    async fn index_touch(&self, key: &str, kind: &str, idx: i32) {
        self.dub_index_touch(key, kind, idx).await;
    }

    async fn index_forget(&self, key: &str, kind: &str, idx: i32) {
        let _ = sqlx::query("DELETE FROM ai_dub_chunks WHERE key = $1 AND kind = $2 AND idx = $3")
            .bind(key)
            .bind(kind)
            .bind(idx)
            .execute(&self.pool)
            .await;
    }
}

impl AiService {
    /// Connect dubbing to playback: dubs of a session appear in its master playlist and the
    /// `dub/...` files are served. Also starts the job that keeps the cache within its size.
    pub fn enable_dubbing(self: &Arc<Self>, pb: &Arc<PlaybackService>) {
        let m = DubManager::new(self, pb);
        if self.dub.set(m.clone()).is_err() {
            return;
        }
        pb.set_dub_hook(Arc::new(Hook(m)));
        // leftovers of a run that was cut off
        let _ = std::fs::remove_dir_all(self.dub_cache_dir().join("work"));
        let me = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(600)).await;
                let Some(ai) = me.upgrade() else { break };
                if let Err(e) = ai.evict_dub_cache().await {
                    tracing::warn!("dub cache upkeep: {e}");
                }
            }
        });
    }

    /// The dubbing manager, once [`AiService::enable_dubbing`] has run.
    pub fn dubbing(&self) -> Option<&Arc<DubManager>> {
        self.dub.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_lists_the_whole_film_on_the_dub_grid() {
        let p = media_playlist(20.0);
        assert!(p.starts_with("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:5\n"));
        assert!(p.contains("#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4.096,\n0.m4s\n"));
        assert_eq!(p.matches("#EXTINF:4.096,").count(), 4);
        assert!(p.contains("#EXTINF:3.616,\n4.m4s\n#EXT-X-ENDLIST\n"), "{p}");
        // an exact multiple has no short last segment
        let p = media_playlist(8.192);
        assert_eq!(p.matches("#EXTINF:4.096,").count(), 2);
        assert!(!p.contains("2.m4s"));
    }

    #[test]
    fn mixes_parse_and_name_languages() {
        assert_eq!(Mix::parse("duck"), Some(Mix::Duck));
        assert_eq!(Mix::parse("voice"), Some(Mix::Voice));
        assert_eq!(Mix::parse("loud"), None);
        assert_eq!(language_name("ar-EG"), "Arabic (Egyptian)");
        assert_eq!(language_name("ar-eg"), "Arabic (Egyptian)");
        assert_eq!(language_name("xx-YY"), "xx-YY");
    }
}
