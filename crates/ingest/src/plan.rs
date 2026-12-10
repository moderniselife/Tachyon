//! Turning a parsed release into the title it belongs to. Pure: no database.

use chrono::NaiveDate;
use tachyon_release_parser::{normalize_title, Kind, Release};

/// A show or movie identity: display name, match key (`normalize_title`) and year.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TopRef {
    pub name: String,
    pub key: String,
    pub year: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeRef {
    pub show: TopRef,
    /// 0 for specials.
    pub season: i32,
    pub number: i32,
    pub absolute: Option<i32>,
    pub name: Option<String>,
    pub air_date: Option<NaiveDate>,
}

/// Where a file belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Movie(TopRef),
    Episode(EpisodeRef),
    /// Samples, trailers and other bonus material: not ingested.
    Extra,
    /// A video file we cannot place; it is stored without a title.
    Unmatched,
}

/// Decide the title for a release.
///
/// - Episode if there is any episode marker: season/episode numbers, an absolute number, an air
///   date, or the parser says so. Season defaults to 1 when only an absolute or bare episode
///   number is known (anime), and to 0 for specials. A daily show uses its year as season and
///   `month * 100 + day` as episode number. Of a multi-episode file only the first episode is used.
/// - Movie if the parser says so, or if it is unclassified but has a year.
pub fn plan(r: &Release) -> Plan {
    if r.kind == Kind::Extra {
        return Plan::Extra;
    }
    let key = normalize_title(&r.title);
    if key.is_empty() {
        return Plan::Unmatched;
    }
    let year = r.year.map(i32::from);
    let top = TopRef {
        name: r.title.trim().to_string(),
        key,
        year,
    };

    let is_episode = !r.episodes.is_empty()
        || r.absolute_episode.is_some()
        || r.air_date.is_some()
        || r.kind == Kind::Episode;
    if is_episode {
        let default_season = if r.special { 0 } else { 1 };
        let (season, number, absolute) = if let Some(&n) = r.episodes.first() {
            (
                r.season.map_or(default_season, |s| s as i32),
                n as i32,
                r.absolute_episode.map(|a| a as i32),
            )
        } else if let Some(a) = r.absolute_episode {
            (
                r.season.map_or(default_season, |s| s as i32),
                a as i32,
                Some(a as i32),
            )
        } else if let Some((y, m, d)) = r.air_date {
            (
                r.season.map_or(i32::from(y), |s| s as i32),
                i32::from(m) * 100 + i32::from(d),
                None,
            )
        } else {
            return Plan::Unmatched;
        };
        let air_date = r.air_date.and_then(|(y, m, d)| {
            NaiveDate::from_ymd_opt(i32::from(y), u32::from(m), u32::from(d))
        });
        return Plan::Episode(EpisodeRef {
            show: top,
            season,
            number,
            absolute,
            name: r.episode_title.clone().filter(|s| !s.trim().is_empty()),
            air_date,
        });
    }
    // A bare helper name ("info.mkv", "_unpack.mkv" inside a show folder) is not a film.
    if top.year.is_none() && is_junk_title(&top.key) {
        return Plan::Unmatched;
    }
    match r.kind {
        Kind::Movie => Plan::Movie(top),
        Kind::Unknown if top.year.is_some() => Plan::Movie(top),
        _ => Plan::Unmatched,
    }
}

/// Names release tools and scene groups give to stray files, never titles of their own.
pub fn is_junk_title(key: &str) -> bool {
    const JUNK: &[&str] = &[
        "info",
        "unpack",
        "unpacked",
        "sample",
        "proof",
        "trailer",
        "teaser",
        "extras",
        "extra",
        "featurette",
        "bonus",
        "rarbg",
        "eztv",
        "nfo",
        "readme",
        "temp",
        "tmp",
        "video",
        "movie",
        "file",
        "test",
        "intro",
        "outro",
        "credits",
    ];
    let k = key.trim().trim_matches(|c: char| !c.is_alphanumeric());
    JUNK.contains(&k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tachyon_release_parser::parse;

    fn ep(p: &str) -> EpisodeRef {
        match plan(&parse(p)) {
            Plan::Episode(e) => e,
            other => panic!("{p}: expected episode, got {other:?}"),
        }
    }

    #[test]
    fn stray_helper_files_are_not_titles() {
        for p in [
            "tvs/The News Puppets/info.mkv",
            "tvs/I'm a Celebrity... Unpacked/_unpack.mkv",
            "tvs/The News Puppets/info[EZTVx.to].mkv",
        ] {
            assert!(
                matches!(plan(&parse(p)), Plan::Unmatched | Plan::Extra),
                "{p}: {:?}",
                plan(&parse(p))
            );
        }
        // a real film with such a word and a year still counts
        assert!(matches!(
            plan(&parse("Movies/Proof (2005)/Proof.2005.1080p.mkv")),
            Plan::Movie(_)
        ));
    }

    #[test]
    fn movie_by_title_and_year() {
        match plan(&parse(
            "Movies/The Matrix (1999)/The.Matrix.1999.1080p.BluRay.x264-GRP.mkv",
        )) {
            Plan::Movie(t) => {
                assert_eq!(t.key, "matrix");
                assert_eq!(t.year, Some(1999));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn show_season_episode() {
        let e = ep("Shows/Breaking Bad/Season 02/Breaking.Bad.S02E05.720p.BluRay.x264-GRP.mkv");
        assert_eq!(
            (e.show.key.as_str(), e.season, e.number),
            ("breaking bad", 2, 5)
        );
    }

    #[test]
    fn anime_absolute_without_season_goes_to_season_one() {
        let e = ep("Anime/One Piece/[SubsPlease] One Piece - 1085 (1080p) [ABCD1234].mkv");
        assert_eq!((e.season, e.number, e.absolute), (1, 1085, Some(1085)));
        assert_eq!(e.show.key, "one piece");
    }

    #[test]
    fn specials_are_season_zero() {
        let e = ep("Shows/Doctor Who (2005)/Specials/Doctor.Who.2005.S00E03.Space.Pirates.mkv");
        assert_eq!((e.season, e.number), (0, 3));
    }

    #[test]
    fn extras_and_junk() {
        assert_eq!(
            plan(&parse("Movies/Foo (2020)/Featurettes/making-of-sample.mkv")),
            Plan::Extra
        );
        assert_eq!(plan(&Release::default()), Plan::Unmatched);
    }
}
