//! Library rules: which library a title belongs to, by source and path prefix.
//!
//! A library's `rules` json is either one rule or `{"rules": [rule, ...]}`:
//!
//! ```json
//! {"rules": [
//!   {"sources": ["debrid-a"], "path_prefixes": ["movies", "films/4k"]},
//!   {"sources": ["nas"], "exclude_prefixes": ["nas/kids"]}
//! ]}
//! ```
//!
//! A rule matches a file when its source is listed (or `sources` is absent) and its path starts
//! with one of the prefixes (or `path_prefixes` is absent) and with none of `exclude_prefixes`.
//! Prefixes match whole path segments, case-insensitively, with or without a leading slash.
//! A rule with neither `sources` nor `path_prefixes` matches nothing, unless it says `"all": true`.
//! Libraries are tried in id order and the first library with a matching rule wins.

use serde_json::Value;
use tachyon_catalog::{Library, LibraryId, LibraryKind};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rule {
    pub sources: Vec<String>,
    pub path_prefixes: Vec<String>,
    pub exclude_prefixes: Vec<String>,
    pub all: bool,
}

fn norm(p: &str) -> String {
    p.trim_matches('/').to_lowercase()
}

fn under(path: &str, prefix: &str) -> bool {
    prefix.is_empty()
        || path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|r| r.starts_with('/'))
}

fn strings(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

impl Rule {
    pub fn from_json(v: &Value) -> Rule {
        let prefixes = if v.get("path_prefixes").is_some() {
            v.get("path_prefixes")
        } else {
            v.get("path_prefix")
        };
        Rule {
            sources: strings(v.get("sources").or_else(|| v.get("source"))),
            path_prefixes: strings(prefixes).iter().map(|p| norm(p)).collect(),
            exclude_prefixes: strings(v.get("exclude_prefixes"))
                .iter()
                .map(|p| norm(p))
                .collect(),
            all: v.get("all").and_then(Value::as_bool).unwrap_or(false),
        }
    }

    pub fn matches(&self, source: &str, path: &str) -> bool {
        if self.sources.is_empty() && self.path_prefixes.is_empty() && !self.all {
            return false;
        }
        if !self.sources.is_empty() && !self.sources.iter().any(|s| s == source) {
            return false;
        }
        let p = norm(path);
        if !self.path_prefixes.is_empty() && !self.path_prefixes.iter().any(|x| under(&p, x)) {
            return false;
        }
        !self.exclude_prefixes.iter().any(|x| under(&p, x))
    }
}

/// All libraries' rules, in priority order.
#[derive(Debug, Clone, Default)]
pub struct LibraryRules {
    libraries: Vec<(LibraryId, LibraryKind, Vec<Rule>)>,
}

impl LibraryRules {
    pub fn from_libraries(libs: &[Library]) -> Self {
        let mut libraries: Vec<(LibraryId, LibraryKind, Vec<Rule>)> = libs
            .iter()
            .map(|l| {
                let rules = match l.rules.get("rules").and_then(Value::as_array) {
                    Some(a) => a.iter().map(Rule::from_json).collect(),
                    None => vec![Rule::from_json(&l.rules)],
                };
                (l.id, l.kind, rules)
            })
            .collect();
        libraries.sort_by_key(|(id, ..)| *id);
        Self { libraries }
    }

    /// The first library with a rule matching this file.
    pub fn resolve(&self, source: &str, path: &str) -> Option<LibraryId> {
        self.resolve_kind(source, path).map(|(id, _)| id)
    }

    /// Like [`resolve`](Self::resolve), with the kind of the library.
    pub fn resolve_kind(&self, source: &str, path: &str) -> Option<(LibraryId, LibraryKind)> {
        self.libraries
            .iter()
            .find(|(_, _, rules)| rules.iter().any(|r| r.matches(source, path)))
            .map(|(id, kind, _)| (*id, *kind))
    }

    pub fn is_empty(&self) -> bool {
        self.libraries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tachyon_catalog::LibraryKind;

    fn lib(id: i64, rules: Value) -> Library {
        Library {
            id: LibraryId(id),
            name: format!("l{id}"),
            kind: LibraryKind::Mixed,
            rules,
            created_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn first_matching_library_wins() {
        let r = LibraryRules::from_libraries(&[
            lib(2, json!({"sources": ["nas"]})),
            lib(
                1,
                json!({"rules": [{"sources": ["debrid"], "path_prefixes": ["/Movies/", "films"]}]}),
            ),
        ]);
        assert_eq!(
            r.resolve("debrid", "movies/A (2020)/a.mkv"),
            Some(LibraryId(1))
        );
        assert_eq!(r.resolve("debrid", "FILMS/x.mkv"), Some(LibraryId(1)));
        assert_eq!(r.resolve("debrid", "shows/x.mkv"), None);
        assert_eq!(r.resolve("nas", "anything/x.mkv"), Some(LibraryId(2)));
    }

    #[test]
    fn prefixes_match_whole_segments_and_excludes_win() {
        let r = LibraryRules::from_libraries(&[
            lib(
                1,
                json!({"path_prefix": "movies", "exclude_prefixes": ["movies/kids"]}),
            ),
            lib(2, json!({"path_prefixes": ["movies/kids", "moviesx"]})),
        ]);
        assert_eq!(r.resolve("s", "movies/a.mkv"), Some(LibraryId(1)));
        assert_eq!(r.resolve("s", "movies/kids/a.mkv"), Some(LibraryId(2)));
        assert_eq!(r.resolve("s", "moviesx/a.mkv"), Some(LibraryId(2)));
        assert_eq!(r.resolve("s", "movies2/a.mkv"), None);
    }

    #[test]
    fn empty_rules_match_nothing_unless_all() {
        let r = LibraryRules::from_libraries(&[
            lib(1, json!({})),
            lib(2, json!({"rules": [{}]})),
            lib(3, json!({"all": true})),
        ]);
        assert_eq!(r.resolve("s", "a/b.mkv"), Some(LibraryId(3)));
        let r = LibraryRules::from_libraries(&[lib(1, json!({}))]);
        assert_eq!(r.resolve("s", "a/b.mkv"), None);
    }
}
