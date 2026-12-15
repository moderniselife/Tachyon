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
) -> Result<(Vec<PickRow>, Vec<Similar>), sqlx::Error> {
    let allowed: Option<Vec<i64>> = allowed.map(<[i64]>::to_vec);
    // albums a profile may see: `$2` allowed libraries (or all), `$3` one library (or all)
    const SCOPE: &str = "($2::bigint[] IS NULL OR a.library_id = ANY($2)) AND ($3::bigint IS NULL OR a.library_id = $3)
        AND EXISTS (SELECT 1 FROM music_tracks t JOIN files f ON f.id = t.file_id AND f.state = 'available' WHERE t.album_id = a.id)";
    let mut rows = vec![];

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
    Ok((rows, wanted))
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
}
