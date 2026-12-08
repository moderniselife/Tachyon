//! Jellyfin IDs are .NET GUIDs. In JSON they are always written as 32 lowercase
//! hex characters without dashes ("N" format). In URLs and query strings clients
//! may send dashed, upper-case or braced forms, so parsing is lenient.

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid GUID: {0:?}")]
pub struct GuidParseError(pub String);

/// A 128-bit id that displays as 32 lowercase hex characters, no dashes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Guid(pub u128);

impl Guid {
    pub const NIL: Guid = Guid(0);

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Guid(u128::from_be_bytes(bytes))
    }

    pub fn as_bytes(&self) -> [u8; 16] {
        self.0.to_be_bytes()
    }

    pub fn is_nil(&self) -> bool {
        self.0 == 0
    }

    /// Dashed 8-4-4-4-12 form, for logs or storage that wants the canonical UUID.
    pub fn to_dashed(&self) -> String {
        let h = format!("{:032x}", self.0);
        format!(
            "{}-{}-{}-{}-{}",
            &h[0..8],
            &h[8..12],
            &h[12..16],
            &h[16..20],
            &h[20..32]
        )
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

impl FromStr for Guid {
    type Err = GuidParseError;

    /// Accepts `N` (32 hex), `D` (dashed), and `B`/`P` (braces/parentheses) forms,
    /// any case. Does not accept the .NET `X` form.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || GuidParseError(s.to_string());
        let t = s.trim();
        let t = match (t.chars().next(), t.chars().last()) {
            (Some('{'), Some('}')) | (Some('('), Some(')')) if t.len() >= 2 => &t[1..t.len() - 1],
            _ => t,
        };
        let hex: String = if t.len() == 36 {
            let b = t.as_bytes();
            if b[8] != b'-' || b[13] != b'-' || b[18] != b'-' || b[23] != b'-' {
                return Err(err());
            }
            t.chars().filter(|c| *c != '-').collect()
        } else {
            t.to_string()
        };
        if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(err());
        }
        u128::from_str_radix(&hex, 16).map(Guid).map_err(|_| err())
    }
}

impl Serialize for Guid {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Guid {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(de::Error::custom)
    }
}

/// Format 16 raw bytes as a Jellyfin id (32 hex, no dashes).
pub fn format_guid(bytes: [u8; 16]) -> String {
    Guid::from_bytes(bytes).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_without_dashes() {
        let g: Guid = "A1B2C3D4-0000-4000-8000-0123456789AB".parse().unwrap();
        assert_eq!(g.to_string(), "a1b2c3d40000400080000123456789ab");
        assert_eq!(g.to_dashed(), "a1b2c3d4-0000-4000-8000-0123456789ab");
        assert_eq!(Guid::NIL.to_string(), "0".repeat(32));
    }

    #[test]
    fn parses_all_forms() {
        let n = "a1b2c3d40000400080000123456789ab";
        let want: Guid = n.parse().unwrap();
        for s in [
            "a1b2c3d4-0000-4000-8000-0123456789ab",
            "{a1b2c3d4-0000-4000-8000-0123456789ab}",
            "(a1b2c3d40000400080000123456789AB)",
            " A1B2C3D40000400080000123456789AB ",
        ] {
            assert_eq!(s.parse::<Guid>().unwrap(), want, "{s}");
        }
        for bad in [
            "",
            "xyz",
            "a1b2c3d4-0000-4000-8000-0123456789a",
            "a1b2c3d4_0000_4000_8000_0123456789ab",
        ] {
            assert!(bad.parse::<Guid>().is_err(), "{bad}");
        }
    }

    #[test]
    fn serde_uses_n_format() {
        let g: Guid = "a1b2c3d4-0000-4000-8000-0123456789ab".parse().unwrap();
        let j = serde_json::to_string(&g).unwrap();
        assert_eq!(j, "\"a1b2c3d40000400080000123456789ab\"");
        assert_eq!(serde_json::from_str::<Guid>(&j).unwrap(), g);
        assert_eq!(format_guid(g.as_bytes()), g.to_string());
    }
}
