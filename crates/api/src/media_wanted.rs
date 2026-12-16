//! Music and book Discover's rows of things to request: artists and books the server doesn't
//! have, as cards with a picture, placed among the library's own rows (like films and shows).
//! Artist pictures come from Deezer's public search (no key), book covers from Open Library.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

/// A row to request, shown after the first `after` library rows.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WantedRow {
    pub id: String,
    pub title: String,
    pub after: usize,
    pub items: Vec<WantedItem>,
}

/// An artist (`kind` "artist", `id` its MusicBrainz id) or a book (`kind` "book", `id` its Open
/// Library work) to request.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WantedItem {
    pub kind: &'static str,
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub image: Option<String>,
    /// This profile's request for it, when there is one: its status (`pending`, `approved`,
    /// `searching`, `sent`, `available`, `failed`), so the app says "Requested" instead of
    /// offering Request again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested: Option<String>,
}

/// Fills in `requested` on every card from this profile's requests. `kinds` are the request
/// kinds a card can stand for: `["artist"]` for artists, `["ebook"]`, `["audiobook"]` or both for
/// books.
pub async fn mark_requested(
    pool: &sqlx::PgPool,
    user: i64,
    profile: i64,
    kinds: &[&str],
    rows: &mut [WantedRow],
) {
    let ids: Vec<String> = rows
        .iter()
        .flat_map(|r| r.items.iter().map(|i| i.id.clone()))
        .collect();
    if ids.is_empty() {
        return;
    }
    let kinds: Vec<String> = kinds.iter().map(|k| k.to_string()).collect();
    let mine: Vec<(String, String)> = sqlx::query_as(
        "SELECT ext_id, status FROM extra_requests
          WHERE user_id = $1 AND (profile_id IS NULL OR profile_id = $2)
            AND kind = ANY($3) AND ext_id = ANY($4) AND status <> 'declined'",
    )
    .bind(user)
    .bind(profile)
    .bind(&kinds)
    .bind(&ids)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let mine: HashMap<String, String> = mine.into_iter().collect();
    for r in rows.iter_mut() {
        for i in &mut r.items {
            i.requested = mine.get(&i.id).cloned();
        }
    }
}

/// Rows placed among `library_rows` library rows: after the first, then every second one.
pub fn place(rows: Vec<(String, String, Vec<WantedItem>)>, library_rows: usize) -> Vec<WantedRow> {
    rows.into_iter()
        .filter(|r| !r.2.is_empty())
        .enumerate()
        .map(|(n, (id, title, items))| WantedRow {
            id,
            title,
            after: (1 + 2 * n).min(library_rows),
            items,
        })
        .collect()
}

/// An artist's picture by name, from Deezer, kept a week (misses too, for a day).
pub(crate) async fn artist_image(name: &str) -> Option<String> {
    type Cache = Mutex<HashMap<String, (Instant, Option<String>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = name.to_lowercase();
    if let Some((at, v)) = cache.lock().unwrap().get(&key) {
        let keep = if v.is_some() { 7 * 86_400 } else { 86_400 };
        if at.elapsed() < Duration::from_secs(keep) {
            return v.clone();
        }
    }
    let got = async {
        let res = reqwest::Client::builder()
            .user_agent("Tachyon/0.1 (https://github.com/moderniselife/Tachyon)")
            .timeout(Duration::from_secs(4))
            .build()
            .ok()?
            .get("https://api.deezer.com/search/artist")
            .query(&[("q", name), ("limit", "1")])
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        let v: Value = serde_json::from_slice(&res.bytes().await.ok()?).ok()?;
        picture_from(&v, name)
    }
    .await;
    cache
        .lock()
        .unwrap()
        .insert(key, (Instant::now(), got.clone()));
    got
}

/// Deezer's best match's picture, only when the name is the same artist's.
pub fn picture_from(v: &Value, name: &str) -> Option<String> {
    let first = v.get("data")?.as_array()?.first()?;
    let same = first.get("name").and_then(Value::as_str).is_some_and(|n| {
        tachyon_media::names::match_key(n) == tachyon_media::names::match_key(name)
    });
    if !same {
        return None;
    }
    // Deezer's stand-in for an artist without a photo has an empty hash in the path
    first
        .get("picture_xl")
        .or_else(|| first.get("picture_big"))
        .and_then(Value::as_str)
        .filter(|u| !u.contains("/artist//"))
        .map(str::to_string)
}

/// Artists as cards, their pictures looked up together.
pub async fn artist_cards(artists: &[(String, String)]) -> Vec<WantedItem> {
    let images = futures::future::join_all(artists.iter().map(|(_, n)| artist_image(n))).await;
    artists
        .iter()
        .zip(images)
        .map(|((mbid, name), image)| WantedItem {
            kind: "artist",
            id: mbid.clone(),
            title: name.clone(),
            subtitle: None,
            image,
            requested: None,
        })
        .collect()
}

/// Books from Open Library's answers (`work`, `title`, `author`, `year`, `cover`) as cards.
pub fn book_cards(books: &[Value]) -> Vec<WantedItem> {
    books
        .iter()
        .filter_map(|b| {
            let s = |k: &str| {
                b.get(k)
                    .and_then(Value::as_str)
                    .filter(|x| !x.is_empty())
                    .map(str::to_string)
            };
            let year = b.get("year").and_then(Value::as_i64).map(|y| y.to_string());
            let subtitle = [s("author"), year]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            Some(WantedItem {
                kind: "book",
                id: s("work")?,
                title: s("title")?,
                subtitle: Some(subtitle).filter(|x| !x.is_empty()),
                image: s("cover"),
                requested: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rows_sit_after_the_first_library_row_then_every_second() {
        let item = || WantedItem {
            kind: "artist",
            id: "a".into(),
            title: "A".into(),
            subtitle: None,
            image: None,
            requested: None,
        };
        let rows = place(
            vec![
                ("x".into(), "X".into(), vec![item()]),
                ("empty".into(), "E".into(), vec![]),
                ("y".into(), "Y".into(), vec![item()]),
            ],
            2,
        );
        assert_eq!(
            rows.iter()
                .map(|r| (r.id.as_str(), r.after))
                .collect::<Vec<_>>(),
            vec![("x", 1), ("y", 2)]
        );
    }

    #[test]
    fn deezer_pictures_only_for_the_same_artist() {
        let v =
            json!({"data": [{"name": "Daft Punk", "picture_xl": "https://cdn/artist/abc/1000"}]});
        assert_eq!(
            picture_from(&v, "daft punk").as_deref(),
            Some("https://cdn/artist/abc/1000")
        );
        assert_eq!(picture_from(&v, "Justice"), None);
        let blank =
            json!({"data": [{"name": "Rebstar", "picture_xl": "https://cdn/images/artist//1000"}]});
        assert_eq!(picture_from(&blank, "Rebstar"), None);
    }

    #[test]
    fn books_become_cards_with_author_and_year() {
        let c = book_cards(&[
            json!({"work": "OL1W", "title": "Dune", "author": "Frank Herbert", "year": 1965, "cover": "https://c/1.jpg"}),
            json!({"title": "No work"}),
        ]);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].subtitle.as_deref(), Some("Frank Herbert · 1965"));
        assert_eq!(c[0].image.as_deref(), Some("https://c/1.jpg"));
    }
}
