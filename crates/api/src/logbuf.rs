//! In-memory ring buffer of the most recent log lines, with a live feed for the admin panel.
//!
//! The server installs a `tracing` layer that calls [`LogBuffer::push`]; the admin API reads
//! it back with [`LogBuffer::query`] and follows it with [`LogBuffer::subscribe`].

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::broadcast;

/// Lines kept.
pub const CAPACITY: usize = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Level {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "trace" => Self::Trace,
            "debug" => Self::Debug,
            "info" => Self::Info,
            "warn" | "warning" => Self::Warn,
            "error" => Self::Error,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    /// Increases by one per line, for "everything after".
    pub seq: u64,
    pub time: DateTime<Utc>,
    pub level: Level,
    pub target: String,
    pub message: String,
}

/// What a reader wants: at least `level`, containing `text` (case-insensitive), after `after`.
#[derive(Debug, Clone, Default)]
pub struct LogFilter {
    pub level: Option<Level>,
    pub text: Option<String>,
    pub after: Option<u64>,
}

impl LogFilter {
    pub fn matches(&self, l: &LogLine) -> bool {
        if self.level.is_some_and(|min| l.level < min) {
            return false;
        }
        if self.after.is_some_and(|a| l.seq <= a) {
            return false;
        }
        match self.text.as_deref().map(str::to_lowercase) {
            Some(t) if !t.is_empty() => {
                l.message.to_lowercase().contains(&t) || l.target.to_lowercase().contains(&t)
            }
            _ => true,
        }
    }
}

struct Inner {
    lines: VecDeque<LogLine>,
    next: u64,
}

pub struct LogBuffer {
    cap: usize,
    inner: Mutex<Inner>,
    tx: broadcast::Sender<LogLine>,
}

impl LogBuffer {
    pub fn new(cap: usize) -> Self {
        let (tx, _) = broadcast::channel(512);
        Self {
            cap: cap.max(1),
            inner: Mutex::new(Inner {
                lines: VecDeque::new(),
                next: 1,
            }),
            tx,
        }
    }

    /// The process-wide buffer the server's tracing layer writes to.
    pub fn global() -> &'static LogBuffer {
        static G: OnceLock<LogBuffer> = OnceLock::new();
        G.get_or_init(|| LogBuffer::new(CAPACITY))
    }

    pub fn push(&self, level: Level, target: &str, message: String) {
        let line = {
            let mut i = self.inner.lock().expect("log buffer lock");
            let line = LogLine {
                seq: i.next,
                time: Utc::now(),
                level,
                target: target.to_owned(),
                message,
            };
            i.next += 1;
            if i.lines.len() >= self.cap {
                i.lines.pop_front();
            }
            i.lines.push_back(line.clone());
            line
        };
        // No receivers is the normal case.
        let _ = self.tx.send(line);
    }

    /// The newest `limit` matching lines, oldest first.
    pub fn query(&self, f: &LogFilter, limit: usize) -> Vec<LogLine> {
        let i = self.inner.lock().expect("log buffer lock");
        let mut out: Vec<LogLine> = i
            .lines
            .iter()
            .rev()
            .filter(|l| f.matches(l))
            .take(limit)
            .cloned()
            .collect();
        out.reverse();
        out
    }

    /// Sequence number of the newest line (0 when empty).
    pub fn latest(&self) -> u64 {
        self.inner.lock().expect("log buffer lock").next - 1
    }

    pub fn len(&self) -> usize {
        self.inner.lock().expect("log buffer lock").lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LogLine> {
        self.tx.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_newest() {
        let b = LogBuffer::new(3);
        for n in 0..5 {
            b.push(Level::Info, "t", format!("line {n}"));
        }
        let all = b.query(&LogFilter::default(), 100);
        assert_eq!(
            all.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(),
            ["line 2", "line 3", "line 4"]
        );
        assert_eq!(all[0].seq, 3);
        assert_eq!(b.latest(), 5);
        assert_eq!(b.len(), 3);
    }

    #[test]
    fn holds_five_thousand() {
        let b = LogBuffer::new(CAPACITY);
        for n in 0..5_200 {
            b.push(Level::Debug, "t", n.to_string());
        }
        assert_eq!(b.len(), 5_000);
        assert_eq!(
            b.query(&LogFilter::default(), 10_000)
                .first()
                .unwrap()
                .message,
            "200"
        );
    }

    #[test]
    fn filters_by_level_text_and_after() {
        let b = LogBuffer::new(100);
        b.push(Level::Debug, "tachyon::indexer", "queued 4".into());
        b.push(Level::Info, "tachyon::indexer", "indexed A.mkv".into());
        b.push(
            Level::Warn,
            "tachyon::source",
            "Index failed: timeout".into(),
        );
        b.push(Level::Error, "tachyon::api", "database error".into());
        let f = |level, text: Option<&str>, after| LogFilter {
            level,
            text: text.map(Into::into),
            after,
        };
        assert_eq!(b.query(&f(Some(Level::Warn), None, None), 10).len(), 2);
        assert_eq!(
            b.query(&f(None, Some("INDEX"), None), 10).len(),
            3,
            "text matches message or target, any case"
        );
        assert_eq!(
            b.query(&f(Some(Level::Info), Some("index"), None), 10)
                .len(),
            2
        );
        assert_eq!(b.query(&f(None, None, Some(2)), 10).len(), 2);
        assert_eq!(
            b.query(&f(None, None, None), 2).len(),
            2,
            "limit keeps the newest"
        );
        assert_eq!(
            b.query(&f(None, None, None), 2)[1].message,
            "database error"
        );
    }

    #[tokio::test]
    async fn subscribers_see_new_lines() {
        let b = LogBuffer::new(10);
        let mut rx = b.subscribe();
        b.push(Level::Warn, "t", "hello".into());
        assert_eq!(rx.recv().await.unwrap().message, "hello");
    }

    #[test]
    fn level_parse_and_order() {
        assert_eq!(Level::parse("WARN"), Some(Level::Warn));
        assert_eq!(Level::parse("nope"), None);
        assert!(Level::Error > Level::Info);
    }
}

/// A log line with what could let someone in taken out: `token=`, `key=`, `password=`-style
/// values, `Bearer` tokens and `user:password@` in addresses. For readers who aren't admins (the
/// diagnostics account): they see what happened, not the keys.
pub fn redact(message: &str) -> String {
    const KEYS: [&str; 12] = [
        "token=",
        "api_key=",
        "apikey=",
        "key=",
        "password=",
        "pass=",
        "passwd=",
        "secret=",
        "sig=",
        "signature=",
        "auth=",
        "cookie=",
    ];
    let lower = message.to_ascii_lowercase();
    let b = message.as_bytes();
    // where a value ends: at a delimiter, or the closing quote when it starts with one
    let value_end = |from: usize| -> usize {
        match b.get(from) {
            Some(&q @ (b'"' | b'\'')) => message[from + 1..]
                .find(q as char)
                .map_or(message.len(), |n| from + 1 + n + 1),
            _ => message[from..]
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ',' | ')' | ']' | '}' | ';')
                })
                .map_or(message.len(), |n| from + n),
        }
    };
    let mut out = String::with_capacity(message.len());
    let mut i = 0;
    while i < b.len() {
        // key=value, at the start of a word (`access_token=` counts, `monkey=` doesn't)
        let word_start = i == 0 || !b[i - 1].is_ascii_alphanumeric();
        if word_start {
            if let Some(k) = KEYS.iter().find(|k| lower[i..].starts_with(*k)) {
                out.push_str(&message[i..i + k.len()]);
                i += k.len();
                let end = value_end(i);
                if end > i {
                    out.push_str("[hidden]");
                }
                i = end;
                continue;
            }
            if lower[i..].starts_with("bearer ") {
                out.push_str(&message[i..i + 7]);
                i += 7;
                let end = value_end(i);
                if end > i {
                    out.push_str("[hidden]");
                }
                i = end;
                continue;
            }
        }
        // scheme://user:password@host
        if message[i..].starts_with("://") {
            out.push_str("://");
            i += 3;
            let rest = &message[i..];
            let stop = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\''))
                .unwrap_or(rest.len());
            if let Some(at) = rest[..stop].rfind('@') {
                if rest[..at].contains(':') {
                    out.push_str("[hidden]@");
                    i += at + 1;
                }
            }
            continue;
        }
        let ch = message[i..].chars().next().expect("in bounds");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod redact_tests {
    use super::redact;

    #[test]
    fn keys_and_passwords_are_hidden() {
        assert_eq!(
            redact("GET /api/v1/stream/5?token=abc.def&x=1 failed"),
            "GET /api/v1/stream/5?token=[hidden]&x=1 failed"
        );
        assert_eq!(
            redact("refresh access_token=zz9 ok"),
            "refresh access_token=[hidden] ok"
        );
        assert_eq!(
            redact("tmdb api_key=XYZ123 timed out"),
            "tmdb api_key=[hidden] timed out"
        );
        assert_eq!(
            redact("Authorization: Bearer eyJhbGci.x.y sent"),
            "Authorization: Bearer [hidden] sent"
        );
        assert_eq!(
            redact("webdav https://joe:s3cret@dav.example.com/media/a.mkv: 503"),
            "webdav https://[hidden]@dav.example.com/media/a.mkv: 503"
        );
        assert_eq!(
            redact("login password=\"hunter 2\" bad"),
            "login password=[hidden] bad"
        );
    }

    #[test]
    fn ordinary_text_is_left_alone() {
        let s =
            "subtitles: 0 results for The Office S02E05 (en) monkey=3 https://example.com/x?page=2";
        assert_eq!(redact(s), s);
        assert_eq!(
            redact("épisode 2 — pas de sous-titres"),
            "épisode 2 — pas de sous-titres"
        );
    }
}
