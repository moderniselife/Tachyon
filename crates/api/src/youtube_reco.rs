//! "Recommended" for YouTube when YouTube has none (it shows nothing to a profile with no account
//! or no YouTube watch history). Tachyon builds it from what it knows about the profile:
//!
//! - the YouTube videos it played here (which channels, how far, how lately),
//! - its Tachyon taste: loved genres and titles, and the shows and movies it watched lately,
//! - "Not interested" on a video or a channel,
//! - and, when the server has an AI model set up for search, a handful of YouTube searches the
//!   model suggests from all of that.
//!
//! Candidates come from the profile's favourite channels' newest uploads and from searches; they
//! are scored (channel affinity, freshness, popularity), already-watched and rejected ones are
//! dropped, and no channel takes more than a couple of places. The result is kept for 25 minutes
//! per profile (playing something starts over), the AI's searches for 12 hours.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use sqlx::PgPool;
use tachyon_youtube::{Entry, YouTube};

const KEEP: Duration = Duration::from_secs(25 * 60);
const KEEP_AI: Duration = Duration::from_secs(12 * 3600);
const WANT: usize = 40;

type Picks = Arc<Vec<Entry>>;
type Timed<T> = Mutex<HashMap<i64, (Instant, T)>>;

fn picks_cache() -> &'static Timed<Picks> {
    static C: OnceLock<Timed<Picks>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn ai_cache() -> &'static Timed<Vec<String>> {
    static C: OnceLock<Timed<Vec<String>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Something new was played: the next Recommended is worked out again.
pub(crate) fn forget(profile: i64) {
    picks_cache().lock().unwrap().remove(&profile);
}

/// What Tachyon knows about the profile.
#[derive(Debug, Default, Clone)]
pub(crate) struct Signals {
    /// (channel id, weight), strongest first.
    pub channels: Vec<(String, f64)>,
    /// Titles of the YouTube videos played lately.
    pub watched_titles: Vec<String>,
    /// Videos played here (left out of Recommended).
    pub seen: HashSet<String>,
    pub not_videos: HashSet<String>,
    pub not_channels: HashSet<String>,
    /// Shows and movies watched lately in Tachyon, newest first.
    pub library: Vec<String>,
    /// Loved shows and movies.
    pub loved: Vec<String>,
    /// Loved genre names.
    pub genres: Vec<String>,
}

impl Signals {
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
            && self.watched_titles.is_empty()
            && self.library.is_empty()
            && self.loved.is_empty()
            && self.genres.is_empty()
    }
}

pub(crate) async fn signals(pool: &PgPool, profile: i64) -> Signals {
    let mut s = Signals::default();
    // channel affinity: how much of each video was watched, fading with a 30-day half-life
    let rows: Vec<(String, f64)> = sqlx::query_as(
        "SELECT channel_id, sum(
                  (CASE WHEN finished THEN 1.0 ELSE least(1.0, coalesce(position_s / nullif(duration_s, 0), 0.3)) END)
                  * exp(-extract(epoch FROM now() - updated_at) / 86400.0 / 43.0))::float8 AS w
           FROM youtube_progress WHERE profile_id = $1 AND channel_id IS NOT NULL
          GROUP BY channel_id ORDER BY w DESC LIMIT 12",
    )
    .bind(profile)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    s.channels = rows;
    let played: Vec<(String, String)> =
        sqlx::query_as("SELECT video_id, title FROM youtube_progress WHERE profile_id = $1 ORDER BY updated_at DESC LIMIT 500")
            .bind(profile)
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    s.watched_titles = played.iter().take(6).map(|(_, t)| t.clone()).collect();
    s.seen = played.into_iter().map(|(id, _)| id).collect();
    let fb: Vec<(String, String)> =
        sqlx::query_as("SELECT kind, target FROM youtube_feedback WHERE profile_id = $1")
            .bind(profile)
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    for (kind, target) in fb {
        if kind == "channel" {
            s.not_channels.insert(target);
        } else {
            s.not_videos.insert(target);
        }
    }
    let lib: Vec<String> = sqlx::query_scalar(
        "SELECT coalesce(s2.name, s1.name, t.name)
           FROM watch_state w JOIN titles t ON t.id = w.title_id
           LEFT JOIN titles s1 ON s1.id = t.parent_id
           LEFT JOIN titles s2 ON s2.id = s1.parent_id
          WHERE w.profile_id = $1 AND (w.position_ms > 0 OR w.played)
          ORDER BY w.updated_at DESC LIMIT 80",
    )
    .bind(profile)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let mut seen_names = HashSet::new();
    s.library = lib
        .into_iter()
        .filter(|n| seen_names.insert(n.to_lowercase()))
        .take(8)
        .collect();
    s.loved = sqlx::query_scalar(
        "SELECT t.name FROM title_ratings r JOIN titles t ON t.id = r.title_id
          WHERE r.profile_id = $1 AND r.rating >= 1 AND t.kind IN ('movie', 'show')
          ORDER BY r.updated_at DESC LIMIT 10",
    )
    .bind(profile)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let genres: Option<Vec<String>> =
        sqlx::query_scalar("SELECT genres_love FROM taste_profiles WHERE profile_id = $1")
            .bind(profile)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    s.genres = genres
        .unwrap_or_default()
        .iter()
        .filter_map(|g| {
            crate::discover::GENRES
                .iter()
                .find(|x| x.0 == g)
                .map(|x| x.1.to_string())
        })
        .collect();
    s
}

/// A video title as a search: without bracketed bits, "| Channel" tails and hashtags.
pub(crate) fn title_query(t: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for c in t.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out
        .split(['|', '#'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let words: Vec<&str> = out.split_whitespace().take(8).collect();
    words.join(" ")
}

/// Searches worked out without a model, varied by `day` so Recommended changes.
pub(crate) fn plain_queries(s: &Signals, day: u64) -> Vec<String> {
    const SHOW: [&str; 5] = [
        "behind the scenes",
        "explained",
        "best moments",
        "cast interview",
        "review",
    ];
    const GENRE: [&str; 4] = ["short film", "video essay", "new trailers", "best scenes"];
    let pick = |list: &[&str], i: usize| list[(day as usize + i) % list.len()].to_string();
    let mut q = vec![];
    for t in s.watched_titles.iter().take(3) {
        let t = title_query(t);
        if t.len() >= 4 {
            q.push(t);
        }
    }
    let mut names: Vec<&String> = s.library.iter().take(3).collect();
    for l in s.loved.iter().take(2) {
        if !names.contains(&l) {
            names.push(l);
        }
    }
    for (i, n) in names.into_iter().enumerate() {
        q.push(format!("{n} {}", pick(&SHOW, i)));
    }
    for (i, g) in s.genres.iter().take(2).enumerate() {
        q.push(format!("{} {}", g.to_lowercase(), pick(&GENRE, i)));
    }
    if q.is_empty() {
        // nothing to go on yet: broadly popular things, until something is watched
        q = [
            "new movie trailers",
            "music videos",
            "funny videos",
            "science documentary",
            "tech news this week",
        ]
        .into_iter()
        .map(String::from)
        .collect();
    }
    let mut seen = HashSet::new();
    q.retain(|x| seen.insert(x.to_lowercase()));
    q.truncate(8);
    q
}

/// Searches suggested by the server's AI model (when it has one for search), kept 12 hours.
async fn ai_queries(ai: &tachyon_ai::AiService, profile: i64, s: &Signals) -> Option<Vec<String>> {
    if let Some((at, q)) = ai_cache().lock().unwrap().get(&profile) {
        if at.elapsed() < KEEP_AI {
            return Some(q.clone());
        }
    }
    ai.gate(tachyon_ai::Feature::Search).ok()?;
    let user = format!(
        "YouTube videos this person watched lately: {:?}\nShows and movies they watched lately: {:?}\nShows and movies they love: {:?}\nGenres they love: {:?}\n\
         Suggest 8 varied YouTube searches for videos they would enjoy now, mixing more of what they watch with a few new directions. \
         Answer as JSON: {{\"queries\": [\"...\"]}}. Each query 2 to 7 words, no hashtags.",
        s.watched_titles, s.library, s.loved, s.genres
    );
    let r = ai
        .complete_json(
            tachyon_ai::Feature::Search,
            "You recommend YouTube videos. You only answer with the JSON asked for.",
            &user,
            400,
            2,
            |v| {
                let q: Vec<String> = v
                    .get("queries")
                    .and_then(|x| x.as_array())
                    .ok_or("no queries list")?
                    .iter()
                    .filter_map(|x| x.as_str())
                    .map(|x| x.trim().chars().take(80).collect::<String>())
                    .filter(|x| x.len() >= 3)
                    .collect();
                if q.len() < 3 {
                    Err("fewer than 3 queries".to_string())
                } else {
                    Ok(q)
                }
            },
        )
        .await
        .ok()?;
    let mut q = r;
    q.truncate(8);
    ai_cache()
        .lock()
        .unwrap()
        .insert(profile, (Instant::now(), q.clone()));
    Some(q)
}

/// Where a candidate came from: weights its score.
#[derive(Clone, Copy)]
pub(crate) enum Source {
    /// A favourite channel's upload; the channel's share of the profile's watching, 0..1.
    Channel(f64),
    Search,
}

/// Scores and mixes candidates: (source, its rank there, entry).
pub(crate) fn rank(cands: Vec<(Source, usize, Entry)>, s: &Signals, now: i64) -> Vec<Entry> {
    let mut best: HashMap<String, (f64, Entry)> = HashMap::new();
    for (from, i, e) in cands {
        if e.short || e.upcoming || s.seen.contains(&e.id) || s.not_videos.contains(&e.id) {
            continue;
        }
        if e.channel_id
            .as_ref()
            .is_some_and(|c| s.not_channels.contains(c))
        {
            continue;
        }
        let mut score = match from {
            Source::Channel(share) => 1.0 + 1.5 * share,
            Source::Search => 0.8,
        };
        score -= 0.03 * i as f64;
        if let Some(ts) = e.timestamp {
            let days = ((now - ts).max(0) as f64) / 86400.0;
            score += 0.6 * (-days / 14.0).exp();
        }
        if let Some(v) = e.view_count {
            score += 0.15 * ((v.max(0) as f64) + 1.0).log10() / 7.0;
        }
        // a video found more than once (a channel and a search) counts a bit more
        let id = e.id.clone();
        match best.get_mut(&id) {
            Some(b) => b.0 = b.0.max(score) + 0.2,
            None => {
                best.insert(id, (score, e));
            }
        }
    }
    let mut all: Vec<(f64, Entry)> = best.into_values().collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    let mut per_channel: HashMap<String, usize> = HashMap::new();
    let mut out = vec![];
    for (_, e) in all {
        let key = e
            .channel_id
            .clone()
            .or_else(|| e.channel.clone())
            .unwrap_or_default();
        let n = per_channel.entry(key).or_insert(0);
        if *n >= 2 {
            continue;
        }
        *n += 1;
        out.push(e);
        if out.len() >= WANT {
            break;
        }
    }
    out
}

/// Recommended for this profile: kept a while, worked out again when old.
pub(crate) async fn recommended(
    pool: &PgPool,
    yt: &Arc<YouTube>,
    ai: Option<&tachyon_ai::AiService>,
    profile: i64,
    cookies: Option<&str>,
) -> Picks {
    if let Some((at, p)) = picks_cache().lock().unwrap().get(&profile) {
        if at.elapsed() < KEEP {
            return p.clone();
        }
    }
    let s = signals(pool, profile).await;
    let now = chrono::Utc::now().timestamp();
    let day = (now / 86400) as u64;
    let mut queries = match ai {
        Some(ai) if !s.is_empty() => ai_queries(ai, profile, &s).await.unwrap_or_default(),
        _ => vec![],
    };
    if queries.is_empty() {
        queries = plain_queries(&s, day);
    }
    let total: f64 = s.channels.iter().map(|c| c.1).sum::<f64>().max(1e-9);
    let channel_jobs = s.channels.iter().take(5).map(|(id, w)| {
        let (id, share) = (id.clone(), w / total);
        async move {
            match yt.channel(&id, cookies, 12).await {
                Ok(l) => l
                    .value
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(i, e)| (Source::Channel(share), i, e.clone()))
                    .collect(),
                Err(_) => vec![],
            }
        }
    });
    let search_jobs = queries.iter().map(|q| async move {
        match yt.search(q, cookies, 12).await {
            Ok(l) => l
                .value
                .entries
                .iter()
                .enumerate()
                .map(|(i, e)| (Source::Search, i, e.clone()))
                .collect(),
            Err(_) => vec![],
        }
    });
    let (a, b) = futures::join!(
        futures::future::join_all(channel_jobs),
        futures::future::join_all(search_jobs)
    );
    let cands: Vec<(Source, usize, Entry)> = a.into_iter().chain(b).flatten().collect();
    let picks = Arc::new(rank(cands, &s, now));
    if !picks.is_empty() {
        picks_cache()
            .lock()
            .unwrap()
            .insert(profile, (Instant::now(), picks.clone()));
    }
    picks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: &str, channel: &str) -> Entry {
        Entry {
            id: id.into(),
            title: format!("video {id}"),
            channel: Some(channel.into()),
            channel_id: Some(format!("UC{channel}")),
            duration: Some(300.0),
            thumbnail: String::new(),
            view_count: Some(1000),
            timestamp: None,
            live: false,
            upcoming: false,
            short: false,
        }
    }

    #[test]
    fn titles_become_searches() {
        assert_eq!(
            title_query("Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film"),
            "Big Buck Bunny 60fps 4K - Official Blender"
        );
        assert_eq!(
            title_query("I built a PC (gone wrong) | LTT #pc #tech"),
            "I built a PC"
        );
    }

    #[test]
    fn plain_queries_mix_signals_and_vary() {
        let s = Signals {
            watched_titles: vec!["Rust in 100 Seconds [2024]".into()],
            library: vec!["Severance".into(), "Dune".into()],
            loved: vec!["Dune".into(), "Arrival".into()],
            genres: vec!["Sci-fi".into()],
            ..Default::default()
        };
        let q = plain_queries(&s, 0);
        assert_eq!(q[0], "Rust in 100 Seconds");
        assert!(q.iter().any(|x| x.starts_with("Severance ")));
        assert!(q.iter().any(|x| x.starts_with("Arrival ")));
        assert!(q.iter().any(|x| x.starts_with("sci-fi ")));
        assert_ne!(q, plain_queries(&s, 1));
        assert_eq!(plain_queries(&Signals::default(), 0).len(), 5);
    }

    #[test]
    fn ranking_drops_seen_and_rejected_and_spreads_channels() {
        let mut s = Signals::default();
        s.seen.insert("aaaaaaaaaaa".into());
        s.not_videos.insert("bbbbbbbbbbb".into());
        s.not_channels.insert("UCnope".into());
        let mut short = e("sssssssssss", "x");
        short.short = true;
        let cands = vec![
            (Source::Channel(1.0), 0, e("aaaaaaaaaaa", "fav")),
            (Source::Channel(1.0), 1, e("bbbbbbbbbbb", "fav")),
            (Source::Channel(1.0), 2, e("ccccccccccc", "fav")),
            (Source::Channel(1.0), 3, e("ddddddddddd", "fav")),
            (Source::Channel(1.0), 4, e("eeeeeeeeeee", "fav")),
            (Source::Search, 0, e("fffffffffff", "nope")),
            (Source::Search, 1, e("ggggggggggg", "other")),
            (Source::Search, 2, short),
        ];
        let out: Vec<String> = rank(cands, &s, 0).into_iter().map(|e| e.id).collect();
        assert_eq!(out, vec!["ccccccccccc", "ddddddddddd", "ggggggggggg"]);
    }
}
