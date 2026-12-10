//! Background media analysis, all through ffmpeg:
//!
//! - [`trickplay`]: tile sheets of scrub thumbnails (layout math, ffmpeg arguments, the job).
//! - [`fingerprint`]: audio fingerprints (ffmpeg's chromaprint muxer, or a spectral fingerprint
//!   computed here from mono 8 kHz PCM) and the search for a segment two episodes share.
//! - [`markers`]: intro detection across a season, credits detection from the last minutes.
//!
//! Nothing here touches the catalog; the server's analysis worker decides what to run and stores
//! the results.

pub mod ffmpeg;
pub mod fingerprint;
pub mod loudness;
pub mod markers;
pub mod trickplay;
