//! Streaming from the Plex servers friends have shared with the owner's Plex account.
//!
//! Tachyon always identifies itself honestly to those servers (`X-Plex-Product: Tachyon`, its own
//! client identifier, device name `Tachyon (<server name>)`); it never poses as an official Plex
//! client. Friends' servers are somebody else's: imports are paged modestly and paced, whole
//! rescans happen at most daily, and at most N streams run to one server at a time.

pub mod account;
pub mod client;
pub mod hls;
pub mod identity;
pub mod import;
pub mod limit;
pub mod manager;
pub mod proxy;
pub mod settings;
#[cfg(feature = "testkit")]
pub mod testkit;

pub use account::{Connection, Pin, PlexTv, Resource};
pub use client::{FriendClient, TranscodeParams};
pub use identity::Identity;
pub use import::ImportStats;
pub use limit::{Busy, Lease, Streams};
pub use manager::{source_name, FriendError, LibraryRow, PinState, PlexFriends, ServerRow};
pub use proxy::{HlsReply, RemoteMedia, HLS_PREFIX};
pub use settings::{FriendTitles, Options, Transcode};
