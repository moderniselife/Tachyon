//! New & Hot's "For you": what's coming this week for this profile, the country's Top 10 for a
//! category, what everyone on this server is watching and what just arrived. One request
//! (`GET /new-hot`), with a category chip (All, Shows, Movies or a genre) that filters all of it.
//! The Top 10 and Requested tabs keep their own routes (`/charts`, `/requests`).

use std::collections::{HashMap, HashSet};

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{Datelike, Duration as Days, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::categories::{self, Facet, Mood};
use crate::charts::{self, ChartItem};
use crate::discover::{self, genre_bits, genre_index};
use crate::discover_wanted;
use crate::dto::TitleCard;
use crate::{ApiError, ApiState, Authed};

/// The genre chips New & Hot offers after All, Shows and Movies, in this order, when there is
/// something for them.
const CHIPS: [(&str, &str); 10] = [
    ("crime", "Crime"),
    ("comedy", "Comedy"),
    ("anime", "Anime"),
    ("reality", "Reality"),
    ("documentary", "Documentaries"),
    ("family", "Kids"),
    ("drama", "Drama"),
    ("scifi", "Sci-fi"),
    ("action", "Action"),
    ("thriller", "Thrillers"),
];

/// A chip as a test on (is a show, genre bits, made in Japan).
fn chip_ok(chip: &str, show: bool, genres: u32, japanese: bool) -> bool {
    match chip {
        "" | "all" => true,
        "shows" => show,
        "movies" => !show,
        "anime" => japanese && genre_index("animation").is_some_and(|g| genres & (1 << g) != 0),
        g => genre_index(g).is_some_and(|g| genres & (1 << g) != 0),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chip {
    pub id: String,
    pub name: String,
}

/// Something coming this week (or month).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Coming {
    /// YYYY-MM-DD.
    pub date: String,
    pub title: String,
    /// Why it's here: "You watched season 1", "Arrives on its own: you asked for it".
    pub reason: String,
    /// "Gritty · Crime · British".
    pub tags: String,
    pub backdrop: Option<String>,
    /// Library title, when it's here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_id: Option<String>,
    pub media_type: String,
    pub tmdb_id: Option<i64>,
    /// `remind` (put it on My List), `listed` (it is), `request`, `requested` or `none`.
    pub action: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopEntry {
    pub rank: usize,
    pub item: ChartItem,
    /// `library`, `requested` or `none`.
    pub status: String,
    /// "Series · Season 2" or "Film · 2024".
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Top {
    pub title: String,
    pub subtitle: String,
    pub items: Vec<TopEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Watching {
    pub card: TitleCard,
    pub people: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Arrived {
    pub card: TitleCard,
    /// "New" or "New episodes".
    pub tag: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewHot {
    pub region: String,
    pub region_name: String,
    pub chips: Vec<Chip>,
    pub chip: String,
    pub coming: Vec<Coming>,
    /// What the coming list is: "Coming this week", or "Coming up for you" when this week has
    /// little (it then looks a month ahead), or "Coming soon" (60 days).
    pub coming_title: String,
    pub coming_subtitle: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top: Option<Top>,
    pub watching: Vec<Watching>,
    pub arrived: Vec<Arrived>,
}

#[derive(Deserialize, Default)]
struct NewHotQuery {
    region: Option<String>,
    chip: Option<String>,
    /// How far ahead "coming" looks: 7 (For you) or up to 60 (Coming soon).
    days: Option<i64>,
}

/// "Gritty · Crime · British": a mood, up to two genres and where it's from.
fn tags_of(f: &Facet) -> String {
    let mut parts: Vec<String> = vec![];
    for (m, name) in [
        (Mood::Gritty, "Gritty"),
        (Mood::MindBending, "Mind-bending"),
        (Mood::EdgeOfSeat, "Edge of your seat"),
        (Mood::Witty, "Witty"),
        (Mood::FeelGood, "Feel-good"),
        (Mood::Dark, "Dark"),
        (Mood::Heartfelt, "Heartfelt"),
    ] {
        if f.mood(m) {
            parts.push(name.into());
            break;
        }
    }
    for (i, (_, name, _)) in discover::GENRES.iter().enumerate() {
        if parts.len() >= 3 {
            break;
        }
        if f.genres & (1 << i) != 0 {
            parts.push((*name).into());
        }
    }
    let from = match f.origin.as_deref() {
        Some("GB") => Some("British"),
        Some("KR") => Some("Korean"),
        Some("AU") => Some("Australian"),
        Some("JP") => Some("Japanese"),
        Some("ES") => Some("Spanish"),
        Some("FR") => Some("French"),
        _ => None,
    };
    if let Some(from) = from {
        parts.push(from.into());
    }
    parts.join(" \u{00B7} ")
}

/// Genre bits and Japan for a chart item: from the library when it's here, else TMDB.
async fn chart_genres(state: &ApiState, it: &ChartItem, idx: &categories::Index) -> (u32, bool) {
    if let Some(f) = it
        .title_id
        .as_deref()
        .and_then(|t| t.parse().ok())
        .and_then(|id| idx.get(id))
    {
        return (f.genres, f.origin.as_deref() == Some("JP"));
    }
    let path = format!(
        "/{}/{}",
        if it.media_type == "tv" { "tv" } else { "movie" },
        it.tmdb_id
    );
    let Some(v) = discover_wanted::tmdb_get(state, &path, &[]).await else {
        return (0, false);
    };
    let names: Vec<String> = v
        .get("genres")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|g| g.get("name").and_then(Value::as_str).map(str::to_string))
        .collect();
    let jp = v
        .get("origin_country")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|c| c == "JP"))
        || v.get("original_language").and_then(Value::as_str) == Some("ja");
    (genre_bits(&names), jp)
}

/// The country's Top 10 for a chip, from a service's own Top 10 (Netflix's weekly lists, or a
/// daily Top 10), never from TMDB's "popular" lists: those aren't rankings, and mixing them in
/// made a title "#1" that was #1 nowhere. Ranks are the chart's own, so #1 here is the same #1
/// as on Home and in the Top 10 tab. All and Shows take the service's shows list, Movies its
/// films list, and a genre takes the titles of that genre from both, in their own rank order.
async fn top_for(
    state: &ApiState,
    charts: &[charts::Chart],
    region: &str,
    chip: &str,
    chip_name: &str,
    idx: &categories::Index,
) -> Option<Top> {
    let real = |kind: &str| -> Vec<&charts::Chart> {
        let first = charts
            .iter()
            .find(|c| c.kind == kind && !c.items.is_empty())
            .map(|c| c.service.clone());
        charts
            .iter()
            .filter(|c| c.kind == kind && !c.items.is_empty() && Some(c.service.clone()) == first)
            .collect()
    };
    let mut lists = real("official");
    if lists.is_empty() {
        lists = real("top10");
    }
    let shows_list = lists.iter().find(|c| c.id.ends_with("-shows")).copied();
    let films_list = lists.iter().find(|c| c.id.ends_with("-films")).copied();
    let any = *lists.first()?;
    let service = service_name(&any.name, any.service.as_deref().unwrap_or_default());
    let country = charts::country_label(region);
    let picked: Vec<(ChartItem, bool)> = match chip {
        "" | "all" | "shows" => shows_list
            .or(films_list)?
            .items
            .iter()
            .map(|i| (i.clone(), false))
            .collect(),
        "movies" => films_list?
            .items
            .iter()
            .map(|i| (i.clone(), false))
            .collect(),
        _ => {
            // both lists, in rank order (a show before a film of the same rank)
            let mut both: Vec<ChartItem> =
                lists.iter().flat_map(|c| c.items.iter().cloned()).collect();
            both.sort_by(|a, b| {
                a.rank
                    .cmp(&b.rank)
                    .then((b.media_type == "tv").cmp(&(a.media_type == "tv")))
            });
            let mut genres: Vec<(u32, bool)> = Vec::with_capacity(both.len());
            for chunk in both.chunks(8) {
                genres.extend(
                    futures::future::join_all(chunk.iter().map(|it| chart_genres(state, it, idx)))
                        .await,
                );
            }
            both.into_iter()
                .zip(genres)
                .filter(|(it, (g, jp))| chip_ok(chip, it.media_type == "tv", *g, *jp))
                .map(|(it, _)| (it, true))
                .collect()
        }
    };
    let items: Vec<TopEntry> = picked
        .into_iter()
        .take(10)
        .map(|(it, mixed)| {
            let status = if it.title_id.is_some() {
                "library"
            } else if it.requested.is_some() || it.wanted {
                "requested"
            } else {
                "none"
            };
            let kind = if it.media_type == "tv" {
                match &it.season {
                    Some(s) => format!("Series \u{00B7} {}", s.rsplit(": ").next().unwrap_or(s)),
                    None => "Series".into(),
                }
            } else {
                match it.year {
                    Some(y) => format!("Film \u{00B7} {y}"),
                    None => "Film".into(),
                }
            };
            // in a genre's list, say which Top 10 the number comes from
            let detail = if mixed {
                let list = if it.media_type == "tv" {
                    "shows"
                } else {
                    "films"
                };
                format!("#{} in {list} \u{00B7} {kind}", it.rank)
            } else {
                kind
            };
            TopEntry {
                rank: it.rank,
                item: it,
                status: status.into(),
                detail,
            }
        })
        .collect();
    let enough = if matches!(chip, "" | "all" | "shows" | "movies") {
        3
    } else {
        2
    };
    if items.len() < enough {
        return None;
    }
    let title = match chip {
        "" | "all" | "shows" if shows_list.is_some() => {
            format!("Top 10 shows on {service} in {country}")
        }
        "" | "all" | "shows" | "movies" => format!("Top 10 films on {service} in {country}"),
        "anime" => format!("Anime in {service}'s Top 10 in {country}"),
        _ => format!("{} in {service}'s Top 10 in {country}", chip_name),
    };
    let subtitle = match (any.kind.as_str(), &any.week) {
        ("official", Some(w)) => format!("{service}'s own Top 10, week of {}", short_day(w)),
        ("official", None) => format!("{service}'s own Top 10 this week"),
        _ => format!("{service}'s Top 10 today"),
    };
    Some(Top {
        title,
        subtitle,
        items,
    })
}

/// "13 Dec" for 2026-12-13.
fn short_day(date: &str) -> String {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| d.format("%-d %b").to_string())
        .unwrap_or_else(|_| date.to_string())
}

async fn new_hot(
    State(state): State<ApiState>,
    a: Authed,
    headers: axum::http::HeaderMap,
    Query(nq): Query<NewHotQuery>,
) -> Result<Json<NewHot>, ApiError> {
    let q = state.qa(&a).await?;
    let pool = q.pool;
    let u = discover::universe(pool).await?;
    let idx = categories::index(pool, &u).await?;
    let allowed = discover::allowed_fn(&q);
    let ok = |id: i64| u.get(id).is_some_and(&allowed);
    let chip = nq.chip.unwrap_or_default().to_lowercase();
    let days = nq.days.unwrap_or(7).clamp(1, 60);
    let today = Utc::now().date_naive();
    // For you looks a month ahead, and keeps to this week when this week has enough to show
    let until = today + Days::days(if days <= 7 { 30 } else { days });
    let facet_ok = |id: i64| {
        ok(id)
            && idx.get(id).is_some_and(|f| {
                chip_ok(&chip, f.show, f.genres, f.origin.as_deref() == Some("JP"))
            })
    };
    let sig = discover::signals(pool, a.profile).await?;
    let (movies_ok, series_ok) = crate::requests::requestable_kinds(&state, &a).await?;

    // -- coming: new episodes of shows this profile watches
    let mut coming: Vec<Coming> = vec![];
    let shows: Vec<(i64, String, String, Option<i32>, bool)> = sqlx::query_as(
        "SELECT s.id, s.name, s.metadata->>'nextAirDate',
                (SELECT max(se.season_number) FROM watch_state w
                   JOIN titles e ON e.id = w.title_id JOIN titles se ON se.id = e.parent_id
                  WHERE w.profile_id = $1 AND se.parent_id = s.id AND (w.played OR w.position_ms > 0)),
                EXISTS (SELECT 1 FROM user_watchlist l WHERE l.profile_id = $1 AND l.title_id = s.id)
           FROM titles s
          WHERE s.kind = 'show' AND s.metadata->>'nextAirDate' >= $2 AND s.metadata->>'nextAirDate' <= $3",
    )
    .bind(a.profile.0)
    .bind(today.to_string())
    .bind(until.to_string())
    .fetch_all(pool)
    .await?;
    let show_ids: Vec<i64> = shows
        .iter()
        .filter(|s| s.3.is_some() && facet_ok(s.0))
        .map(|s| s.0)
        .collect();
    let show_cards: HashMap<String, TitleCard> = q
        .title_cards(&show_ids, a.profile)
        .await?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
    for (id, name, date, season, listed) in shows {
        let (Some(season), Some(card)) = (season, show_cards.get(&id.to_string())) else {
            continue;
        };
        coming.push(Coming {
            date,
            title: name,
            reason: format!("You watched season {season}"),
            tags: idx.get(id).map(tags_of).unwrap_or_default(),
            backdrop: card.art.backdrop.clone().or_else(|| card.art.thumb.clone()),
            title_id: Some(id.to_string()),
            media_type: "tv".into(),
            tmdb_id: None,
            action: if listed { "listed" } else { "remind" }.into(),
        });
    }

    // -- coming: what it asked for, arriving on its own
    let asked: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT media_type, tmdb_id, title FROM media_requests
          WHERE user_id = $1 AND status IN ('pending', 'approved', 'searching', 'sent')
          ORDER BY created_at DESC LIMIT 12",
    )
    .bind(a.user)
    .fetch_all(pool)
    .await?;
    let mut asked_keys: HashSet<(bool, i64)> = HashSet::new();
    if state.enricher.is_some() {
        for (mt, tmdb, title) in &asked {
            let tv = mt == "tv";
            asked_keys.insert((tv, *tmdb));
            let path = format!("/{}/{tmdb}", if tv { "tv" } else { "movie" });
            let Some(v) = discover_wanted::tmdb_get(&state, &path, &[]).await else {
                continue;
            };
            let date = if tv {
                v.pointer("/next_episode_to_air/air_date")
                    .and_then(Value::as_str)
            } else {
                v.get("release_date").and_then(Value::as_str)
            };
            let Some(date) = date
                .filter(|d| *d >= today.to_string().as_str() && *d <= until.to_string().as_str())
            else {
                continue;
            };
            let names: Vec<String> = v
                .get("genres")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|g| g.get("name").and_then(Value::as_str).map(str::to_string))
                .collect();
            if !chip_ok(&chip, tv, genre_bits(&names), false) {
                continue;
            }
            let backdrop = v
                .get("backdrop_path")
                .and_then(Value::as_str)
                .and_then(|p| {
                    state
                        .enricher
                        .as_deref()
                        .map(|e| e.tmdb().image_url("w780", p))
                });
            coming.push(Coming {
                date: date.into(),
                title: title.clone(),
                reason: "Arrives on its own: you asked for it".into(),
                tags: names
                    .iter()
                    .take(2)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" \u{00B7} "),
                backdrop,
                title_id: None,
                media_type: mt.clone(),
                tmdb_id: Some(*tmdb),
                action: "requested".into(),
            });
        }
    }

    // -- coming: films out soon like ones it finished
    if state.enricher.is_some() && movies_ok && chip != "shows" {
        let finished: Vec<(i64, u32)> = sig
            .seeds
            .iter()
            .filter(|s| s.1 > 0.0)
            .filter_map(|s| u.get(s.0).filter(|it| !it.show).map(|it| (s.0, it.genres)))
            .take(12)
            .collect();
        let names: HashMap<i64, String> =
            sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM titles WHERE id = ANY($1)")
                .bind(finished.iter().map(|f| f.0).collect::<Vec<_>>())
                .fetch_all(pool)
                .await?
                .into_iter()
                .collect();
        let (_, region) = charts::for_region(&state, &a, &headers, nq.region.clone()).await?;
        if let Some(v) =
            discover_wanted::tmdb_get(&state, "/movie/upcoming", &[("region", region.as_str())])
                .await
        {
            for r in v
                .get("results")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(id) = r.get("id").and_then(Value::as_i64) else {
                    continue;
                };
                let Some(date) = r.get("release_date").and_then(Value::as_str) else {
                    continue;
                };
                if date < today.to_string().as_str()
                    || date > until.to_string().as_str()
                    || u.has_tmdb(false, id)
                {
                    continue;
                }
                let ids: Vec<u32> = r
                    .get("genre_ids")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|g| g.as_u64().map(|g| g as u32))
                    .collect();
                let bits = tmdb_movie_genre_bits(&ids);
                if !chip_ok(&chip, false, bits, false) {
                    continue;
                }
                // like something it finished: a shared genre
                let Some(like) = finished
                    .iter()
                    .find(|f| f.1 & bits != 0)
                    .and_then(|f| names.get(&f.0))
                else {
                    continue;
                };
                let title = r.get("title").and_then(Value::as_str).unwrap_or_default();
                let backdrop = r
                    .get("backdrop_path")
                    .and_then(Value::as_str)
                    .and_then(|p| {
                        state
                            .enricher
                            .as_deref()
                            .map(|e| e.tmdb().image_url("w780", p))
                    });
                let requested = asked_keys.contains(&(false, id));
                coming.push(Coming {
                    date: date.into(),
                    title: title.into(),
                    reason: format!("Like {like}, which you finished"),
                    tags: genre_names(bits, 2).join(" \u{00B7} "),
                    backdrop,
                    title_id: None,
                    media_type: "movie".into(),
                    tmdb_id: Some(id),
                    action: if requested { "requested" } else { "request" }.into(),
                });
            }
        }
    }
    if !series_ok && !movies_ok {
        for c in coming.iter_mut().filter(|c| c.action == "request") {
            c.action = "none".into();
        }
    }
    coming.sort_by(|a, b| a.date.cmp(&b.date).then(a.title.cmp(&b.title)));
    coming.dedup_by(|a, b| a.title == b.title && a.date == b.date);
    let (coming_title, coming_subtitle) = if days > 7 {
        coming.truncate(30);
        (
            "Coming soon",
            "The next two months: new seasons of shows you watch, what you asked for, and films like the ones you finish",
        )
    } else {
        let week = (today + Days::days(7)).to_string();
        if coming.iter().filter(|c| c.date <= week).count() >= 3 {
            coming.retain(|c| c.date <= week);
            coming.truncate(8);
            (
                "Coming this week",
                "New seasons of shows you watch, and films like the ones you finish",
            )
        } else {
            coming.truncate(6);
            (
                "Coming up for you",
                "The next new seasons of shows you watch, and films like the ones you finish",
            )
        }
    };

    // -- the country's Top 10 for this chip
    let (charts, region) = charts::for_region(&state, &a, &headers, nq.region).await?;
    let chips: Vec<Chip> = [("all", "All"), ("shows", "Shows"), ("movies", "Movies")]
        .into_iter()
        .chain(CHIPS)
        .map(|(id, name)| Chip {
            id: id.into(),
            name: name.into(),
        })
        .collect();
    let chip_name = chips
        .iter()
        .find(|c| c.id == chip)
        .map(|c| c.name.clone())
        .unwrap_or_default();
    let top = if charts.iter().any(|c| !c.items.is_empty()) {
        top_for(&state, &charts, &region, &chip, &chip_name, &idx).await
    } else {
        None
    };

    // -- what everyone here is watching this week
    let watched: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT COALESCE(sh.id, t.id), count(DISTINCT w.profile_id)
           FROM watch_state w JOIN titles t ON t.id = w.title_id
           LEFT JOIN titles se ON se.id = t.parent_id AND t.kind = 'episode'
           LEFT JOIN titles sh ON sh.id = se.parent_id
          WHERE w.updated_at > now() - interval '7 days' AND (w.played OR w.position_ms > 60000)
          GROUP BY 1 HAVING count(DISTINCT w.profile_id) >= 2
          ORDER BY 2 DESC, 1 DESC LIMIT 40",
    )
    .fetch_all(pool)
    .await?;
    let watched: Vec<(i64, i64)> = watched
        .into_iter()
        .filter(|w| facet_ok(w.0))
        .take(15)
        .collect();
    let cards: HashMap<String, TitleCard> = q
        .title_cards(&watched.iter().map(|w| w.0).collect::<Vec<_>>(), a.profile)
        .await?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
    let watching: Vec<Watching> = watched
        .iter()
        .filter_map(|(id, n)| {
            cards.get(&id.to_string()).map(|c| Watching {
                card: c.clone(),
                people: *n,
            })
        })
        .collect();

    // -- just arrived: new titles, and shows with new episodes, this week
    let mut fresh: Vec<(i64, f32, &str)> = idx
        .facets
        .iter()
        .filter(|f| f.added_days < 7.0 && facet_ok(f.id))
        .map(|f| (f.id, f.added_days, "New"))
        .collect();
    let new_eps: Vec<(i64, f64)> = sqlx::query_as(
        "SELECT se.parent_id, EXTRACT(EPOCH FROM now() - max(e.added_at))::float8 / 86400
           FROM titles e JOIN titles se ON se.id = e.parent_id AND se.kind = 'season'
          WHERE e.kind = 'episode' AND e.added_at > now() - interval '7 days'
          GROUP BY se.parent_id",
    )
    .fetch_all(pool)
    .await?;
    for (show, ago) in new_eps {
        if facet_ok(show) && idx.get(show).is_some_and(|f| f.added_days >= 7.0) {
            fresh.push((show, ago as f32, "New episodes"));
        }
    }
    fresh.sort_by(|a, b| a.1.total_cmp(&b.1));
    fresh.truncate(20);
    let cards: HashMap<String, TitleCard> = q
        .title_cards(&fresh.iter().map(|f| f.0).collect::<Vec<_>>(), a.profile)
        .await?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
    let arrived: Vec<Arrived> = fresh
        .iter()
        .filter_map(|(id, _, tag)| {
            cards.get(&id.to_string()).map(|c| Arrived {
                card: c.clone(),
                tag: (*tag).into(),
            })
        })
        .collect();

    Ok(Json(NewHot {
        region_name: charts::country_label(&region),
        region,
        chips,
        chip: if chip.is_empty() { "all".into() } else { chip },
        coming,
        coming_title: coming_title.into(),
        coming_subtitle: coming_subtitle.into(),
        top,
        watching,
        arrived,
    }))
}

/// TMDB's film genre ids as Discover's genre bits.
fn tmdb_movie_genre_bits(ids: &[u32]) -> u32 {
    let names: Vec<String> = ids
        .iter()
        .filter_map(|id| {
            Some(match id {
                28 => "Action",
                12 => "Adventure",
                16 => "Animation",
                35 => "Comedy",
                80 => "Crime",
                99 => "Documentary",
                18 => "Drama",
                10751 => "Family",
                14 => "Fantasy",
                36 => "History",
                27 => "Horror",
                10402 => "Music",
                9648 => "Mystery",
                10749 => "Romance",
                878 => "Science Fiction",
                53 => "Thriller",
                10752 => "War",
                37 => "Western",
                _ => return None,
            })
        })
        .map(str::to_string)
        .collect();
    genre_bits(&names)
}

fn genre_names(bits: u32, n: usize) -> Vec<String> {
    discover::GENRES
        .iter()
        .enumerate()
        .filter(|(i, _)| bits & (1 << i) != 0)
        .take(n)
        .map(|(_, g)| g.1.to_string())
        .collect()
}

/// "THU" for a YYYY-MM-DD date (the apps show the weekday and day beside each entry).
pub fn weekday(date: &str) -> Option<String> {
    let d = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    Some(d.weekday().to_string().to_uppercase())
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new().route("/new-hot", get(new_hot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_test_kind_genre_and_anime() {
        let crime = 1 << genre_index("crime").unwrap();
        let anim = 1 << genre_index("animation").unwrap();
        assert!(chip_ok("all", true, 0, false));
        assert!(chip_ok("shows", true, 0, false) && !chip_ok("movies", true, 0, false));
        assert!(chip_ok("crime", false, crime, false) && !chip_ok("comedy", false, crime, false));
        assert!(
            chip_ok("anime", true, anim, true) && !chip_ok("anime", true, anim, false),
            "anime is Japanese animation"
        );
        assert_eq!(
            tmdb_movie_genre_bits(&[80, 18]),
            crime | (1 << genre_index("drama").unwrap())
        );
        assert_eq!(weekday("2026-12-17").as_deref(), Some("THU"));
    }

    #[test]
    fn tags_say_mood_genres_and_where_from() {
        let crime = 1 << genre_index("crime").unwrap();
        let drama = 1 << genre_index("drama").unwrap();
        let f = Facet {
            genres: crime | drama,
            moods: 1 << Mood::Gritty as u16,
            origin: Some("GB".into()),
            ..Facet::default()
        };
        assert_eq!(
            tags_of(&f),
            "Gritty \u{00B7} Drama \u{00B7} Crime \u{00B7} British"
        );
    }
}

/// "Netflix" from a chart's name ("Top 10 shows on Netflix in Australia"); the service's id with a
/// capital when the name doesn't say.
fn service_name(chart: &str, id: &str) -> String {
    if let Some((_, after)) = chart.split_once(" on ") {
        let name = after.split(" in ").next().unwrap_or(after).trim();
        if !name.is_empty() {
            return name.to_string();
        }
    }
    let mut c = id.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod service_names {
    use super::service_name;

    #[test]
    fn services_are_named_as_people_know_them() {
        assert_eq!(
            service_name("Top 10 shows on Netflix in Australia", "netflix"),
            "Netflix"
        );
        assert_eq!(
            service_name("Top 10 films on Disney+ in Britain", "disney"),
            "Disney+"
        );
        assert_eq!(service_name("Weekly chart", "stan"), "Stan");
    }
}
