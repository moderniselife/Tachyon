//! How far along each request is: the `progress` object on the items of `GET /requests`,
//! `GET /music/requests` and `GET /books/requests`.
//!
//! The state comes from the request itself (waiting, searching, sent, in the library). While a
//! release is sent, SchroDrive's `GET /api/progress` (version 0.19, `PROGRESS_API_ENABLED=true`)
//! adds the percentage, speed and time left of the torrents behind it, matched to the request by
//! the release names Tachyon sent. Without SchroDrive, or without that option, the bar is simply
//! left out and the state stays ("Sent to the download client"): nothing breaks.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;

/// One torrent from SchroDrive's `/api/progress`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Torrent {
    pub name: String,
    /// `queued`, `downloading`, `finished`, `failed` or `paused`.
    pub state: String,
    #[serde(default)]
    pub provider_name: String,
    #[serde(default)]
    pub percent: f64,
    #[serde(default)]
    pub size: f64,
    #[serde(default)]
    pub speed_bps: f64,
    #[serde(default)]
    pub eta_secs: Option<f64>,
    /// How many the provider sees, while it downloads (SchroDrive 0.19.1). Unlike the indexers'
    /// numbers, these are real.
    #[serde(default)]
    pub seeders: Option<f64>,
    /// The provider's id at SchroDrive (`torbox`), for `start_id`.
    #[serde(default)]
    pub provider: String,
    /// It waits in the provider's own queue and can be started with this (SchroDrive 0.20).
    #[serde(default)]
    pub start_id: Option<String>,
}

const FEED_TTL: Duration = Duration::from_secs(10);
/// An answer of "SchroDrive doesn't offer that" is not asked again for this long.
const NO_FEED_TTL: Duration = Duration::from_secs(60);

/// When it was asked, which SchroDrive, and what it said.
type Cached = Option<(Instant, String, Option<Arc<Vec<Torrent>>>)>;

static CACHE: OnceLock<Mutex<Cached>> = OnceLock::new();

/// Something was just changed at SchroDrive: ask it again.
pub(crate) fn forget() {
    if let Some(c) = CACHE.get() {
        *c.lock().unwrap() = None;
    }
}

/// SchroDrive's torrents, kept for 10 seconds. `None`: SchroDrive isn't set up, is too old or has
/// the option off.
pub(crate) async fn feed(pool: &PgPool) -> Option<Arc<Vec<Torrent>>> {
    let cache = CACHE.get_or_init(Default::default);
    let base = crate::requests::schrodrive_url(pool).await.ok().flatten()?;
    if let Some((at, from, v)) = cache.lock().unwrap().as_ref() {
        if *from == base && at.elapsed() < if v.is_some() { FEED_TTL } else { NO_FEED_TTL } {
            return v.clone();
        }
    }
    let got = fetch(&base).await;
    *cache.lock().unwrap() = Some((Instant::now(), base, got.clone()));
    got
}

async fn fetch(base: &str) -> Option<Arc<Vec<Torrent>>> {
    let v =
        crate::torrents::schrodrive(base, reqwest::Method::GET, "/api/progress", None, 8, "0.19")
            .await
            .ok()?;
    parse_feed(&v).map(Arc::new)
}

pub(crate) fn parse_feed(v: &Value) -> Option<Vec<Torrent>> {
    Some(
        v.get("torrents")?
            .as_array()?
            .iter()
            .filter_map(|t| serde_json::from_value(t.clone()).ok())
            .collect(),
    )
}

/// What a request looks like to the progress: only the columns that matter.
pub(crate) struct Input<'a> {
    /// `movie`, `tv`, `album`, `audiobook` or `ebook`.
    pub kind: &'a str,
    pub status: &'a str,
    pub detail: Option<&'a str>,
    /// Release names sent so far (the `tried` column).
    pub tried: &'a Value,
    /// A series: episodes of the request that the library has, and how many it asked for.
    pub episodes: Option<(usize, usize)>,
    /// It is in the library, but only in these languages, which the server hides.
    pub hidden: Option<String>,
}

fn key(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Whether SchroDrive's name for a torrent is the release Tachyon sent: the same name once
/// punctuation is ignored, or one inside the other when it is long enough to mean something.
fn same_release(torrent: &str, release: &str) -> bool {
    let (t, r) = (key(torrent), key(release));
    if t.is_empty() || r.is_empty() {
        return false;
    }
    t == r || (t.len().min(r.len()) >= 15 && (t.contains(&r) || r.contains(&t)))
}

/// The releases a sent request is waiting for: the ones named in "Sent a, b", else every one tried.
fn candidates<'a>(tried: &'a Value, detail: Option<&str>) -> Vec<&'a str> {
    let all: Vec<&str> = tried
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let named: Vec<&str> = all
        .iter()
        .copied()
        .filter(|r| detail.is_some_and(|d| d.contains(r)))
        .collect();
    if named.is_empty() {
        all
    } else {
        named
    }
}

fn label_for(state: &str, provider: &str) -> String {
    let at = |s: &str| {
        if provider.is_empty() {
            s.to_string()
        } else {
            format!("{s} at {provider}")
        }
    };
    match state {
        "queued" => at("Queued"),
        "failed" => at("Failed"),
        "paused" => "Paused".into(),
        // Nothing is copied to a disk: it is ready at the provider and streamed from there
        "copying" if provider.is_empty() => "Downloaded, adding it to the library".into(),
        "copying" => format!("Ready at {provider}, adding it to the library"),
        _ => "Downloading".into(),
    }
}

/// The label with the seeders in it. The apps show labels as they are, so all of them say it.
fn with_seeders(label: String, state: &str, torrents: &[&Torrent]) -> String {
    if !matches!(state, "downloading" | "queued") {
        return label;
    }
    let counts: Vec<u64> = torrents
        .iter()
        .filter(|t| t.state == "downloading" || t.state == "queued")
        .filter_map(|t| t.seeders.map(|n| n.max(0.0) as u64))
        .collect();
    let none = counts.iter().filter(|n| **n == 0).count();
    match (counts.as_slice(), none) {
        ([], _) => label,
        ([0], _) => format!("{label}, no seeders"),
        ([1], _) => format!("{label}, 1 seeder"),
        ([n], _) => format!("{label}, {n} seeders"),
        (all, 0) => format!("{label}, {} seeders", all.iter().sum::<u64>()),
        (all, n) if n == all.len() => format!("{label}, no seeders"),
        (all, n) => format!("{label}, {n} of {} have no seeders", all.len()),
    }
}

fn part(t: &Torrent) -> Value {
    let state = if t.state == "finished" {
        "copying"
    } else {
        &t.state
    };
    json!({
        "name": t.name, "state": state, "label": with_seeders(label_for(state, &t.provider_name), state, &[t]),
        "percent": t.percent.clamp(0.0, 100.0).round(),
        "speedBps": (t.speed_bps > 0.0).then_some(t.speed_bps as i64),
        "etaSecs": t.eta_secs.map(|e| e as i64),
        "seeders": t.seeders.map(|n| n as i64),
    })
}

fn base(state: &str, label: &str, percent: Option<f64>) -> Value {
    json!({ "state": state, "label": label, "percent": percent, "speedBps": null, "etaSecs": null, "episodes": null, "parts": [] })
}

/// The `progress` of one request, or `None` for one that has none (declined, an artist).
/// `feed` is SchroDrive's torrents, or `None` when it doesn't offer them.
pub(crate) fn describe(i: &Input, feed: Option<&[Torrent]>) -> Option<Value> {
    let mut p = match i.status {
        "declined" => return None,
        "available" => base("available", "In the library", Some(100.0)),
        "pending" => base("waiting", "Waiting for approval", None),
        "failed" => base("failed", "Couldn't find a release", None),
        "approved" | "searching" => {
            if i.detail == Some("Waiting for it to air") {
                base("waiting", "Waiting for it to air", None)
            } else {
                base("searching", "Looking for a release", None)
            }
        }
        "sent" => sent(i, feed),
        _ => return None,
    };
    if let Some(langs) = i.hidden.as_deref() {
        // Whatever else is still queued: this is what someone waiting for it needs to know
        p = base(
            "waiting",
            &format!("Here, but only in {langs}, so it's hidden"),
            None,
        );
    }
    if i.kind == "tv" {
        if let Some((done, total)) = i.episodes.filter(|(_, t)| *t > 0) {
            p["episodes"] = json!({ "done": done, "total": total });
        }
    }
    Some(p)
}

fn sent(i: &Input, feed: Option<&[Torrent]>) -> Value {
    let Some(feed) = feed else {
        return base("sent", "Sent to the download client", None);
    };
    let wanted = candidates(i.tried, i.detail);
    let found: Vec<&Torrent> = feed
        .iter()
        .filter(|t| wanted.iter().any(|r| same_release(&t.name, r)))
        .collect();
    if found.is_empty() {
        return base("sent", "Waiting for the download to start", None);
    }
    // What is still being worked on decides the words; failed ones count only when nothing else is.
    let live: Vec<&&Torrent> = found.iter().filter(|t| t.state != "failed").collect();
    let state = if live.is_empty() {
        "failed"
    } else if live.iter().any(|t| t.state == "downloading") {
        "downloading"
    } else if live.iter().any(|t| t.state == "queued") {
        "queued"
    } else if live.iter().any(|t| t.state == "paused") {
        "paused"
    } else {
        "copying"
    };
    let used: Vec<&Torrent> = if live.is_empty() {
        found.clone()
    } else {
        live.into_iter().copied().collect()
    };
    let provider = {
        let names: HashSet<&str> = used
            .iter()
            .filter(|t| t.state == state || (state == "copying" && t.state == "finished"))
            .map(|t| t.provider_name.as_str())
            .collect();
        if names.len() == 1 {
            names.into_iter().next().unwrap_or("")
        } else {
            ""
        }
    };
    let size: f64 = used.iter().map(|t| t.size).sum();
    let percent = if size > 0.0 {
        used.iter().map(|t| t.size * t.percent).sum::<f64>() / size
    } else {
        used.iter().map(|t| t.percent).sum::<f64>() / used.len() as f64
    };
    let moving: Vec<&&Torrent> = used.iter().filter(|t| t.state == "downloading").collect();
    let speed: f64 = moving.iter().map(|t| t.speed_bps).sum();
    let left: f64 = used
        .iter()
        .filter(|t| t.state != "failed")
        .map(|t| t.size * (100.0 - t.percent).max(0.0) / 100.0)
        .sum();
    let mut p = base(
        state,
        &with_seeders(label_for(state, provider), state, &used),
        Some(percent.clamp(0.0, 100.0).round()),
    );
    if speed > 0.0 {
        p["speedBps"] = json!(speed as i64);
        if left > 0.0 {
            p["etaSecs"] = json!((left / speed) as i64);
        }
    }
    if found.iter().any(|t| t.start_id.is_some()) {
        p["canSkipQueue"] = json!(true);
    }
    p["parts"] = Value::Array(found.iter().take(6).map(|t| part(t)).collect());
    p
}

/// What became of the releases a request sent, as far as SchroDrive knows.
#[derive(Debug, PartialEq)]
pub(crate) enum Fate {
    /// Something is still coming, or it can't be told.
    Coming,
    /// Everything finished downloading.
    Ready,
    /// Every one of them failed, disappeared, or has nobody to download it from.
    Dead,
}

pub(crate) fn fate(tried: &Value, detail: Option<&str>, feed: &[Torrent]) -> Fate {
    let wanted = candidates(tried, detail);
    let found: Vec<&Torrent> = feed
        .iter()
        .filter(|t| wanted.iter().any(|r| same_release(&t.name, r)))
        .collect();
    let dead = |t: &&Torrent| {
        t.state == "failed"
            || matches!(t.state.as_str(), "downloading" | "queued")
                && t.seeders == Some(0.0)
                && t.speed_bps <= 0.0
                && t.percent < 1.0
    };
    // One that waits in TorBox's queue, which can be hundreds long, doesn't keep a dead one alive
    let waiting = |t: &&Torrent| t.start_id.is_some();
    if found.iter().all(|t| dead(t) || waiting(t)) && (found.is_empty() || found.iter().any(dead)) {
        Fate::Dead
    } else if found.iter().any(|t| t.state == "finished")
        && found.iter().all(|t| t.state == "finished" || dead(t))
    {
        Fate::Ready
    } else {
        Fate::Coming
    }
}

/// The releases a request sent that wait in a provider's own queue: `(provider, id)` each.
pub(crate) fn queued(
    tried: &Value,
    detail: Option<&str>,
    feed: &[Torrent],
) -> Vec<(String, String)> {
    let wanted = candidates(tried, detail);
    feed.iter()
        .filter(|t| wanted.iter().any(|r| same_release(&t.name, r)))
        .filter_map(|t| Some((t.provider.clone(), t.start_id.clone()?)))
        .collect()
}

/// How long the releases last sent get before giving up on dead ones: half an hour, doubling with
/// each round, so a title nobody seeds doesn't fill the debrid account. Never past the usual wait.
pub(crate) fn patience_mins(tried: &Value, detail: Option<&str>) -> f64 {
    let all = tried.as_array().map_or(0, Vec::len);
    let rounds = all.div_ceil(candidates(tried, detail).len().max(1)).max(1);
    30.0 * 2f64.powi((rounds - 1).min(5) as i32)
}

/// Whether one of the files is from a release this request sent: in a folder, or with a file name,
/// that has the release's whole name in it.
pub(crate) fn is_from(tried: &Value, paths: &[String]) -> bool {
    let sent: Vec<String> = candidates(tried, None).into_iter().map(key).collect();
    paths.iter().flat_map(|p| p.split('/')).any(|folder| {
        let f = key(folder);
        sent.iter().any(|r| r.len() >= 15 && f.contains(r))
    })
}

/// Episodes of a series request the library has, and how many it covers (aired ones, from
/// TMDB's cached copy of the show). `None` for a request with no particular seasons or episodes
/// when TMDB's list isn't known.
pub(crate) fn episode_counts(
    seasons: Option<&[i32]>,
    episodes: &[crate::missing::Ep],
    present: &std::collections::HashSet<(i32, i32)>,
    aired: &std::collections::HashMap<i32, Vec<i32>>,
) -> Option<(usize, usize)> {
    let mut want: HashSet<(i32, i32)> = HashSet::new();
    match seasons {
        Some(list) => {
            for s in list {
                want.extend(aired.get(s).into_iter().flatten().map(|e| (*s, *e)));
            }
        }
        None if episodes.is_empty() => {
            for (s, eps) in aired {
                want.extend(eps.iter().map(|e| (*s, *e)));
            }
        }
        None => {}
    }
    want.extend(episodes.iter().map(|e| (e.season, e.episode)));
    (!want.is_empty()).then(|| {
        (
            want.iter().filter(|e| present.contains(e)).count(),
            want.len(),
        )
    })
}

/// The episodes a series request covers that the library has, for a request still being worked
/// on. TMDB's show is read from the cache only (a list never waits for TMDB).
pub(crate) async fn series_episodes(
    pool: &PgPool,
    tmdb_id: i64,
    seasons: Option<&Value>,
    episodes: Option<&Value>,
) -> Option<(usize, usize)> {
    let seasons: Option<Vec<i32>> = seasons.and_then(|v| serde_json::from_value(v.clone()).ok());
    let episodes: Vec<crate::missing::Ep> = episodes
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let present = crate::missing::present_episodes(pool, tmdb_id).await.ok()?;
    let today = chrono::Utc::now().date_naive().to_string();
    let aired = crate::missing::show_data(pool, None, tmdb_id)
        .await
        .ok()
        .flatten()
        .map(|d| d.aired_map(&today))
        .unwrap_or_default();
    episode_counts(seasons.as_deref(), &episodes, &present, &aired)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(name: &str, state: &str, percent: f64, size: f64, speed: f64) -> Torrent {
        Torrent {
            name: name.into(),
            state: state.into(),
            provider_name: "Real-Debrid".into(),
            percent,
            size,
            speed_bps: speed,
            eta_secs: None,
            seeders: None,
            provider: "torbox".into(),
            start_id: None,
        }
    }

    fn sent_input<'a>(kind: &'a str, tried: &'a Value, detail: &'a str) -> Input<'a> {
        Input {
            kind,
            status: "sent",
            detail: Some(detail),
            tried,
            episodes: None,
            hidden: None,
        }
    }

    #[test]
    fn one_that_is_here_but_hidden_says_so_whatever_is_still_queued() {
        let tried = json!(["Drunken.Master.1978.1080p"]);
        let feed = vec![t("Drunken.Master.1978.1080p", "queued", 0.0, 1e9, 0.0)];
        let mut i = sent_input("movie", &tried, "Sent Drunken.Master.1978.1080p");
        assert_eq!(describe(&i, Some(&feed)).unwrap()["state"], "queued");
        i.hidden = Some("Chinese".into());
        let p = describe(&i, Some(&feed)).unwrap();
        assert_eq!(p["label"], "Here, but only in Chinese, so it's hidden");
        assert!(p["canSkipQueue"].is_null());
    }

    #[test]
    fn requests_without_a_release_say_where_they_are() {
        let tried = json!([]);
        let i = |status| Input {
            kind: "movie",
            status,
            detail: None,
            tried: &tried,
            episodes: None,
            hidden: None,
        };
        assert_eq!(
            describe(&i("pending"), None).unwrap()["label"],
            "Waiting for approval"
        );
        assert_eq!(
            describe(&i("searching"), None).unwrap()["state"],
            "searching"
        );
        assert_eq!(describe(&i("failed"), None).unwrap()["state"], "failed");
        let done = describe(&i("available"), None).unwrap();
        assert_eq!(
            (done["label"].as_str(), done["percent"].as_f64()),
            (Some("In the library"), Some(100.0))
        );
        assert!(describe(&i("declined"), None).is_none());
        let air = Input {
            detail: Some("Waiting for it to air"),
            ..i("approved")
        };
        assert_eq!(
            describe(&air, None).unwrap()["label"],
            "Waiting for it to air"
        );
    }

    #[test]
    fn without_schrodrive_the_state_stays_and_no_bar_is_made_up() {
        let tried = json!(["Film.2024.1080p"]);
        let p = describe(&sent_input("movie", &tried, "Sent Film.2024.1080p"), None).unwrap();
        assert_eq!(p["state"], "sent");
        assert_eq!(p["label"], "Sent to the download client");
        assert!(p["percent"].is_null() && p["parts"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_torrent_is_found_by_its_release_name() {
        let tried = json!(["Film.2024.1080p.WEB-DL"]);
        let feed = vec![
            t("Film 2024 1080p WEB-DL", "downloading", 40.0, 4e9, 2e7),
            t("Other.Thing.2020", "downloading", 5.0, 1e9, 1e6),
        ];
        let p = describe(
            &sent_input("movie", &tried, "Sent Film.2024.1080p.WEB-DL"),
            Some(&feed),
        )
        .unwrap();
        assert_eq!(p["state"], "downloading");
        assert_eq!(p["percent"], 40.0);
        assert_eq!(p["speedBps"], 20_000_000);
        assert_eq!(p["etaSecs"], 120);
        assert_eq!(p["parts"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn queued_at_the_provider_names_it() {
        let tried = json!(["Film.2024.1080p.WEB-DL"]);
        let feed = vec![t("Film.2024.1080p.WEB-DL", "queued", 0.0, 4e9, 0.0)];
        let p = describe(
            &sent_input("movie", &tried, "Sent Film.2024.1080p.WEB-DL"),
            Some(&feed),
        )
        .unwrap();
        assert_eq!(p["label"], "Queued at Real-Debrid");
        assert!(p["speedBps"].is_null() && p["etaSecs"].is_null());
    }

    fn seeded(name: &str, state: &str, percent: f64, seeders: f64) -> Torrent {
        Torrent {
            seeders: Some(seeders),
            ..t(name, state, percent, 1e9, 0.0)
        }
    }

    #[test]
    fn the_label_says_how_many_seeders() {
        let label = |ts: &[Torrent]| {
            let tried: Value = ts.iter().map(|t| json!(t.name)).collect();
            describe(&sent_input("movie", &tried, "Sent"), Some(ts)).unwrap()["label"].clone()
        };
        let one = |state, n| label(&[seeded("Film.2024.1080p.A", state, 5.0, n)]);
        assert_eq!(one("downloading", 0.0), "Downloading, no seeders");
        assert_eq!(one("downloading", 1.0), "Downloading, 1 seeder");
        assert_eq!(one("queued", 12.0), "Queued at Real-Debrid, 12 seeders");
        let two = |a, b| {
            label(&[
                seeded("Show.S01E01.1080p", "downloading", 5.0, a),
                seeded("Show.S01E02.1080p", "downloading", 5.0, b),
            ])
        };
        assert_eq!(two(0.0, 4.0), "Downloading, 1 of 2 have no seeders");
        assert_eq!(two(3.0, 4.0), "Downloading, 7 seeders");
        // SchroDrive before 0.19.1 doesn't say
        assert_eq!(
            label(&[t("Film.2024.1080p.A", "downloading", 5.0, 1.0, 0.0)]),
            "Downloading"
        );
    }

    #[test]
    fn dead_releases_are_told_from_slow_ones() {
        let (a, b) = ("Show.S01E01.1080p.WEB", "Show.S01E02.1080p.WEB");
        let tried = json!([a, b]);
        let of = |feed: &[Torrent]| fate(&tried, Some("Sent"), feed);
        assert_eq!(of(&[]), Fate::Dead, "SchroDrive threw them away");
        assert_eq!(of(&[seeded(a, "downloading", 0.0, 0.0)]), Fate::Dead);
        assert_eq!(of(&[seeded(a, "failed", 0.0, 0.0)]), Fate::Dead);
        assert_eq!(of(&[seeded(a, "downloading", 0.0, 1.0)]), Fate::Coming);
        assert_eq!(
            of(&[seeded(a, "downloading", 40.0, 0.0)]),
            Fate::Coming,
            "had someone before"
        );
        assert_eq!(
            of(&[t(a, "downloading", 0.0, 1.0, 0.0)]),
            Fate::Coming,
            "count not known"
        );
        let mut waits = t(a, "queued", 0.0, 0.0, 0.0);
        waits.start_id = Some("77".into());
        assert_eq!(
            queued(&tried, None, std::slice::from_ref(&waits)),
            [("torbox".to_string(), "77".to_string())]
        );
        assert_eq!(
            of(std::slice::from_ref(&waits)),
            Fate::Coming,
            "its turn will come"
        );
        assert_eq!(of(&[waits, seeded(a, "downloading", 0.0, 0.0)]), Fate::Dead);
        let done = || t(a, "finished", 100.0, 1.0, 0.0);
        assert_eq!(of(&[done()]), Fate::Ready);
        assert_eq!(
            of(&[done(), seeded(b, "downloading", 3.0, 2.0)]),
            Fate::Coming
        );
        assert_eq!(patience_mins(&json!(["a"]), Some("Sent a")), 30.0);
        assert_eq!(
            patience_mins(&json!(["a1", "b2", "c3"]), Some("Sent c3")),
            120.0
        );
        assert_eq!(patience_mins(&tried, Some(&format!("Sent {a}, {b}"))), 30.0);
    }

    #[test]
    fn a_file_is_known_by_the_release_it_came_in() {
        let tried = json!(["Shaolin Soccer 2001 1080p BluRay Dual Audio Eng DTS 5 1 By-Hammer"]);
        let has = |p: &str| is_from(&tried, &[p.to_string()]);
        assert!(has("movies/Shaolin Soccer (2001) 1080p BluRay {Dual Audio} {Eng DTS 5.1} By~Hammer~/film.mkv"));
        assert!(!has(
            "movies/Shaolin Soccer (2001)/Shaolin Soccer 2001 1080p Remux.mkv"
        ));
    }

    #[test]
    fn a_finished_torrent_is_being_copied() {
        let tried = json!(["Film.2024.1080p.WEB-DL"]);
        let feed = vec![t("Film.2024.1080p.WEB-DL", "finished", 100.0, 4e9, 0.0)];
        let p = describe(
            &sent_input("movie", &tried, "Sent Film.2024.1080p.WEB-DL"),
            Some(&feed),
        )
        .unwrap();
        assert_eq!(
            (
                p["state"].as_str(),
                p["label"].as_str(),
                p["percent"].as_f64()
            ),
            (
                Some("copying"),
                Some("Ready at Real-Debrid, adding it to the library"),
                Some(100.0)
            )
        );
    }

    #[test]
    fn a_season_pack_is_one_bar_with_its_episodes() {
        let tried = json!(["Show.S01.1080p", "Show.S01.720p"]);
        let feed = vec![
            t("Show.S01.1080p", "downloading", 50.0, 10e9, 1e7),
            t("Show.S01.720p", "failed", 3.0, 5e9, 0.0),
        ];
        let i = Input {
            kind: "tv",
            status: "sent",
            detail: Some("Sent Show.S01.1080p"),
            tried: &tried,
            episodes: Some((3, 10)),
            hidden: None,
        };
        let p = describe(&i, Some(&feed)).unwrap();
        // the older 720p release was not the one sent
        assert_eq!(p["parts"].as_array().unwrap().len(), 1);
        assert_eq!(p["percent"], 50.0);
        assert_eq!(p["episodes"], json!({ "done": 3, "total": 10 }));
        assert_eq!(p["etaSecs"], 500);
    }

    #[test]
    fn several_releases_weigh_by_size_and_failed_ones_wait() {
        let tried = json!(["Album.A.FLAC", "Album.A.MP3"]);
        let feed = vec![
            t("Album.A.FLAC", "downloading", 100.0, 1e9, 1e6),
            t("Album.A.MP3", "downloading", 0.0, 3e9, 1e6),
        ];
        let i = Input {
            kind: "album",
            status: "sent",
            detail: None,
            tried: &tried,
            episodes: None,
            hidden: None,
        };
        assert_eq!(describe(&i, Some(&feed)).unwrap()["percent"], 25.0);
        let feed = vec![t("Album.A.FLAC", "failed", 10.0, 1e9, 0.0)];
        assert_eq!(describe(&i, Some(&feed)).unwrap()["state"], "failed");
    }

    #[test]
    fn nothing_matching_is_not_a_bar() {
        let tried = json!(["Film.2024.1080p.WEB-DL"]);
        let feed = vec![t(
            "Something.Else.Entirely.2021",
            "downloading",
            9.0,
            1e9,
            1e6,
        )];
        let p = describe(
            &sent_input("movie", &tried, "Sent Film.2024.1080p.WEB-DL"),
            Some(&feed),
        )
        .unwrap();
        assert_eq!(p["state"], "sent");
        assert!(p["percent"].is_null());
    }

    #[test]
    fn schrodrives_answer_is_read_and_a_bad_one_is_not() {
        let v = json!({ "ok": true, "torrents": [{ "name": "A", "state": "queued", "providerName": "Real-Debrid", "percent": 0, "size": 5, "speedBps": 0, "etaSecs": null }, { "nope": 1 }] });
        assert_eq!(parse_feed(&v).unwrap().len(), 1);
        assert!(parse_feed(&json!({ "ok": true })).is_none());
    }

    #[test]
    fn episodes_in_counts_what_the_library_has() {
        let aired: std::collections::HashMap<i32, Vec<i32>> =
            [(1, vec![1, 2, 3, 4]), (2, vec![1, 2])].into();
        let present: HashSet<(i32, i32)> = [(1, 1), (1, 2), (2, 1)].into();
        assert_eq!(
            episode_counts(Some(&[1]), &[], &present, &aired),
            Some((2, 4))
        );
        assert_eq!(
            episode_counts(Some(&[1, 2]), &[], &present, &aired),
            Some((3, 6))
        );
        assert_eq!(episode_counts(None, &[], &present, &aired), Some((3, 6)));
        assert_eq!(episode_counts(Some(&[3]), &[], &present, &aired), None);
    }
}
