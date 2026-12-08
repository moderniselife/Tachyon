//! Settings the metadata features read from the server config.

use serde::Deserialize;

/// Maps a Plex file path to a Tachyon `(source, path)`.
///
/// A Plex path starting with `plex_prefix` belongs to `source`; the rest of the path, after
/// removing `strip` if it starts with it and putting `add` in front, is the path in that source.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct PathRule {
    pub plex_prefix: String,
    pub source: String,
    #[serde(default)]
    pub strip: String,
    #[serde(default)]
    pub add: String,
}

#[derive(Debug, Clone, Default)]
pub struct MetadataConfig {
    pub plex_url: Option<String>,
    pub plex_token: Option<String>,
    pub plex_path_rules: Vec<PathRule>,
    pub tmdb_api_key: Option<String>,
    /// Override of the TMDB API base (tests, proxies).
    pub tmdb_base_url: Option<String>,
    /// Override of the TMDB image base.
    pub tmdb_image_base: Option<String>,
}

impl PathRule {
    /// Apply the rule to a Plex path; `None` when the prefix does not match.
    pub fn map(&self, plex_path: &str) -> Option<(String, String)> {
        let rest = plex_path.strip_prefix(&self.plex_prefix)?;
        let rest = rest.strip_prefix(&self.strip).unwrap_or(rest);
        Some((self.source.clone(), format!("{}{}", self.add, rest)))
    }
}

/// The first matching rule wins; rules are tried longest prefix first so a nested prefix
/// can override a broader one regardless of config order.
pub fn map_path(rules: &[PathRule], plex_path: &str) -> Option<(String, String)> {
    let mut best: Option<&PathRule> = None;
    for r in rules {
        if plex_path.starts_with(&r.plex_prefix) && best.is_none_or(|b| r.plex_prefix.len() > b.plex_prefix.len()) {
            best = Some(r);
        }
    }
    best.and_then(|r| r.map(plex_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(prefix: &str, source: &str, strip: &str, add: &str) -> PathRule {
        PathRule { plex_prefix: prefix.into(), source: source.into(), strip: strip.into(), add: add.into() }
    }

    #[test]
    fn maps_prefix_to_source() {
        let rules = [rule("/all/home/joseph/schrodrive/webdav/971188/", "webdav971188", "", "")];
        assert_eq!(
            map_path(&rules, "/all/home/joseph/schrodrive/webdav/971188/Movies/Heat (1995)/Heat.mkv"),
            Some(("webdav971188".into(), "Movies/Heat (1995)/Heat.mkv".into()))
        );
        assert_eq!(map_path(&rules, "/other/x.mkv"), None);
    }

    #[test]
    fn longest_prefix_wins_and_strip_add_apply() {
        let rules = [
            rule("/mnt/", "all", "", ""),
            rule("/mnt/debrid/", "debrid", "tv/", "shows/"),
        ];
        assert_eq!(map_path(&rules, "/mnt/debrid/tv/Show/S01E01.mkv"), Some(("debrid".into(), "shows/Show/S01E01.mkv".into())));
        assert_eq!(map_path(&rules, "/mnt/debrid/movies/M.mkv"), Some(("debrid".into(), "shows/movies/M.mkv".into())));
        assert_eq!(map_path(&rules, "/mnt/local/a.mkv"), Some(("all".into(), "local/a.mkv".into())));
    }
}
