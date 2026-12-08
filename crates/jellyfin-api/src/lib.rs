//! Types and helpers for the part of the Jellyfin server API that Tachyon implements,
//! so Jellyfin client apps (Infuse, Swiftfin, Findroid, Jellyfin Android TV, Jellyfin
//! Web, Moonfin) can log in, browse and play. See `docs/jellyfin-api.md`.
//!
//! Wire rules these types follow:
//! - JSON property names are PascalCase.
//! - Null/absent optional values are omitted when writing (`Option` + `skip_serializing_if`).
//! - Ids are 32 lowercase hex characters without dashes ([`Guid`]).
//! - Times of day and positions are in ticks of 100 ns ([`ticks`]).
//! - Date-times are ISO 8601 UTC strings ([`datetime::format_datetime_utc`]).
//! - Enums are strings.

pub mod auth;
pub mod datetime;
pub mod discovery;
pub mod guid;
pub mod models;
pub mod ticks;

pub use auth::{find_token, parse_authorization_header, AuthHeader};
pub use guid::{format_guid, Guid, GuidParseError};
pub use models::*;
pub use ticks::{ms_to_ticks, ticks_to_ms, TICKS_PER_MS, TICKS_PER_SECOND};
