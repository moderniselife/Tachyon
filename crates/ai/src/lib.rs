//! Tachyon's bring-your-own-LLM features. Everything is off until an admin configures a
//! provider (Anthropic, OpenAI, or any compatible endpoint) and turns features on.
//!
//! - [`config`]: settings, kill switch, budgets, redaction. API keys are never shown.
//! - [`provider`], [`stt`] and [`tts`]: language models, speech-to-text and text-to-speech over HTTP, with retries.
//! - [`subtitles`], [`transcribe`], [`translate`], [`vtt`]: AI subtitles and translation.
//! - [`organise`]: the review queue for matches and fixes.
//! - [`nl`]: natural-language rules and recaps.

pub mod config;
pub mod dub;
pub mod error;
pub mod http;
pub mod json;
pub mod nl;
pub mod organise;
pub mod pacer;
pub mod posters;
pub mod pricing;
pub mod provider;
pub mod reviewer;
pub mod service;
pub mod stt;
pub mod subtitles;
pub mod transcribe;
pub mod translate;
pub mod tts;
pub mod vtt;

pub use config::{Feature, FileConfig, Settings, FEATURES};
pub use error::AiError;
pub use service::{AiService, UpdateError};
