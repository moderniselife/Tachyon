//! Synthetic catalogs and templates for tests.

use crate::catalog::{RawEpisode, RawMovie, RawShow};
use crate::model::*;

pub fn raw_show(
    title: &str,
    genres: &[&str],
    rating: &str,
    eps: usize,
    minutes: f64,
    id0: i64,
) -> RawShow {
    RawShow {
        title: title.into(),
        genres: genres.iter().map(|s| s.to_string()).collect(),
        rating: Some(rating.into()),
        episodes: (0..eps)
            .map(|i| RawEpisode {
                id: id0 + i as i64,
                season: (i / 10) as i32 + 1,
                episode: (i % 10) as i32 + 1,
                title: format!("Ep {}", i + 1),
                duration_ms: (minutes * 60_000.0) as i64,
            })
            .collect(),
        ..Default::default()
    }
}

pub fn raw_movie(id: i64, title: &str, genres: &[&str], rating: &str, minutes: i64) -> RawMovie {
    RawMovie {
        id,
        title: title.into(),
        genres: genres.iter().map(|s| s.to_string()).collect(),
        rating: Some(rating.into()),
        duration_ms: minutes * 60_000,
        year: Some(2000),
    }
}

pub fn fixed_settings() -> Settings {
    Settings {
        timezone: "+10:00".into(),
        ..Default::default()
    }
}

pub fn spec(number: i32, classification: &str, template: Template) -> ChannelSpec {
    let mut template = template;
    template.normalize("05:00");
    ChannelSpec {
        id: number as i64,
        number,
        name: format!("Ch{number}"),
        kind: if template.show.is_some() {
            "single-show".into()
        } else {
            "syndicate-template".into()
        },
        classification: classification.into(),
        template,
        enabled: true,
        config: serde_json::json!({}),
        allow_friend_servers: false,
    }
}

pub fn slot(at: &str, pool: &str, block: (i64, i64)) -> Slot {
    Slot {
        at: at.into(),
        pool: Some(PoolRef::One(pool.into())),
        block: Some(Block::Range(vec![block.0, block.1])),
        ..Default::default()
    }
}

pub fn pool_kinds(kinds: &[&str]) -> Pool {
    Pool {
        kinds: kinds.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

/// A library with sitcoms, kids, crime, drama, an anime and movies.
pub fn sample_catalog(settings: &Settings) -> crate::model::Catalog {
    let mut shows = vec![];
    let mut id = 1000;
    for (t, n) in [
        ("Frasier", 60),
        ("Friends", 60),
        ("Seinfeld", 60),
        ("Cheers", 60),
        ("Scrubs", 60),
    ] {
        shows.push(raw_show(t, &["Comedy"], "TV-PG", n, 22.0, id));
        id += 1000;
    }
    for (t, n) in [
        ("Bluey", 40),
        ("SpongeBob SquarePants", 40),
        ("Phineas and Ferb", 40),
    ] {
        shows.push(raw_show(t, &["Animation", "Kids"], "TV-Y", n, 11.0, id));
        id += 1000;
    }
    shows.push(raw_show(
        "NCIS",
        &["Crime", "Drama"],
        "TV-14",
        150,
        43.0,
        id,
    ));
    id += 1000;
    shows.push(raw_show(
        "Bosch",
        &["Crime", "Drama"],
        "TV-MA",
        40,
        50.0,
        id,
    ));
    id += 1000;
    shows.push(raw_show("Gritty", &["Drama"], "TV-MA", 40, 50.0, id));
    id += 1000;
    shows.push(raw_show(
        "The Simpsons",
        &["Animation", "Comedy", "Family"],
        "TV-PG",
        120,
        22.0,
        id,
    ));
    id += 1000;
    shows.push(raw_show(
        "South Park",
        &["Animation", "Comedy"],
        "TV-MA",
        120,
        22.0,
        id,
    ));
    let movies = vec![
        raw_movie(900_001, "Funny Movie", &["Comedy"], "PG-13", 95),
        raw_movie(900_002, "Kids Movie", &["Animation", "Family"], "G", 90),
        raw_movie(900_003, "Violent Movie", &["Action"], "R", 110),
        raw_movie(900_004, "Another Comedy", &["Comedy"], "PG", 100),
    ];
    crate::model::Catalog::build(shows, movies, settings)
}
