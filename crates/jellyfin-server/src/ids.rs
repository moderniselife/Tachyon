//! Stable Jellyfin GUIDs for Tachyon rows.
//!
//! Layout (big endian, 128 bits): `"tchy"` (32 bit) | kind (16 bit) | 0 (16 bit) | id (64 bit).
//! Nothing is stored: the GUID of a title is computed from its row id and parsed back, so ids
//! survive restarts and databases restores. The 32-hex form is what clients see.

use sha2::{Digest, Sha256};
use tachyon_jellyfin_api::Guid;

const PREFIX: u32 = 0x7463_6879; // "tchy"

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum IdKind {
    /// A row of `titles` (movie, show, season or episode).
    Title = 1,
    /// A row of `libraries` (shown as a `CollectionFolder` view).
    Library = 2,
    /// A row of `profiles` (a Jellyfin user is a Tachyon profile).
    Profile = 3,
    /// A row of `files` (an extra `MediaSource` of an item).
    File = 4,
    /// A name (person, studio): the first 8 bytes of its SHA-256.
    Name = 5,
    /// The server itself (derived from the token key by the server).
    Server = 6,
}

impl IdKind {
    fn from_u16(v: u16) -> Option<Self> {
        Some(match v {
            1 => Self::Title,
            2 => Self::Library,
            3 => Self::Profile,
            4 => Self::File,
            5 => Self::Name,
            6 => Self::Server,
            _ => return None,
        })
    }
}

pub fn make(kind: IdKind, id: u64) -> Guid {
    Guid(((PREFIX as u128) << 96) | ((kind as u16 as u128) << 80) | id as u128)
}

/// The kind and row id inside one of our GUIDs; `None` for foreign GUIDs.
pub fn parse(g: Guid) -> Option<(IdKind, u64)> {
    if (g.0 >> 96) as u32 != PREFIX || (g.0 >> 64) & 0xffff != 0 {
        return None;
    }
    Some((IdKind::from_u16((g.0 >> 80) as u16)?, g.0 as u64))
}

pub fn title(id: i64) -> Guid {
    make(IdKind::Title, id as u64)
}

pub fn library(id: i64) -> Guid {
    make(IdKind::Library, id as u64)
}

pub fn profile(id: i64) -> Guid {
    make(IdKind::Profile, id as u64)
}

pub fn file(id: i64) -> Guid {
    make(IdKind::File, id as u64)
}

pub fn name(n: &str) -> Guid {
    let d = Sha256::digest(n.trim().to_lowercase().as_bytes());
    make(
        IdKind::Name,
        u64::from_be_bytes(d[..8].try_into().expect("8 bytes")),
    )
}

/// Server id: 32 hex characters derived from a secret, so it is stable as long as the secret is.
pub fn server_id(secret: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(b"tachyon-jellyfin-server-id");
    h.update(secret);
    hex::encode(&h.finalize()[..16])
}

pub fn parse_title(s: &str) -> Option<i64> {
    match parse(s.parse().ok()?)? {
        (IdKind::Title, id) => Some(id as i64),
        _ => None,
    }
}

pub fn parse_library(s: &str) -> Option<i64> {
    match parse(s.parse().ok()?)? {
        (IdKind::Library, id) => Some(id as i64),
        _ => None,
    }
}

pub fn parse_profile(s: &str) -> Option<i64> {
    match parse(s.parse().ok()?)? {
        (IdKind::Profile, id) => Some(id as i64),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_every_kind() {
        for (k, id) in [
            (IdKind::Title, 1u64),
            (IdKind::Library, 42),
            (IdKind::Profile, 7),
            (IdKind::File, u32::MAX as u64 + 5),
            (IdKind::Name, u64::MAX),
        ] {
            let g = make(k, id);
            assert_eq!(parse(g), Some((k, id)));
            assert_eq!(g.to_string().len(), 32);
            // Dashed and upper-case spellings parse back to the same value.
            assert_eq!(
                parse(g.to_dashed().to_uppercase().parse().unwrap()),
                Some((k, id))
            );
        }
    }

    #[test]
    fn stable_literal() {
        assert_eq!(title(123).to_string(), "7463687900010000000000000000007b");
    }

    #[test]
    fn foreign_guids_do_not_parse() {
        assert_eq!(parse(Guid::NIL), None);
        assert_eq!(
            parse("5d1f3c1e0b8e4f0a9a7c2b6d4e8f1a30".parse().unwrap()),
            None
        );
        // Right prefix, unknown kind or non-zero reserved bits.
        assert_eq!(
            parse(Guid(((PREFIX as u128) << 96) | (99u128 << 80) | 1)),
            None
        );
        assert_eq!(
            parse(Guid(
                ((PREFIX as u128) << 96) | (1u128 << 80) | (1u128 << 64) | 1
            )),
            None
        );
    }

    #[test]
    fn typed_parsers_check_the_kind() {
        let t = title(5).to_string();
        assert_eq!(parse_title(&t), Some(5));
        assert_eq!(parse_library(&t), None);
        assert_eq!(parse_profile(&profile(9).to_string()), Some(9));
        assert_eq!(parse_title("nonsense"), None);
    }

    #[test]
    fn names_and_server_id() {
        assert_eq!(name("Keanu Reeves"), name("  keanu reeves "));
        assert_ne!(name("a"), name("b"));
        assert_eq!(server_id(b"k"), server_id(b"k"));
        assert_ne!(server_id(b"k"), server_id(b"j"));
        assert_eq!(server_id(b"k").len(), 32);
    }
}
