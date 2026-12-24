//! AI dubbing: a film's speech is heard (speech-to-text), translated into short speakable lines,
//! spoken (text-to-speech), fitted to the original timing, mixed with the original sound and
//! served as extra HLS audio renditions, a few seconds ahead of the person watching.
//!
//! - [`plan`]: chunks, segments, which line belongs where, how fast a line is played to fit.
//! - [`mixer`]: the ffmpeg commands (audio for speech-to-text, speech decoding, the mix).
//! - [`cache`]: what is kept on disk, the index, and eviction.
//! - [`pipeline`]: one shared pipeline per (file, audio track, language, voice).
//! - [`hook`]: sessions, the HLS side, and the connection to the playback crate.

pub mod cache;
pub mod hook;
pub mod mixer;
pub mod pipeline;
pub mod plan;
pub mod predub;
pub mod speakers;

use std::sync::Arc;

use serde::Serialize;

use crate::config::Settings;
use crate::error::Result;
use crate::stt::Transcript;
use crate::tts::Audio;

pub use pipeline::{Pipeline, PreDubOutcome};

/// How the dub is mixed with the original sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mix {
    /// The original quietly under the voices.
    Duck,
    /// Voices only.
    Voice,
    /// The original sound alone (the fallback for a segment that is late).
    Original,
}

impl Mix {
    pub fn as_str(self) -> &'static str {
        match self {
            Mix::Duck => "duck",
            Mix::Voice => "voice",
            Mix::Original => "original",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "duck" => Some(Mix::Duck),
            "voice" => Some(Mix::Voice),
            "original" => Some(Mix::Original),
            _ => None,
        }
    }
    /// A number for the cache index.
    pub(crate) fn bit(self) -> i32 {
        match self {
            Mix::Duck => 0,
            Mix::Voice => 1,
            Mix::Original => 2,
        }
    }
}

/// What a pipeline reads and what it makes.
#[derive(Debug, Clone)]
pub struct DubInput {
    pub ffmpeg: String,
    /// The film, as ffmpeg can read it.
    pub url: String,
    /// Stream index of the audio track to dub (None: the first audio stream).
    pub audio_stream: Option<i32>,
    pub total_secs: f64,
    /// The language spoken in the film, when known (a tag or a name).
    pub source_lang: Option<String>,
    /// Identifies the film file in the cache (a hash input; not shown anywhere).
    pub file_key: String,
}

#[derive(Debug, Clone)]
pub struct DubParams {
    /// BCP 47 tag of the language to speak.
    pub lang: String,
    /// The text-to-speech voice id.
    pub voice: String,
    pub lead_secs: u64,
    pub first_secs: u64,
}

/// Everything a pipeline needs from the outside: the models (each checks the switches and the
/// budget and counts what it spends), and the cache index. [`crate::AiService`] is the real one.
#[async_trait::async_trait]
pub trait DubIo: Send + Sync {
    fn settings(&self) -> Arc<Settings>;
    async fn stt(&self, wav: &[u8], lang: Option<&str>, secs: f64) -> Result<Transcript>;
    async fn llm(&self, system: &str, user: &str, max_tokens: u32) -> Result<String>;
    async fn tts(&self, text: &str, voice: &str, lang: &str) -> Result<Audio>;
    /// Whether a voice can be cloned from a sample now (switched on, and the provider can).
    fn can_clone(&self) -> bool {
        false
    }
    /// Make a voice from a WAV sample and return its id.
    async fn clone_voice(&self, _name: &str, _sample: Vec<u8>) -> Result<String> {
        Err(crate::error::AiError::Other(
            "voice cloning is not available".into(),
        ))
    }
    async fn index_put(&self, key: &str, kind: &str, idx: i32, path: &str, bytes: i64);
    async fn index_touch(&self, key: &str, kind: &str, idx: i32);
    /// Drop an index row (the file is removed by the caller).
    async fn index_forget(&self, _key: &str, _kind: &str, _idx: i32) {}
}

/// How a viewer's dub is going, for `GET /ai/dub/:session/status`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DubStatus {
    /// `idle` (nothing started), `preparing`, `ready`, `stopped` (the budget is used up) or `failed`.
    pub state: &'static str,
    /// Seconds of dubbed audio ready ahead of the viewer.
    pub lead_secs: f64,
    /// Seconds until the dub is ready to start (while `preparing`).
    pub eta_secs: Option<f64>,
    pub error: Option<String>,
}
