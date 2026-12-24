//! Live TV and DVR wiring: builds the [`LiveTv`] from the config, makes sure the recordings
//! folder is a source and a library, and ingests finished recordings into the catalog.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use tachyon_catalog::{Catalog, LibraryKind};
use tachyon_ingest::{FileEvent, Ingester};
use tachyon_livetv::playout::{
    ChannelFormat, PickHint, PlayoutBackend, PlayoutConfig, PlayoutManager, SourceMedia,
    SystemClock,
};
use tachyon_livetv::virt::PgSchedule;
use tachyon_livetv::{Container, LiveConfig, LiveTv, RecordingSink, Settings, TunerConfig};
use tachyon_playback::PlaybackService;
use tachyon_source::{SourceConfig, SourceKind};

/// The catalog source (and the library rule) that points at `recordings_dir`.
pub const RECORDINGS_SOURCE: &str = "recordings";

/// The live TV part of the config file: `[[tuners]]`, `recordings_dir`, and a few knobs.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct LiveTvSettings {
    /// `[[tuners]]`: `name`, `kind = "hdhomerun" | "m3u"`, `url`, optional `xmltv_url` and `tuner_count`.
    #[serde(default)]
    pub tuners: Vec<TunerConfig>,
    /// Where recordings are written. Without it live TV works but recording does not. It is
    /// added as a local source named `recordings` and a "Recordings" TV library when missing.
    #[serde(default)]
    pub recordings_dir: Option<PathBuf>,
    /// `mkv` (default) or `ts`.
    #[serde(default)]
    pub recording_container: Container,
    /// Hours between lineup and guide refreshes (0 = on demand only).
    #[serde(default = "default_refresh_hours")]
    pub guide_refresh_hours: f64,
    /// Seconds recorded before a programme starts, unless the request says otherwise.
    #[serde(default = "default_pad_before")]
    pub dvr_pad_before_secs: i32,
    /// Seconds recorded after a programme ends.
    #[serde(default = "default_pad_after")]
    pub dvr_pad_after_secs: i32,
    /// Where live HLS segments are written; default `<cache_dir>/live`.
    #[serde(default)]
    pub live_dir: Option<PathBuf>,
    /// Built-in channels: serve them to HDHomeRun clients (Plex DVR, ...) under
    /// `/hdhr/<channels_hdhr_key>/`. Off by default.
    #[serde(default)]
    pub channels_hdhr_enabled: bool,
    /// The device key in the HDHomeRun URLs (Plex can't send headers, so the URL is the secret).
    /// Generated and saved when HDHomeRun output is on and none is set.
    #[serde(default)]
    pub channels_hdhr_key: Option<String>,
    /// Picture every built-in channel is normalised to (default 1280x720 at 25 fps).
    #[serde(default = "default_channels_width")]
    pub channels_width: u32,
    #[serde(default = "default_channels_height")]
    pub channels_height: u32,
    #[serde(default = "default_channels_fps")]
    pub channels_fps: u32,
    /// Copy a programme whose video already matches the channel's picture (else re-encode).
    #[serde(default = "default_true")]
    pub channels_copy: bool,
}

fn default_channels_width() -> u32 {
    1280
}
fn default_channels_height() -> u32 {
    720
}
fn default_channels_fps() -> u32 {
    25
}
fn default_true() -> bool {
    true
}

fn default_refresh_hours() -> f64 {
    6.0
}
fn default_pad_before() -> i32 {
    60
}
fn default_pad_after() -> i32 {
    180
}

impl Default for LiveTvSettings {
    fn default() -> Self {
        Self {
            tuners: vec![],
            recordings_dir: None,
            recording_container: Container::Mkv,
            guide_refresh_hours: default_refresh_hours(),
            dvr_pad_before_secs: default_pad_before(),
            dvr_pad_after_secs: default_pad_after(),
            live_dir: None,
            channels_hdhr_enabled: false,
            channels_hdhr_key: None,
            channels_width: default_channels_width(),
            channels_height: default_channels_height(),
            channels_fps: default_channels_fps(),
            channels_copy: true,
        }
    }
}

/// The recordings folder as a local source, unless the config already has a source by that name.
pub fn recordings_source(dir: &std::path::Path) -> SourceConfig {
    SourceConfig {
        name: RECORDINGS_SOURCE.into(),
        kind: SourceKind::Local,
        base_url: String::new(),
        root: Some(dir.to_path_buf()),
        user: None,
        password: None,
        max_connections: 4,
        start_chunk_seconds: None,
        slow_ms: None,
        link_cache_secs: None,
        requests_per_minute: None,
    }
}

/// Adds finished recordings to the catalog (and removes deleted ones).
pub struct IngestSink {
    pub ingester: Arc<Ingester>,
}

#[async_trait]
impl RecordingSink for IngestSink {
    async fn recorded(&self, rel_path: &str, size: u64) {
        let ev = FileEvent::added(RECORDINGS_SOURCE, rel_path, Some(size));
        match self.ingester.ingest_events(vec![ev]).await {
            Ok(s) => tracing::info!(path = rel_path, "recording ingested: {s:?}"),
            Err(e) => tracing::warn!(path = rel_path, "ingesting the recording failed: {e}"),
        }
    }

    async fn removed(&self, rel_path: &str) {
        if let Err(e) = self
            .ingester
            .ingest_events(vec![FileEvent::removed(RECORDINGS_SOURCE, rel_path)])
            .await
        {
            tracing::warn!(
                path = rel_path,
                "removing the recording from the catalog failed: {e}"
            );
        }
    }
}

/// Creates the "Recordings" TV library when no library takes files of the recordings source yet.
pub async fn ensure_library(catalog: &Catalog) -> anyhow::Result<()> {
    let taken: i64 = sqlx::query_scalar("SELECT count(*) FROM libraries WHERE rules::text LIKE $1")
        .bind(format!("%\"{RECORDINGS_SOURCE}\"%"))
        .fetch_one(catalog.pool())
        .await?;
    if taken == 0 {
        catalog
            .upsert_library(
                "Recordings",
                LibraryKind::Shows,
                &serde_json::json!({ "rules": [{ "sources": [RECORDINGS_SOURCE] }] }),
            )
            .await?;
        tracing::info!("created the Recordings library");
    }
    Ok(())
}

/// What the built-in channels' playout needs from the media server: the best file of a title
/// (healthy source, a version that can be copied when there is one) and reads through this
/// server's own `/stream` (read-ahead, index cache) rather than any other server.
pub struct ChannelsBackend {
    pub app: Arc<crate::App>,
    pub playback: Arc<PlaybackService>,
    pub catalog: Catalog,
}

#[async_trait]
impl PlayoutBackend for ChannelsBackend {
    async fn resolve(
        &self,
        title_id: i64,
        file_id: Option<i64>,
        hint: PickHint,
    ) -> anyhow::Result<SourceMedia> {
        let mut versions = tachyon_catalog::versions(self.catalog.pool(), &[title_id])
            .await?
            .remove(&title_id)
            .unwrap_or_default();
        anyhow::ensure!(
            !versions.is_empty(),
            "title {title_id} has no available file"
        );
        // live source health rather than the value stored every minute
        for v in versions.iter_mut() {
            v.source_down = self.app.source_down(&v.source);
        }
        let pinned =
            file_id.and_then(|f| versions.iter().find(|v| v.file_id == f && !v.source_down));
        let v = match pinned {
            Some(v) => v,
            // among healthy sources a version the channel can copy (H.264 at or below its height) comes first
            None => tachyon_catalog::pick(&versions, |v| {
                v.vcodec.as_deref() == Some("h264")
                    && v.tier.is_some_and(|t| t as u32 <= hint.height)
            })
            .expect("not empty"),
        };
        anyhow::ensure!(
            !v.source_down,
            "every copy of title {title_id} is on a source that is down"
        );
        let path = v.path.trim_start_matches('/').to_string();
        // build the open index first so ffprobe and ffmpeg read from the cache
        if !self.app.has_index(&v.source, &path).await {
            if let Err(e) = self.app.build_index(&v.source, &path, None).await {
                tracing::debug!(source = %v.source, path, "index before playout failed: {e}");
            }
        }
        Ok(SourceMedia {
            lease: None,
            file_id: v.file_id,
            input: self.playback.loopback_url(&v.source, &path),
            source: v.source.clone(),
            path,
        })
    }

    async fn resolve_remote(
        &self,
        r: &tachyon_channels::model::RemoteRef,
        vchannel: i64,
    ) -> anyhow::Result<SourceMedia> {
        let friends =
            self.app.friends.get().ok_or_else(|| {
                anyhow::anyhow!("streaming from friends' Plex servers is not set up")
            })?;
        let allowed: Option<bool> =
            sqlx::query_scalar("SELECT allow_friend_servers FROM vchannels WHERE id = $1")
                .bind(vchannel)
                .fetch_optional(self.catalog.pool())
                .await?;
        anyhow::ensure!(
            allowed == Some(true),
            "this channel does not use friends' servers"
        );
        let m = friends
            .remote_media(&r.machine_identifier, &r.rating_key)
            .await?;
        // a slot on the friend's server for as long as this airing plays
        let lease = friends
            .lease(&r.machine_identifier, &format!("channel:{vchannel}"))
            .await?;
        let path = m.path.clone();
        if !self.app.has_index(&m.source, &path).await {
            if let Err(e) = self.app.build_index(&m.source, &path, None).await {
                tracing::debug!(source = %m.source, path, "index before playout failed: {e}");
            }
        }
        // a stable id for the probe cache (the file is not in the catalog)
        let file_id = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (&r.machine_identifier, &r.rating_key).hash(&mut h);
            -((h.finish() & 0x3fff_ffff_ffff_ffff) as i64) - 1
        };
        tracing::info!(channel = vchannel, server = %m.server_name, "playing from a friend's server");
        Ok(SourceMedia {
            lease: Some(tachyon_livetv::playout::MediaLease(Arc::new(lease))),
            file_id,
            input: self.playback.loopback_url(&m.source, &path),
            source: m.source,
            path,
        })
    }

    /// The catalog's streams table instead of an ffprobe over a slow remote. It has no frame rate
    /// or field order, so the rate is left unknown (0): the file is re-encoded, never copied.
    async fn stream_info(
        &self,
        media: &SourceMedia,
    ) -> Option<tachyon_livetv::playout::SourceProbe> {
        if media.file_id <= 0 {
            return None;
        }
        type Row = (
            String,
            Option<String>,
            Option<i32>,
            Option<i32>,
            Option<String>,
            bool,
        );
        let rows: Vec<Row> =
            sqlx::query_as("SELECT kind, codec, width, height, language, is_default FROM streams WHERE file_id = $1 ORDER BY is_default DESC, idx").bind(media.file_id).fetch_all(self.catalog.pool()).await.ok()?;
        // audio in file order, as ffmpeg numbers it (`0:a:N`)
        let audio_tracks: Vec<tachyon_livetv::playout::AudioTrack> = sqlx::query_as::<_, (Option<String>, bool)>(
            "SELECT language, is_default FROM streams WHERE file_id = $1 AND kind = 'audio' ORDER BY idx",
        )
        .bind(media.file_id)
        .fetch_all(self.catalog.pool())
        .await
        .ok()?
        .into_iter()
        .map(|(language, default)| tachyon_livetv::playout::AudioTrack { language, default })
        .collect();
        let video = rows.iter().find(|r| {
            r.0 == "video" && r.1.is_some() && r.2.unwrap_or(0) > 0 && r.3.unwrap_or(0) > 0
        })?;
        let duration_ms: Option<i64> =
            sqlx::query_scalar("SELECT duration_ms FROM files WHERE id = $1")
                .bind(media.file_id)
                .fetch_optional(self.catalog.pool())
                .await
                .ok()?
                .flatten();
        Some(tachyon_livetv::playout::SourceProbe {
            vcodec: tachyon_playback::profile::norm_codec(video.1.as_deref().unwrap_or_default()),
            width: video.2.unwrap_or(0),
            height: video.3.unwrap_or(0),
            fps: 0.0,
            pix_fmt: None,
            interlaced: false,
            has_audio: rows.iter().any(|r| r.0 == "audio"),
            duration_ms: duration_ms.filter(|d| *d > 0),
            audio_tracks,
            audio: 0,
        })
    }

    async fn audio_languages(&self) -> Vec<String> {
        tachyon_api::languages::audio_language_names(self.catalog.pool())
            .await
            .unwrap_or_else(|_| vec!["en".into(), "eng".into(), "english".into()])
    }

    async fn warm(&self, media: &SourceMedia, offset_ms: i64) {
        let Ok(file) = self.app.open(&media.source, &media.path).await else {
            return;
        };
        let duration = self
            .app
            .cache
            .get(&media.source, &media.path)
            .await
            .ok()
            .flatten()
            .and_then(|e| e.meta.duration_ms)
            .filter(|d| *d > 0);
        let offset = match duration {
            Some(d) if offset_ms > 0 => {
                (file.size as f64 * (offset_ms as f64 / d as f64)).min(file.size as f64) as u64
            }
            _ => 0,
        };
        file.warm_from(offset.min(file.size.saturating_sub(1)));
    }
}

/// A device key for the HDHomeRun output: the configured one, else a new one saved in the settings.
pub async fn hdhr_key(s: &LiveTvSettings, catalog: &Catalog) -> Option<String> {
    if !s.channels_hdhr_enabled {
        return None;
    }
    if let Some(k) = s
        .channels_hdhr_key
        .as_deref()
        .map(str::trim)
        .filter(|k| k.len() >= 16)
    {
        return Some(k.to_string());
    }
    let key = tachyon_livetv::hdhr_out::generate_key();
    let saved = sqlx::query("INSERT INTO settings (key, value) VALUES ('channels_hdhr_key', $1) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()")
        .bind(serde_json::json!(key))
        .execute(catalog.pool())
        .await;
    if let Err(e) = saved {
        tracing::warn!("saving the HDHomeRun device key: {e}");
    }
    tracing::info!("HDHomeRun output for the built-in channels is on: the device key was generated and saved as channels_hdhr_key");
    Some(key)
}

/// Builds Live TV, syncs the configured tuners and starts its background tasks.
pub async fn start(
    s: &LiveTvSettings,
    catalog: &Catalog,
    ingester: Arc<Ingester>,
    playback: Option<Arc<PlaybackService>>,
    ffmpeg_path: &str,
    cache_dir: &std::path::Path,
    app: Arc<crate::App>,
) -> anyhow::Result<Arc<LiveTv>> {
    if s.recordings_dir.is_some() {
        ensure_library(catalog).await?;
        ingester.refresh_libraries().await?;
    }
    let live = playback.clone().map(|pb| {
        let c = pb.config();
        let dir = s.live_dir.clone().unwrap_or_else(|| cache_dir.join("live"));
        // leftovers of a crashed run
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        LiveConfig::new(c.ffmpeg.clone(), c.ffprobe_path.clone(), dir)
    });
    if live.is_none() {
        tracing::warn!(
            "ffmpeg is not available: live TV playback is disabled (recording needs ffmpeg too)"
        );
    }
    let settings = Settings {
        tuners: s.tuners.clone(),
        recordings_dir: s.recordings_dir.clone(),
        recordings_source: RECORDINGS_SOURCE.into(),
        container: s.recording_container,
        refresh_hours: s.guide_refresh_hours,
        keep_guide_hours: 24,
        pad_before_secs: s.dvr_pad_before_secs,
        pad_after_secs: s.dvr_pad_after_secs,
        ffmpeg_path: ffmpeg_path.to_string(),
    };
    let sink: Option<Arc<dyn RecordingSink>> = s
        .recordings_dir
        .is_some()
        .then(|| Arc::new(IngestSink { ingester }) as Arc<dyn RecordingSink>);
    let tv = LiveTv::new(catalog.pool().clone(), settings, live, sink);
    // The built-in channels: the "Tachyon channels" tuner, played from the schedule.
    let playout = playback.map(|pb| {
        let c = pb.config();
        let dir = s
            .live_dir
            .clone()
            .unwrap_or_else(|| cache_dir.join("live"))
            .join("playout");
        let _ = std::fs::create_dir_all(&dir);
        let mut cfg = PlayoutConfig::new(c.ffmpeg.clone(), c.ffprobe_path.clone(), dir);
        cfg.format = ChannelFormat {
            width: s.channels_width.max(160) & !1,
            height: s.channels_height.max(90) & !1,
            fps: s.channels_fps.clamp(10, 60),
        };
        cfg.allow_copy = s.channels_copy;
        let backend = Arc::new(ChannelsBackend {
            app,
            playback: pb,
            catalog: catalog.clone(),
        });
        PlayoutManager::new(
            cfg,
            Arc::new(PgSchedule::new(catalog.pool().clone())),
            backend,
            Arc::new(SystemClock),
        )
    });
    tv.enable_virtual(Arc::new(PgSchedule::new(catalog.pool().clone())), playout);
    tv.start()
        .await
        .map_err(|e| anyhow::anyhow!("starting live TV: {e}"))?;
    tracing::info!(
        tuners = s.tuners.len(),
        recordings = s.recordings_dir.is_some(),
        "live TV enabled"
    );
    Ok(Arc::new(tv))
}

/// Keeps the built-in channels' schedules ahead: planned at the time set for it, checked through
/// the day, and shown in the guide straight away.
pub fn spawn_channel_plans(
    pool: sqlx::PgPool,
    tv: Arc<LiveTv>,
    tasks: Arc<crate::admin_hooks::Tasks>,
) {
    tasks.register(
        "channel-plans",
        "Channel schedules",
        "Plans what your own TV channels play over the next days and puts it in the guide.",
        "continuous",
        None,
        false,
    );
    let (tx, mut planned) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(tachyon_channels::run_daily(pool, move |r| {
        let _ = tx.send(r);
    }));
    tokio::spawn(async move {
        while let Some(r) = planned.recv().await {
            tasks.start("channel-plans");
            let said = match r {
                Ok(r) => {
                    if r.days_planned > 0 {
                        tv.refresh_virtual().await;
                    }
                    let mut said = format!(
                        "{} channels, {} days planned",
                        r.channels_planned, r.days_planned
                    );
                    if !r.channels_skipped.is_empty() {
                        said += &format!("; nothing to play for {}", r.channels_skipped.join(", "));
                    }
                    said
                }
                Err(e) => format!("failed: {e}"),
            };
            tasks.finish("channel-plans", said);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tuners_parse_from_toml() {
        let s: LiveTvSettings = toml::from_str(
            r#"
            recordings_dir = "/mnt/recordings"
            recording_container = "ts"
            guide_refresh_hours = 3
            [[tuners]]
            name = "10 Play"
            kind = "hdhomerun"
            url = "http://192.168.1.124:5005"
            [[tuners]]
            name = "Tunarr"
            kind = "m3u"
            url = "http://192.168.1.124:8010/api/channels.m3u"
            xmltv_url = "http://192.168.1.124:8010/api/xmltv.xml"
            tuner_count = 6
            "#,
        )
        .unwrap();
        assert_eq!(s.tuners.len(), 2);
        assert_eq!(s.tuners[1].tuner_count, Some(6));
        assert_eq!(s.tuners[0].xmltv_url, None);
        assert_eq!(s.recording_container, Container::Ts);
        assert_eq!(s.dvr_pad_after_secs, 180);
        assert_eq!(
            recordings_source(std::path::Path::new("/r")).name,
            "recordings"
        );
    }
}
