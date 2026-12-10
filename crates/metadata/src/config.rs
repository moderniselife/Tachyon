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
    /// OMDb key: turns on IMDb / Rotten Tomatoes / Metacritic ratings.
    pub omdb_api_key: Option<String>,
    /// fanart.tv personal key: turns on clear logos, clear art and banners.
    pub fanart_api_key: Option<String>,
    /// Language of titles, overviews and artwork, e.g. `en-US`, `de`.
    pub metadata_language: Option<String>,
    /// Country whose age rating is preferred, e.g. `AU` (then AU, then US).
    pub metadata_country: Option<String>,
    /// AniList lookups for anime (no key needed).
    pub anilist: bool,
    /// Overrides of the API bases (tests, proxies).
    pub omdb_base_url: Option<String>,
    pub fanart_base_url: Option<String>,
    pub anilist_url: Option<String>,
}

impl MetadataConfig {
    /// The TMDB client with the configured language, when there is a key.
    pub fn tmdb(&self) -> Result<Option<crate::TmdbClient>, crate::tmdb::TmdbError> {
        let Some(key) = self.tmdb_api_key.as_deref().filter(|k| !k.is_empty()) else {
            return Ok(None);
        };
        let c = crate::TmdbClient::new(
            key,
            self.tmdb_base_url.as_deref(),
            self.tmdb_image_base.as_deref(),
        )?;
        Ok(Some(match self.metadata_language.as_deref() {
            Some(l) if !l.trim().is_empty() => c.with_language(l),
            _ => c,
        }))
    }

    /// The optional sources that are switched on. People pages come with TMDB itself.
    pub fn extras(&self) -> anyhow::Result<crate::deepen::Extras> {
        let key = |k: &Option<String>| k.clone().filter(|k| !k.trim().is_empty());
        Ok(crate::deepen::Extras {
            omdb: key(&self.omdb_api_key)
                .map(|k| crate::omdb::OmdbClient::new(&k, self.omdb_base_url.as_deref()))
                .transpose()?,
            fanart: key(&self.fanart_api_key)
                .map(|k| crate::fanart::FanartClient::new(&k, self.fanart_base_url.as_deref()))
                .transpose()?,
            anilist: if self.anilist {
                Some(crate::anilist::AniListClient::new(
                    self.anilist_url.as_deref(),
                )?)
            } else {
                None
            },
            people: true,
        })
    }

    /// A ready enricher (TMDB plus the enabled extras); `None` without a TMDB key.
    pub fn enricher(
        &self,
        pool: sqlx::PgPool,
        art: crate::ArtStore,
    ) -> anyhow::Result<Option<crate::Enricher>> {
        let Some(tmdb) = self.tmdb()? else {
            return Ok(None);
        };
        Ok(Some(
            crate::Enricher::new(pool, tmdb, art)
                .with_extras(self.extras()?)
                .with_country(self.metadata_country.clone()),
        ))
    }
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
        if plex_path.starts_with(&r.plex_prefix)
            && best.is_none_or(|b| r.plex_prefix.len() > b.plex_prefix.len())
        {
            best = Some(r);
        }
    }
    best.and_then(|r| r.map(plex_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(prefix: &str, source: &str, strip: &str, add: &str) -> PathRule {
        PathRule {
            plex_prefix: prefix.into(),
            source: source.into(),
            strip: strip.into(),
            add: add.into(),
        }
    }

    #[test]
    fn maps_prefix_to_source() {
        let rules = [rule(
            "/all/home/joseph/schrodrive/webdav/971188/",
            "webdav971188",
            "",
            "",
        )];
        assert_eq!(
            map_path(
                &rules,
                "/all/home/joseph/schrodrive/webdav/971188/Movies/Heat (1995)/Heat.mkv"
            ),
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
        assert_eq!(
            map_path(&rules, "/mnt/debrid/tv/Show/S01E01.mkv"),
            Some(("debrid".into(), "shows/Show/S01E01.mkv".into()))
        );
        assert_eq!(
            map_path(&rules, "/mnt/debrid/movies/M.mkv"),
            Some(("debrid".into(), "shows/movies/M.mkv".into()))
        );
        assert_eq!(
            map_path(&rules, "/mnt/local/a.mkv"),
            Some(("all".into(), "local/a.mkv".into()))
        );
    }
}
