//! The hook AI dubbing plugs into HLS with. The playback crate knows nothing about dubbing: it
//! asks this hook whether a session has dubbed audio to offer (the master playlist then lists it
//! as alternative audio renditions) and hands the `dub/...` files of a session to it.

use bytes::Bytes;

use crate::manager::FetchError;

/// One audio rendition of a dub in the master playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct DubRendition {
    /// `duck` (original quietly under the voices), `voice` (voices only) or `original`.
    pub mix: String,
    /// The name a player shows: "English (dub, voice only)".
    pub name: String,
}

/// What a session offers besides its own audio.
#[derive(Debug, Clone, PartialEq)]
pub struct DubOffer {
    /// BCP 47 tag of the dub (`en`, `ar-EG`).
    pub language: String,
    pub renditions: Vec<DubRendition>,
    /// The fallback for a player that mishandles a "default" audio entry without a URI: the
    /// original sound is listed as a rendition of its own, `dub/original/index.m3u8`.
    pub separate_original: bool,
}

#[async_trait::async_trait]
pub trait DubHook: Send + Sync {
    /// The dub a session offers, if any (decides what the master playlist lists).
    fn offer(&self, session: &str) -> Option<DubOffer>;
    /// `dub/<mix>/index.m3u8`
    async fn playlist(&self, session: &str, mix: &str) -> Result<String, FetchError>;
    /// `dub/<mix>/init.mp4`
    async fn init(&self, session: &str, mix: &str) -> Result<Bytes, FetchError>;
    /// `dub/<mix>/<n>.m4s`
    async fn segment(&self, session: &str, mix: &str, n: usize) -> Result<Bytes, FetchError>;
    /// The player asked for the video segment starting `start_s` seconds in (its position).
    fn video_position(&self, _session: &str, _start_s: f64) {}
    /// The player said it paused or resumed.
    fn paused(&self, _session: &str, _paused: bool) {}
}
