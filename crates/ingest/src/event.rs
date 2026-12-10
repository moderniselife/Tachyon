use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Deserializer, Serialize};

use crate::error::Result;

/// What happened to a file on a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileEventKind {
    #[serde(alias = "created", alias = "add")]
    Added,
    #[serde(alias = "modified", alias = "updated", alias = "change")]
    Changed,
    #[serde(alias = "deleted", alias = "remove")]
    Removed,
}

/// A file appearing, changing or disappearing on a source. This is what walkers produce and what
/// arrives on the NATS JetStream subject `tachyon.files.<source>`.
///
/// `path` is relative to the source root, with `/` separators and no leading slash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEvent {
    #[serde(rename = "event", alias = "kind", alias = "type", alias = "op")]
    pub kind: FileEventKind,
    /// Source name. May be empty in a NATS payload; see [`decode_nats_message`].
    #[serde(default)]
    pub source: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    /// RFC 3339 string, or unix seconds / milliseconds when decoding.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_mtime"
    )]
    pub mtime: Option<DateTime<Utc>>,
}

impl FileEvent {
    pub fn new(kind: FileEventKind, source: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            kind,
            source: source.into(),
            path: path.into(),
            size: None,
            etag: None,
            mtime: None,
        }
    }

    pub fn added(source: impl Into<String>, path: impl Into<String>, size: Option<u64>) -> Self {
        Self {
            size,
            ..Self::new(FileEventKind::Added, source, path)
        }
    }

    pub fn removed(source: impl Into<String>, path: impl Into<String>) -> Self {
        Self::new(FileEventKind::Removed, source, path)
    }

    pub fn with_etag(mut self, etag: impl Into<String>) -> Self {
        self.etag = Some(etag.into());
        self
    }

    pub fn with_mtime(mut self, mtime: DateTime<Utc>) -> Self {
        self.mtime = Some(mtime);
        self
    }
}

/// NATS subject for a source's file events.
pub fn subject_for_source(source: &str) -> String {
    format!("tachyon.files.{source}")
}

/// The source name in a `tachyon.files.<source>` subject (the source itself may contain dots).
pub fn source_from_subject(subject: &str) -> Option<&str> {
    subject
        .strip_prefix("tachyon.files.")
        .filter(|s| !s.is_empty())
}

/// Decode a JetStream payload (one JSON event).
pub fn decode_nats_payload(payload: &[u8]) -> Result<FileEvent> {
    Ok(serde_json::from_slice(payload)?)
}

/// Decode a JetStream message; a payload without a `source` takes it from the subject.
pub fn decode_nats_message(subject: &str, payload: &[u8]) -> Result<FileEvent> {
    let mut ev = decode_nats_payload(payload)?;
    if ev.source.is_empty() {
        if let Some(s) = source_from_subject(subject) {
            ev.source = s.to_string();
        }
    }
    Ok(ev)
}

fn de_mtime<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<DateTime<Utc>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Int(i64),
        Float(f64),
        Str(String),
    }
    fn from_num(n: f64) -> Option<DateTime<Utc>> {
        // values this large are milliseconds
        let ms = if n.abs() >= 1e11 { n } else { n * 1000.0 };
        Utc.timestamp_millis_opt(ms as i64).single()
    }
    let raw = Option::<Raw>::deserialize(d)?;
    Ok(match raw {
        None => None,
        Some(Raw::Int(n)) => from_num(n as f64),
        Some(Raw::Float(f)) => from_num(f),
        Some(Raw::Str(s)) => {
            let s = s.trim();
            if s.is_empty() {
                None
            } else if let Ok(n) = s.parse::<f64>() {
                from_num(n)
            } else {
                DateTime::parse_from_rfc3339(s)
                    .or_else(|_| DateTime::parse_from_rfc2822(s))
                    .map(|d| d.with_timezone(&Utc))
                    .map_err(|e| serde::de::Error::custom(format!("bad mtime {s:?}: {e}")))
                    .map(Some)?
            }
        }
    })
}
