//! Playback from a friend's server through Tachyon: HLS from the friend's universal transcoder,
//! proxied so the address and token stay on this server, and the file a channel's playout reads.

use std::time::{Duration, Instant};

use crate::client::{part_of, TranscodeParams};
use crate::hls;
use crate::manager::{FriendError, PlexFriends};

/// Where Tachyon serves the proxy (nested under the API root by the router).
pub const HLS_PREFIX: &str = "/api/v1/plex-remote/hls";

/// Only the transcoder's own paths are ever fetched through the proxy.
const ALLOWED: &str = "/video/:/transcode/";

#[derive(Debug, Clone)]
pub struct HlsSession {
    pub machine_id: String,
    /// The `session` parameter the friend's transcoder knows this stream by.
    pub plex_session: String,
    pub base: String,
    pub master: String,
    pub started: Instant,
}

pub enum HlsReply {
    /// A playlist, already rewritten.
    Playlist(String),
    /// Segment or init bytes straight from the friend's answer.
    Passthrough(reqwest::Response),
}

/// A file on a friend's server that ffmpeg can read through Tachyon's own `/stream`.
#[derive(Debug, Clone)]
pub struct RemoteMedia {
    pub source: String,
    pub path: String,
    pub size: i64,
    pub duration_ms: Option<i64>,
    pub server_name: String,
}

impl PlexFriends {
    /// Starts a transcode on the friend's server for the play session `session`, and returns the
    /// proxied master playlist URL. The stream slot must already be reserved.
    pub async fn start_hls(
        &self,
        machine_id: &str,
        rating_key: &str,
        session: &str,
        params: &TranscodeParams,
    ) -> Result<String, FriendError> {
        let client = self.playable_client(machine_id).await?;
        let plex_session = hex::encode(rand::random::<[u8; 8]>());
        let path = client.transcode_start(rating_key, &plex_session, params);
        let res = client
            .request(reqwest::Method::GET, &path)
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| {
                FriendError::Offline(
                    client.server_name.clone(),
                    if e.is_timeout() {
                        "it took too long to start the stream".into()
                    } else {
                        e.without_url().to_string()
                    },
                )
            })?;
        let status = res.status();
        if !status.is_success() {
            let why = match status.as_u16() {
                401 | 403 => "it does not allow you to transcode".to_owned(),
                404 => "it no longer has this item".to_owned(),
                n => format!("it answered {n}"),
            };
            return Err(FriendError::Plex(format!(
                "{} could not start the stream: {why}",
                client.server_name
            )));
        }
        let text = res
            .text()
            .await
            .map_err(|e| FriendError::Plex(e.without_url().to_string()))?;
        if !text.trim_start().starts_with("#EXTM3U") {
            return Err(FriendError::Plex(format!(
                "{} did not answer with a playlist",
                client.server_name
            )));
        }
        let master = hls::rewrite_playlist(&text, &client.base, &path, HLS_PREFIX, session)
            .map_err(|e| FriendError::Plex(e.to_string()))?;
        self.hls.lock().unwrap().insert(
            session.to_owned(),
            HlsSession {
                machine_id: machine_id.to_owned(),
                plex_session,
                base: client.base.clone(),
                master,
                started: Instant::now(),
            },
        );
        Ok(format!("{HLS_PREFIX}/{session}/master.m3u8"))
    }

    /// One file of a proxied stream: `master.m3u8` or any encoded target the playlists pointed at.
    pub async fn hls_file(
        &self,
        session: &str,
        name: &str,
        range: Option<&str>,
    ) -> Result<HlsReply, FriendError> {
        let (machine_id, master) = {
            let h = self.hls.lock().unwrap();
            let s = h.get(session).ok_or(FriendError::UnknownServer)?;
            (s.machine_id.clone(), s.master.clone())
        };
        self.touch(session);
        if name == "master.m3u8" {
            return Ok(HlsReply::Playlist(master));
        }
        let target = hls::decode_target(name)
            .filter(|t| t.starts_with(ALLOWED))
            .ok_or_else(|| FriendError::Other("not a stream file".into()))?;
        let client = self.playable_client(&machine_id).await?;
        let res = client
            .get_raw(&target, range)
            .await
            .map_err(|e| FriendError::Offline(client.server_name.clone(), e.to_string()))?;
        if !res.status().is_success() {
            return Err(FriendError::Plex(format!(
                "{} answered {}",
                client.server_name,
                res.status().as_u16()
            )));
        }
        let ct = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        if hls::is_playlist(&target, ct.as_deref()) {
            let text = res
                .text()
                .await
                .map_err(|e| FriendError::Plex(e.without_url().to_string()))?;
            let body = hls::rewrite_playlist(&text, &client.base, &target, HLS_PREFIX, session)
                .map_err(|e| FriendError::Plex(e.to_string()))?;
            return Ok(HlsReply::Playlist(body));
        }
        Ok(HlsReply::Passthrough(res))
    }

    /// The file behind a friend's item, readable through Tachyon's stream layer (a channel's
    /// airing of `Airing.remote`). The server must be enabled; nothing is imported.
    pub async fn remote_media(
        &self,
        machine_id: &str,
        rating_key: &str,
    ) -> Result<RemoteMedia, FriendError> {
        let client = self.playable_client(machine_id).await?;
        let s = self.server(machine_id).await?;
        if self
            .source(&crate::manager::source_name(machine_id))
            .is_none()
        {
            self.rebuild_source(&s).await;
        }
        let item = client.item(rating_key).await?;
        let (path, media, part) = part_of(&item).ok_or_else(|| {
            FriendError::Plex(format!("{} has no playable file for this item", s.name))
        })?;
        Ok(RemoteMedia {
            source: crate::manager::source_name(machine_id),
            path,
            size: part.size.unwrap_or(0),
            duration_ms: part.duration.or(media.duration).or(item.duration),
            server_name: s.name,
        })
    }
}
