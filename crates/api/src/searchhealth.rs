//! Whether searching for requests works at all. An indexer that finds nothing for one title is
//! normal; one that finds nothing for several different titles in a row, or says its trackers are
//! failing, is broken, and until now that looked the same as "nobody has released it yet".

use std::sync::{Mutex, MutexGuard, OnceLock};

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

/// This many different titles in a row with nothing at all found means it isn't the titles.
const TITLES: usize = 4;
/// One failed search can be a restart; this many in a row isn't.
const ERRORS: u32 = 3;

#[derive(Debug, Default)]
pub struct Health {
    /// Titles searched since anything was last found.
    empty: Vec<String>,
    errors: u32,
    error: Option<String>,
    problems: Vec<String>,
    found_at: Option<DateTime<Utc>>,
    searched_at: Option<DateTime<Utc>>,
    /// The people who manage requests have been told.
    told: bool,
}

/// The title in a search: "dark S01E02" and "dark S01" are the same one.
fn title_of(q: &str) -> String {
    q.split_whitespace()
        .take_while(|w| {
            let b = w.as_bytes();
            !(b.len() >= 3 && b[0].eq_ignore_ascii_case(&b's') && b[1].is_ascii_digit())
                && !(w.len() == 4 && w.chars().all(|c| c.is_ascii_digit()))
        })
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl Health {
    pub fn found(&mut self, q: &str, results: usize, problems: Vec<String>) {
        let now = Utc::now();
        self.searched_at = Some(now);
        self.errors = 0;
        self.error = None;
        self.problems = problems;
        if results > 0 {
            self.empty.clear();
            self.found_at = Some(now);
            self.told = false;
            return;
        }
        let t = title_of(q);
        if !t.is_empty() && !self.empty.contains(&t) {
            self.empty.push(t);
        }
    }

    pub fn failed(&mut self, error: &str) {
        self.searched_at = Some(Utc::now());
        self.errors += 1;
        self.error = Some(error.to_string());
    }

    fn broken(&self) -> bool {
        self.errors >= ERRORS || self.empty.len() >= TITLES
    }

    /// `broken`, `partial` (some trackers failing, others working) or `ok`.
    pub fn state(&self) -> &'static str {
        if self.broken() {
            "broken"
        } else if self.error.is_some() || !self.problems.is_empty() {
            "partial"
        } else {
            "ok"
        }
    }

    pub fn message(&self) -> Option<String> {
        let why = self.problems.join(". ");
        if self.errors >= ERRORS {
            return self
                .error
                .as_ref()
                .map(|e| format!("Searching for requests isn't working: {e}"));
        }
        if self.broken() {
            let n = self.empty.len();
            return Some(if why.is_empty() {
                format!("The indexers found nothing at all for the last {n} different titles, so they are probably failing. Check them.")
            } else {
                format!(
                    "The indexers found nothing at all for the last {n} different titles. {why}"
                )
            });
        }
        if let Some(e) = &self.error {
            return Some(format!("The last search failed: {e}"));
        }
        (!why.is_empty()).then(|| format!("Some indexers are failing. {why}"))
    }

    /// Added to a request that found nothing, when the indexers are the likely reason.
    pub fn blame(&self) -> Option<String> {
        (self.broken() || !self.problems.is_empty() && !self.empty.is_empty())
            .then(|| self.message())
            .flatten()
    }

    /// The warning to send, once for each time it breaks.
    fn announce(&mut self) -> Option<String> {
        if self.told || !self.broken() {
            return None;
        }
        self.told = true;
        self.message()
    }

    pub fn json(&self) -> Value {
        json!({
            "state": self.state(),
            "message": self.message(),
            "problems": self.problems,
            "searchedAt": self.searched_at,
            "foundAt": self.found_at,
        })
    }
}

/// How the indexer that requests use is doing, since the server started.
pub fn health() -> MutexGuard<'static, Health> {
    static H: OnceLock<Mutex<Health>> = OnceLock::new();
    H.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Tells the people who manage requests when searching breaks.
pub async fn announce(pool: &sqlx::PgPool) {
    let Some(message) = health().announce() else {
        return;
    };
    tracing::warn!("requests: {message}");
    let recipients = crate::notify::managers(pool, true)
        .await
        .unwrap_or_default();
    crate::notify::emit(
        pool,
        crate::notify::Event {
            kind: "search_failing".into(),
            subject: "Requests can't be found".into(),
            message,
            link: Some("/admin/requests".into()),
            recipients,
            ..Default::default()
        },
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_missing_title_is_not_a_fault() {
        let mut h = Health::default();
        for ep in 1..30 {
            h.found(&format!("sunshine girls S01E{ep:02}"), 0, vec![]);
        }
        h.found("sunshine girls S01", 0, vec![]);
        assert_eq!(h.state(), "ok");
        assert_eq!(h.message(), None);
        assert_eq!(h.blame(), None);
    }

    #[test]
    fn nothing_for_several_titles_is() {
        let mut h = Health::default();
        for t in ["dune 2024", "dark S01", "heat 1995", "ronin 1998"] {
            assert_eq!(h.announce(), None);
            h.found(t, 0, vec![]);
        }
        assert_eq!(h.state(), "broken");
        assert!(h.message().unwrap().contains("last 4 different titles"));
        assert!(h.announce().is_some());
        // Said once, and again only after it has worked in between
        assert_eq!(h.announce(), None);
        h.found("dune 2024", 12, vec![]);
        assert_eq!(h.state(), "ok");
        assert!(!h.told);
    }

    #[test]
    fn says_what_the_indexer_says() {
        let mut h = Health::default();
        let gone = "TorrentGalaxyClone has no definition".to_string();
        h.found("dune 2024", 5, vec![gone.clone()]);
        assert_eq!(h.state(), "partial");
        // It found something, so a request that fails isn't the indexers' doing
        assert_eq!(h.blame(), None);
        h.found("dark S01", 0, vec![gone]);
        assert!(h.blame().unwrap().contains("TorrentGalaxyClone"));
    }

    #[test]
    fn errors() {
        let mut h = Health::default();
        h.failed("indexer unreachable");
        assert_eq!(h.state(), "partial");
        h.failed("indexer unreachable");
        h.failed("indexer unreachable");
        assert_eq!(h.state(), "broken");
        assert!(h.message().unwrap().ends_with("indexer unreachable"));
        h.found("x", 1, vec![]);
        assert_eq!(h.state(), "ok");
    }

    #[test]
    fn titles() {
        assert_eq!(title_of("Dark S01E02"), "dark");
        assert_eq!(title_of("dune part two 2024"), "dune part two");
        assert_eq!(title_of("snl 2025 12 16"), "snl");
    }
}
