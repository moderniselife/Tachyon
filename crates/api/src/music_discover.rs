//! Music picks for a profile: what it listens to, more from those artists, the albums of artists
//! like them (ListenBrainz's similar artists), albums in the genres it plays that it hasn't tried,
//! and what's new in the library. Artists like the ones it plays that the library doesn't have
//! come back too, for music requests.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::Duration;

use serde_json::Value;
use sqlx::PgPool;
use tachyon_media::names::match_key;
use tokio::time::Instant;

const LB_SIMILAR: &str = "https://labs.api.listenbrainz.org/similar-artists/json";
const LB_ALGORITHM: &str =
    "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30";

/// Records a track starting (best effort): repeats of the same track within ten minutes count once.
pub async fn record_play(pool: &PgPool, profile: i64, file: i64) {
    let r = sqlx::query(
        "INSERT INTO music_plays (profile_id, file_id, album_id, artist_id)
         SELECT $1, t.file_id, t.album_id, t.artist_id FROM music_tracks t
          WHERE t.file_id = $2
            AND NOT EXISTS (SELECT 1 FROM music_plays p WHERE p.profile_id = $1 AND p.file_id = $2 AND p.played_at > now() - interval '10 minutes')",
    )
    .bind(profile)
    .bind(file)
    .execute(pool)
    .await;
    if let Err(e) = r {
        tracing::debug!("music play: {e}");
    }
}

/// An artist like another: MusicBrainz id and name.
pub type Similar = (String, String);

/// Artists like this one, from ListenBrainz (best match first), cached a day. Empty when
/// ListenBrainz doesn't know it or can't be reached.
pub async fn similar_artists(mbid: &str) -> Vec<Similar> {
    type Cache = std::sync::Mutex<HashMap<String, (Instant, Vec<Similar>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, v)) = cache.lock().unwrap().get(mbid) {
        if at.elapsed() < Duration::from_secs(86_400) {
            return v.clone();
        }
    }
    let got = async {
        let res = reqwest::Client::builder()
            .user_agent("Tachyon/0.1 (https://github.com/moderniselife/Tachyon)")
            .timeout(Duration::from_secs(10))
            .build()
            .ok()?
            .get(LB_SIMILAR)
            .query(&[("artist_mbids", mbid), ("algorithm", LB_ALGORITHM)])
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        let v: Value = serde_json::from_slice(&res.bytes().await.ok()?).ok()?;
        Some(similar_from(&v, mbid))
    }
    .await
    .unwrap_or_default();
    let mut c = cache.lock().unwrap();
    if c.len() > 2000 {
        c.clear();
    }
    c.insert(mbid.to_string(), (Instant::now(), got.clone()));
    got
}

/// ListenBrainz's answer (a list of artists, possibly wrapped in `data`), best score first,
/// without the artist asked about.
pub fn similar_from(v: &Value, asked: &str) -> Vec<Similar> {
    let mut items: Vec<&Value> = vec![];
    fn walk<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
        match v {
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) if o.contains_key("artist_mbid") => out.push(v),
            Value::Object(o) => {
                if let Some(d) = o.get("data") {
                    walk(d, out)
                }
            }
            _ => {}
        }
    }
    walk(v, &mut items);
    let mut scored: Vec<(f64, Similar)> = items
        .into_iter()
        .filter_map(|o| {
            let id = o.get("artist_mbid")?.as_str()?.to_string();
            let name = o.get("name")?.as_str()?.to_string();
            let score = o.get("score").and_then(Value::as_f64).unwrap_or(0.0);
            (id != asked).then_some((score, (id, name)))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen = HashSet::new();
    scored
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| seen.insert(s.0.clone()))
        .collect()
}

/// One row of picks: a title and album ids in order.
pub struct PickRow {
    pub id: String,
    pub title: String,
    pub albums: Vec<i64>,
}

/// The picks for a profile (library albums only, within `allowed` libraries and `library` if set),
/// and artists like the ones it plays that the library doesn't have.
pub async fn picks(
    pool: &PgPool,
    profile: i64,
    allowed: Option<&[i64]>,
    library: Option<i64>,
    genre: Option<&str>,
    pick: u32,
) -> Result<MusicPage, sqlx::Error> {
    let allowed: Option<Vec<i64>> = allowed.map(<[i64]>::to_vec);
    // albums a profile may see: `$2` allowed libraries (or all), `$3` one library (or all)
    const SCOPE: &str = "($2::bigint[] IS NULL OR a.library_id = ANY($2)) AND ($3::bigint IS NULL OR a.library_id = $3)
        AND EXISTS (SELECT 1 FROM music_tracks t JOIN files f ON f.id = t.file_id AND f.state = 'available' WHERE t.album_id = a.id) AND $1::bigint IS NOT NULL";
    let mut rows = vec![];
    let genre = genre
        .map(|g| g.trim().to_lowercase())
        .filter(|g| !g.is_empty());

    let total: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM music_albums a WHERE {SCOPE}"
    ))
    .bind(profile)
    .bind(&allowed)
    .bind(library)
    .fetch_one(pool)
    .await?;
    // the genre chips: the library's most common first genres
    let genres: Vec<(String, String)> = sqlx::query_as::<_, (String, i64)>(&format!(
        "SELECT split_part(lower(a.genre), ';', 1) AS g, count(*) AS n FROM music_albums a
          WHERE a.genre IS NOT NULL AND {SCOPE} GROUP BY g HAVING split_part(lower(a.genre), ';', 1) <> '' AND count(*) >= 2
          ORDER BY n DESC, g LIMIT 14"
    ))
    .bind(profile)
    .bind(&allowed)
    .bind(library)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(g, _)| (g.clone(), title_case(&g)))
    .collect();
    let hero = hero_pick(pool, &allowed, library, genre.as_deref(), pick, profile).await?;

    if let Some(g) = &genre {
        rows = genre_rows(pool, &allowed, library, g).await?;
        return Ok(MusicPage {
            rows,
            wanted: vec![],
            wanted_title: "",
            popular: vec![],
            genres,
            pick: hero,
            total,
            history: false,
        });
    }

    let recent: Vec<i64> = sqlx::query_scalar(&format!(
        "SELECT a.id FROM music_plays p JOIN music_albums a ON a.id = p.album_id
          WHERE p.profile_id = $1 AND {SCOPE}
          GROUP BY a.id ORDER BY max(p.played_at) DESC LIMIT 15"
    ))
    .bind(profile)
    .bind(&allowed)
    .bind(library)
    .fetch_all(pool)
    .await?;
    if !recent.is_empty() {
        rows.push(PickRow {
            id: "music-recent".into(),
            title: "Jump back in".into(),
            albums: recent,
        });
    }

    // the artists it plays most, recent plays counting more (a month and a half's half-life)
    let top: Vec<(i64, String, Option<String>)> = sqlx::query_as(
        "SELECT ar.id, ar.name, ar.mbid FROM music_plays p JOIN music_artists ar ON ar.id = p.artist_id
          WHERE p.profile_id = $1 AND p.played_at > now() - interval '180 days'
          GROUP BY ar.id, ar.name, ar.mbid
          ORDER BY sum(exp(-extract(epoch FROM now() - p.played_at) / 3888000.0)) DESC LIMIT 6",
    )
    .bind(profile)
    .fetch_all(pool)
    .await?;

    for (artist, name, _) in top.iter().take(2) {
        let more: Vec<i64> = sqlx::query_scalar(&format!(
            "SELECT a.id FROM music_albums a WHERE a.artist_id = $1 AND {SCOPE}
               AND NOT EXISTS (SELECT 1 FROM music_plays p WHERE p.album_id = a.id AND p.profile_id = $4 AND p.played_at > now() - interval '30 days')
             ORDER BY a.year DESC NULLS LAST, a.id LIMIT 12"
        ))
        .bind(artist)
        .bind(&allowed)
        .bind(library)
        .bind(profile)
        .fetch_all(pool)
        .await?;
        if more.len() >= 2 {
            rows.push(PickRow {
                id: format!("music-more-{artist}"),
                title: format!("More from {name}"),
                albums: more,
            });
        }
    }

    // artists like the ones it plays: their albums here, and the ones not here (to request)
    let mut wanted: Vec<Similar> = vec![];
    let have: Vec<(i64, String, Option<String>)> =
        sqlx::query_as("SELECT id, match_key, mbid FROM music_artists")
            .fetch_all(pool)
            .await?;
    let by_mbid: HashMap<&str, i64> = have
        .iter()
        .filter_map(|(id, _, m)| m.as_deref().map(|m| (m, *id)))
        .collect();
    let by_key: HashMap<&str, i64> = have.iter().map(|(id, k, _)| (k.as_str(), *id)).collect();
    let played: HashSet<i64> = top.iter().map(|t| t.0).collect();
    for (_, name, mbid) in top.iter().take(3) {
        let Some(mbid) = mbid else { continue };
        let like = similar_artists(mbid).await;
        let mut here = vec![];
        for (sm, sn) in like.iter().take(25) {
            match by_mbid
                .get(sm.as_str())
                .or_else(|| by_key.get(match_key(sn).as_str()))
            {
                Some(id) if !played.contains(id) => here.push(*id),
                Some(_) => {}
                None => {
                    if wanted.len() < 12 && !wanted.iter().any(|w| &w.0 == sm) {
                        wanted.push((sm.clone(), sn.clone()));
                    }
                }
            }
        }
        if here.is_empty() {
            continue;
        }
        let albums: Vec<i64> = sqlx::query_scalar(&format!(
            "SELECT DISTINCT ON (a.artist_id) a.id FROM music_albums a WHERE a.artist_id = ANY($1) AND {SCOPE}
             ORDER BY a.artist_id, a.year DESC NULLS LAST"
        ))
        .bind(&here)
        .bind(&allowed)
        .bind(library)
        .fetch_all(pool)
        .await?;
        // in ListenBrainz's order
        let mut albums_by_artist: HashMap<i64, i64> = HashMap::new();
        if !albums.is_empty() {
            let pairs: Vec<(i64, i64)> =
                sqlx::query_as("SELECT id, artist_id FROM music_albums WHERE id = ANY($1)")
                    .bind(&albums)
                    .fetch_all(pool)
                    .await?;
            albums_by_artist = pairs.into_iter().map(|(a, ar)| (ar, a)).collect();
        }
        let ordered: Vec<i64> = here
            .iter()
            .filter_map(|ar| albums_by_artist.get(ar).copied())
            .collect();
        if ordered.len() >= 2 {
            rows.push(PickRow {
                id: format!("music-like-{mbid}"),
                title: format!("Because you listen to {name}"),
                albums: ordered,
            });
        }
    }

    // the genres it plays, albums in them it has never played
    let fresh: Vec<i64> = sqlx::query_scalar(&format!(
        "WITH g AS (SELECT a.genre FROM music_plays p JOIN music_albums a ON a.id = p.album_id
                     WHERE p.profile_id = $1 AND a.genre IS NOT NULL GROUP BY a.genre ORDER BY count(*) DESC LIMIT 3)
         SELECT a.id FROM music_albums a WHERE a.genre IN (SELECT genre FROM g) AND {SCOPE}
           AND NOT EXISTS (SELECT 1 FROM music_plays p WHERE p.album_id = a.id AND p.profile_id = $1)
         ORDER BY md5(a.id::text || current_date::text) LIMIT 15"
    ))
    .bind(profile)
    .bind(&allowed)
    .bind(library)
    .fetch_all(pool)
    .await?;
    if fresh.len() >= 3 {
        rows.push(PickRow {
            id: "music-fresh".into(),
            title: "Something new in what you play".into(),
            albums: fresh,
        });
    }

    let added: Vec<i64> = sqlx::query_scalar(&format!(
        "SELECT a.id FROM music_albums a WHERE {SCOPE} ORDER BY a.added_at DESC, a.id DESC LIMIT 15"
    ))
    .bind(profile)
    .bind(&allowed)
    .bind(library)
    .fetch_all(pool)
    .await
    .or_else(|_| Ok::<_, sqlx::Error>(vec![]))?;
    if !added.is_empty() {
        rows.push(PickRow {
            id: "music-added".into(),
            title: "Recently added".into(),
            albums: added,
        });
    }
    let history = !top.is_empty();
    // with or without a listening history, a library has more to offer than what's newest
    let mut extra = library_rows(pool, profile, &allowed, library, &genres, history, &top).await?;
    rows.append(&mut extra);
    let mut wanted_title = "Artists you might like";
    // nothing played yet: artists like the ones the library has (the ones with most here first)
    if wanted.is_empty() {
        fill_artist_ids(pool.clone());
        let owned: Vec<String> = sqlx::query_scalar(
            "SELECT ar.mbid FROM music_artists ar JOIN music_tracks t ON t.artist_id = ar.id
              WHERE ar.mbid IS NOT NULL AND ar.match_key NOT IN ('various artists', 'music')
              GROUP BY ar.id, ar.mbid ORDER BY count(*) DESC, md5(ar.id::text || current_date::text) LIMIT 3",
        )
        .fetch_all(pool)
        .await?;
        for mbid in &owned {
            for (sm, sn) in similar_artists(mbid).await.into_iter().take(25) {
                let here = by_mbid.contains_key(sm.as_str())
                    || by_key.contains_key(match_key(&sn).as_str());
                if !here && wanted.len() < 12 && !wanted.iter().any(|w| w.0 == sm) {
                    wanted.push((sm, sn));
                }
            }
        }
        wanted_title = "Like the artists you have";
    }
    // what people are listening to this week, besides (a row of its own when there is a
    // personal one; otherwise it is the one row)
    let mut popular = popular_artists().await;
    popular.retain(|(m, n)| {
        !by_mbid.contains_key(m.as_str())
            && !by_key.contains_key(match_key(n).as_str())
            && !wanted.iter().any(|w| &w.0 == m)
    });
    popular.truncate(15);
    // nothing to go on at all: what people are listening to this week (to request)
    if wanted.is_empty() {
        wanted_title = "Popular this week";
        let mut popular = popular_artists().await;
        popular.retain(|(m, n)| {
            !by_mbid.contains_key(m.as_str()) && !by_key.contains_key(match_key(n).as_str())
        });
        popular.truncate(12);
        wanted = popular;
    }
    if wanted_title == "Popular this week" {
        popular.clear();
    }
    Ok(MusicPage {
        rows,
        wanted,
        wanted_title,
        popular,
        genres,
        pick: hero,
        total,
        history,
    })
}

/// Looks up the MusicBrainz id of the library's artists that have none (their files carried
/// no tag), by name, so "artists like yours" has something to go on. In the background, one
/// lookup at a time at MusicBrainz's pace, each artist tried once per run of the server.
fn fill_artist_ids(pool: sqlx::PgPool) {
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static TRIED: OnceLock<std::sync::Mutex<HashSet<i64>>> = OnceLock::new();
    if RUNNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async move {
        let tried = TRIED.get_or_init(Default::default);
        let todo: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, name FROM music_artists
              WHERE mbid IS NULL AND match_key NOT IN ('various artists', 'music', 'unknown artist')
              ORDER BY id LIMIT 200",
        )
        .fetch_all(&pool)
        .await
        .unwrap_or_default();
        for (id, name) in todo {
            if !tried.lock().unwrap().insert(id) {
                continue;
            }
            let q = format!("artist:\"{}\"", name.replace('"', ""));
            let Ok(v) =
                crate::music_requests::mb("/artist", &[("query", q.as_str()), ("limit", "3")])
                    .await
            else {
                continue;
            };
            if let Some(mbid) = artist_id_from(&v, &name) {
                let _ = sqlx::query(
                    "UPDATE music_artists SET mbid = $2 WHERE id = $1 AND mbid IS NULL",
                )
                .bind(id)
                .bind(mbid)
                .execute(&pool)
                .await;
            }
        }
        RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
    });
}

/// The MusicBrainz artist a search found for `name`: a confident match with the same name
/// (ignoring case, accents and punctuation), never a guess.
pub fn artist_id_from(v: &Value, name: &str) -> Option<String> {
    let want = match_key(name);
    v.get("artists")?
        .as_array()?
        .iter()
        .filter(|a| a.get("score").and_then(Value::as_i64).unwrap_or(0) >= 90)
        .find(|a| {
            a.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| match_key(n) == want)
        })
        .and_then(|a| a.get("id")?.as_str().map(str::to_string))
}

/// What `picks` found.
pub struct MusicPage {
    pub rows: Vec<PickRow>,
    /// Artists to request, and what the row is called.
    pub wanted: Vec<Similar>,
    pub wanted_title: &'static str,
    /// Popular artists to request besides the personal ones (empty when `wanted` is already that).
    pub popular: Vec<Similar>,
    /// Genre chips: (key, name).
    pub genres: Vec<(String, String)>,
    /// The hero album and why it's there.
    pub pick: Option<(i64, String)>,
    /// Albums this profile can see.
    pub total: i64,
    /// Whether the profile has listened to anything lately.
    pub history: bool,
}

const SCOPE_Q: &str = "($2::bigint[] IS NULL OR a.library_id = ANY($2)) AND ($3::bigint IS NULL OR a.library_id = $3)
        AND EXISTS (SELECT 1 FROM music_tracks t JOIN files f ON f.id = t.file_id AND f.state = 'available' WHERE t.album_id = a.id) AND $1::bigint IS NOT NULL";

fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or_else(String::new, |f| {
                f.to_uppercase().collect::<String>() + c.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Tonight's album: a recent one with art first, then anything with art; `pick` walks to the next.
async fn hero_pick(
    pool: &PgPool,
    allowed: &Option<Vec<i64>>,
    library: Option<i64>,
    genre: Option<&str>,
    pick: u32,
    profile: i64,
) -> Result<Option<(i64, String)>, sqlx::Error> {
    let row: Option<(i64, bool, bool)> = sqlx::query_as(&format!(
        "SELECT a.id, a.added_at > now() - interval '30 days',
                EXISTS (SELECT 1 FROM music_plays p WHERE p.album_id = a.id AND p.profile_id = $1)
           FROM music_albums a
          WHERE a.art_key IS NOT NULL AND {SCOPE_Q}
            AND ($4::text IS NULL OR lower(a.genre) LIKE $4 || '%')
          ORDER BY (a.added_at > now() - interval '30 days') DESC, md5(a.id::text || current_date::text || $5::text)
          LIMIT 1"
    ))
    .bind(profile)
    .bind(allowed)
    .bind(library)
    .bind(genre)
    .bind(pick.to_string())
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(id, fresh, played)| {
        let why = if fresh {
            "New here"
        } else if played {
            "Back for another listen"
        } else {
            "From your library"
        };
        (id, why.to_string())
    }))
}

/// The rows for one genre chip.
async fn genre_rows(
    pool: &PgPool,
    allowed: &Option<Vec<i64>>,
    library: Option<i64>,
    genre: &str,
) -> Result<Vec<PickRow>, sqlx::Error> {
    let name = title_case(genre);
    let mut rows = vec![];
    let newest: Vec<i64> = sqlx::query_scalar(&format!(
        "SELECT a.id FROM music_albums a WHERE lower(a.genre) LIKE $4 || '%' AND {SCOPE_Q} ORDER BY a.added_at DESC, a.id DESC LIMIT 15"
    ))
    .bind(0i64)
    .bind(allowed)
    .bind(library)
    .bind(genre)
    .fetch_all(pool)
    .await?;
    if !newest.is_empty() {
        rows.push(PickRow {
            id: format!("music-genre-new-{genre}"),
            title: format!("New in {name}"),
            albums: newest,
        });
    }
    let shuffled: Vec<i64> = sqlx::query_scalar(&format!(
        "SELECT a.id FROM music_albums a WHERE lower(a.genre) LIKE $4 || '%' AND {SCOPE_Q}
          ORDER BY md5(a.id::text || current_date::text) LIMIT 30"
    ))
    .bind(0i64)
    .bind(allowed)
    .bind(library)
    .bind(genre)
    .fetch_all(pool)
    .await?;
    if shuffled.len() > 3 {
        rows.push(PickRow {
            id: format!("music-genre-{genre}"),
            title: format!("All of {name}"),
            albums: shuffled,
        });
    }
    Ok(rows)
}

/// Rows that need no history: a few genres, decades, a rediscover row, and deep dives into the
/// biggest artists when nothing has been played yet.
async fn library_rows(
    pool: &PgPool,
    profile: i64,
    allowed: &Option<Vec<i64>>,
    library: Option<i64>,
    genres: &[(String, String)],
    history: bool,
    top: &[(i64, String, Option<String>)],
) -> Result<Vec<PickRow>, sqlx::Error> {
    let mut rows = vec![];
    // a few genres, a different handful each day
    let mut chosen: Vec<&(String, String)> = genres.iter().collect();
    let day: i64 = sqlx::query_scalar("SELECT (current_date - date '2000-01-01')::bigint")
        .fetch_one(pool)
        .await?;
    if !chosen.is_empty() {
        let n = chosen.len();
        chosen.rotate_left((day as usize) % n);
    }
    for (key, name) in chosen.into_iter().take(3) {
        let ids: Vec<i64> = sqlx::query_scalar(&format!(
            "SELECT a.id FROM music_albums a WHERE lower(a.genre) LIKE $4 || '%' AND {SCOPE_Q}
             ORDER BY md5(a.id::text || current_date::text) LIMIT 15"
        ))
        .bind(profile)
        .bind(allowed)
        .bind(library)
        .bind(key)
        .fetch_all(pool)
        .await?;
        if ids.len() >= 4 {
            rows.push(PickRow {
                id: format!("music-genre-{key}"),
                title: format!("Some {name}"),
                albums: ids,
            });
        }
    }
    // decades with enough albums, two a day
    let decades: Vec<i32> = sqlx::query_scalar(&format!(
        "SELECT d FROM (SELECT (a.year / 10 * 10)::int AS d FROM music_albums a
                         WHERE a.year IS NOT NULL AND a.year >= 1900 AND {SCOPE_Q}
                         GROUP BY 1 HAVING count(*) >= 6) x
          ORDER BY md5(d::text || current_date::text) LIMIT 2"
    ))
    .bind(profile)
    .bind(allowed)
    .bind(library)
    .fetch_all(pool)
    .await?;
    for d in decades {
        let ids: Vec<i64> = sqlx::query_scalar(&format!(
            "SELECT a.id FROM music_albums a WHERE a.year >= $4 AND a.year < $4 + 10 AND {SCOPE_Q}
             ORDER BY md5(a.id::text || current_date::text) LIMIT 15"
        ))
        .bind(profile)
        .bind(allowed)
        .bind(library)
        .bind(d)
        .fetch_all(pool)
        .await?;
        rows.push(PickRow {
            id: format!("music-decade-{d}"),
            title: format!("From the {d}s"),
            albums: ids,
        });
    }
    if history {
        // albums it hasn't played for a while
        let old: Vec<i64> = sqlx::query_scalar(&format!(
            "SELECT a.id FROM music_albums a
              WHERE {SCOPE_Q}
                AND EXISTS (SELECT 1 FROM music_plays p WHERE p.album_id = a.id AND p.profile_id = $1)
                AND NOT EXISTS (SELECT 1 FROM music_plays p WHERE p.album_id = a.id AND p.profile_id = $1 AND p.played_at > now() - interval '90 days')
              ORDER BY md5(a.id::text || current_date::text) LIMIT 15"
        ))
        .bind(profile)
        .bind(allowed)
        .bind(library)
        .fetch_all(pool)
        .await?;
        if old.len() >= 3 {
            rows.push(PickRow {
                id: "music-rediscover".into(),
                title: "Worth another listen".into(),
                albums: old,
            });
        }
    } else {
        // no history: the library's biggest artists, a few albums each
        let _ = top;
        let big: Vec<(i64, String)> = sqlx::query_as(&format!(
            "SELECT ar.id, ar.name FROM music_albums a JOIN music_artists ar ON ar.id = a.artist_id
              WHERE {SCOPE_Q} AND lower(ar.name) NOT IN ('unknown artist', 'various artists', 'music')
              GROUP BY ar.id, ar.name HAVING count(*) >= 3
              ORDER BY count(*) DESC, md5(ar.id::text || current_date::text) LIMIT 2"
        ))
        .bind(profile)
        .bind(allowed)
        .bind(library)
        .fetch_all(pool)
        .await?;
        for (id, name) in big {
            let ids: Vec<i64> = sqlx::query_scalar(&format!(
                "SELECT a.id FROM music_albums a WHERE a.artist_id = $4 AND {SCOPE_Q} ORDER BY a.year NULLS LAST, a.id LIMIT 15"
            ))
            .bind(profile)
            .bind(allowed)
            .bind(library)
            .bind(id)
            .fetch_all(pool)
            .await?;
            rows.push(PickRow {
                id: format!("music-artist-{id}"),
                title: format!("Deep in {name}"),
                albums: ids,
            });
        }
    }
    Ok(rows)
}

/// What ListenBrainz listeners played most this week: MusicBrainz id and name. Cached a day;
/// empty when it can't be reached in a few seconds.
pub async fn popular_artists() -> Vec<Similar> {
    type Cache = std::sync::Mutex<Option<(Instant, Vec<Similar>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, v)) = cache.lock().unwrap().as_ref() {
        if at.elapsed() < Duration::from_secs(86_400) {
            return v.clone();
        }
    }
    let got = async {
        let res = reqwest::Client::builder()
            .user_agent("Tachyon/0.1 (https://github.com/moderniselife/Tachyon)")
            .timeout(Duration::from_secs(4))
            .build()
            .ok()?
            .get("https://api.listenbrainz.org/1/stats/sitewide/artists")
            .query(&[("range", "week"), ("count", "50")])
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        let v: Value = serde_json::from_slice(&res.bytes().await.ok()?).ok()?;
        Some(popular_from(&v))
    }
    .await
    .unwrap_or_default();
    // a failure (or an answer that reads as nothing) is tried again in ten minutes, not a day
    let at = if got.is_empty() {
        Instant::now() - Duration::from_secs(86_400 - 600)
    } else {
        Instant::now()
    };
    *cache.lock().unwrap() = Some((at, got.clone()));
    got
}

/// ListenBrainz's sitewide artist stats: `payload.artists[].{artist_name, artist_mbid}`.
pub fn popular_from(v: &Value) -> Vec<Similar> {
    let Some(list) = v.pointer("/payload/artists").and_then(Value::as_array) else {
        return vec![];
    };
    list.iter()
        .filter_map(|a| {
            let name = a.get("artist_name")?.as_str()?.to_string();
            // `artist_mbid` now; `artist_mbids` (a list) before
            let mbid = a
                .get("artist_mbid")
                .and_then(Value::as_str)
                .or_else(|| a.get("artist_mbids")?.as_array()?.first()?.as_str())?;
            Some((mbid.to_string(), name))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn listenbrainz_answers_read_in_either_shape() {
        let flat = json!([
            {"artist_mbid": "b", "name": "Thom Yorke", "score": 80},
            {"artist_mbid": "a", "name": "Radiohead", "score": 100},
            {"artist_mbid": "c", "name": "Portishead", "score": 95}
        ]);
        assert_eq!(
            similar_from(&flat, "a"),
            vec![
                ("c".to_string(), "Portishead".to_string()),
                ("b".to_string(), "Thom Yorke".to_string())
            ]
        );
        let wrapped = json!([{"type": "dataset", "data": [{"artist_mbid": "c", "name": "Portishead", "score": 1}]}]);
        assert_eq!(similar_from(&wrapped, "a").len(), 1);
        assert!(similar_from(&json!({"error": "x"}), "a").is_empty());
    }

    #[test]
    fn artist_ids_come_only_from_confident_same_name_matches() {
        let v = json!({"artists": [
            {"id": "x", "name": "Fatboy Slim Tribute", "score": 100},
            {"id": "y", "name": "Fatboy Slim", "score": 98},
        ]});
        assert_eq!(artist_id_from(&v, "fatboy slim"), Some("y".into()));
        let weak = json!({"artists": [{"id": "z", "name": "Rebstar", "score": 70}]});
        assert_eq!(artist_id_from(&weak, "Rebstar"), None);
        assert_eq!(artist_id_from(&json!({}), "Rebstar"), None);
    }

    #[test]
    fn popular_artists_read_from_sitewide_stats() {
        let v = json!({"payload": {"artists": [
            {"artist_name": "Radiohead", "artist_mbids": ["a"], "listen_count": 9},
            {"artist_name": "No id", "artist_mbids": []}
        ]}});
        assert_eq!(
            popular_from(&v),
            vec![("a".to_string(), "Radiohead".to_string())]
        );
        // today's shape: one `artist_mbid`, sometimes null
        let now = json!({"payload": {"artists": [
            {"artist_mbid": "b", "artist_name": "BTS", "listen_count": 9},
            {"artist_mbid": null, "artist_name": "Two, Artists"}
        ]}});
        assert_eq!(
            popular_from(&now),
            vec![("b".to_string(), "BTS".to_string())]
        );
        assert!(popular_from(&json!({})).is_empty());
    }
}
