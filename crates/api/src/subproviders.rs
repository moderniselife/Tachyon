//! The subtitle providers besides OpenSubtitles (SubDL, Gestdown, SubSource), and how the
//! results of all four become one list.
//!
//! Apps ask for a download by the number a search gave them (`osFileId`). OpenSubtitles numbers
//! are its own file ids. The other providers' ids are text, so a hit from them gets a negative
//! number made from provider and id, remembered here until it is downloaded. Older apps need no
//! change to download from any provider.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::ApiError;

/// A subtitle file, or an archive of them, larger than this is refused.
pub(crate) const MAX_BYTES: usize = 4 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Provider {
    OpenSubtitles,
    SubDl,
    Gestdown,
    SubSource,
}

impl Provider {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Provider::OpenSubtitles => "OpenSubtitles",
            Provider::SubDl => "SubDL",
            Provider::Gestdown => "Gestdown",
            Provider::SubSource => "SubSource",
        }
    }
}

/// What the admin saved for one of the other providers.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Config {
    /// `None` until the admin switches it: on once it has what it needs.
    pub enabled: Option<bool>,
    pub api_key: String,
    /// For tests and mirrors.
    pub base_url: String,
}

impl Config {
    pub(crate) fn base<'a>(&'a self, default: &'a str) -> &'a str {
        if self.base_url.is_empty() {
            default
        } else {
            self.base_url.trim_end_matches('/')
        }
    }
}

const SUBDL_API: &str = "https://api.subdl.com";
const SUBDL_FILES: &str = "https://dl.subdl.com";
const GESTDOWN: &str = "https://api.gestdown.info";
const SUBSOURCE: &str = "https://api.subsource.net";

/// What is being searched for.
#[derive(Debug, Clone, Default)]
pub(crate) struct Wanted {
    pub episode: Option<(i32, i32)>,
    /// The film's or the show's name.
    pub name: String,
    pub year: Option<i32>,
    /// The film's or the show's ids.
    pub tmdb: Option<i64>,
    pub imdb: Option<String>,
    pub tvdb: Option<i64>,
}

/// One subtitle from any provider.
#[derive(Debug, Clone)]
pub(crate) struct Found {
    pub provider: Provider,
    /// OpenSubtitles: the file id as text. Others: what their download needs.
    pub id: String,
    pub language: String,
    pub release: String,
    /// `None` when the provider doesn't say.
    pub downloads: Option<i64>,
    pub hearing_impaired: bool,
    pub machine_translated: bool,
    pub ai_translated: bool,
    pub trusted: bool,
    pub fps: Option<f64>,
}

impl Found {
    fn new(provider: Provider, id: String, language: String, release: String) -> Found {
        Found {
            provider,
            id,
            language,
            release,
            downloads: None,
            hearing_impaired: false,
            machine_translated: false,
            ai_translated: false,
            trusted: false,
            fps: None,
        }
    }

    /// The number apps send back to download this one (see the module docs). Negative for
    /// providers other than OpenSubtitles, and within what JavaScript holds exactly.
    pub(crate) fn number(&self) -> i64 {
        if self.provider == Provider::OpenSubtitles {
            return self.id.parse().unwrap_or(0);
        }
        let h = Sha256::digest(format!("{}\0{}", self.provider.name(), self.id).as_bytes());
        let mut b = [0u8; 8];
        b.copy_from_slice(&h[..8]);
        -((u64::from_be_bytes(b) >> 12) as i64) - 1
    }

    /// The key a downloaded copy is kept under. OpenSubtitles keeps its plain number, so copies
    /// downloaded before there were other providers are still found. A SubDL or SubSource
    /// archive can hold a whole season, so the episode is part of the key.
    pub(crate) fn cache_key(&self, episode: Option<(i32, i32)>) -> String {
        if self.provider == Provider::OpenSubtitles {
            return self.id.clone();
        }
        let (s, e) = episode.unwrap_or((0, 0));
        let h = Sha256::digest(format!("{}\0{s}\0{e}", self.id).as_bytes());
        format!(
            "{}-{}",
            self.provider.name().to_ascii_lowercase(),
            hex::encode(&h[..12])
        )
    }
}

// ---- remembering search results -----------------------------------------------------------

const REMEMBER: usize = 5000;
type Remembered = (HashMap<i64, Found>, VecDeque<i64>);
static SEEN: LazyLock<Mutex<Remembered>> = LazyLock::new(Default::default);

pub(crate) fn remember(found: &[Found]) {
    let mut seen = SEEN.lock().expect("seen lock");
    for f in found {
        if f.provider == Provider::OpenSubtitles {
            continue;
        }
        let n = f.number();
        if seen.0.insert(n, f.clone()).is_none() {
            seen.1.push_back(n);
        }
    }
    while seen.1.len() > REMEMBER {
        if let Some(old) = seen.1.pop_front() {
            seen.0.remove(&old);
        }
    }
}

pub(crate) fn remembered(number: i64) -> Option<Found> {
    SEEN.lock().expect("seen lock").0.get(&number).cloned()
}

// ---- "too many requests" ------------------------------------------------------------------

/// Providers that asked us to stop, by server address and what was asked ("search" or
/// "download"), until when.
type Blocked = HashMap<(String, &'static str), DateTime<Utc>>;
static BLOCKED: LazyLock<Mutex<Blocked>> = LazyLock::new(Default::default);

pub(crate) fn blocked(base: &str, what: &'static str) -> Option<DateTime<Utc>> {
    let now = Utc::now();
    let mut b = BLOCKED.lock().expect("blocked lock");
    b.retain(|_, until| *until > now);
    b.get(&(base.to_string(), what)).copied()
}

pub(crate) fn block(base: &str, what: &'static str, until: DateTime<Utc>) {
    BLOCKED
        .lock()
        .expect("blocked lock")
        .insert((base.to_string(), what), until);
}

/// When a refusal ends: what `Retry-After`, `X-RateLimit-Reset` or the body's `retryAfter` say,
/// else an hour for a used-up daily allowance and a minute for anything else.
fn reset_time(
    retry_after: Option<&str>,
    reset: Option<&str>,
    body: &str,
    now: DateTime<Utc>,
) -> DateTime<Utc> {
    let secs = |s: i64| now + chrono::Duration::seconds(s.clamp(1, 86_400));
    if let Some(s) = retry_after.and_then(|v| v.trim().parse::<i64>().ok()) {
        return secs(s);
    }
    if let Some(v) = reset.map(str::trim) {
        let at = DateTime::parse_from_rfc3339(v)
            .map(|t| t.with_timezone(&Utc))
            .ok()
            .or_else(|| {
                // a Unix time (a small number is seconds from now)
                let n = v.parse::<i64>().ok()?;
                if n > 1_000_000_000 {
                    DateTime::from_timestamp(n, 0)
                } else {
                    Some(secs(n))
                }
            });
        if let Some(t) = at.filter(|t| *t > now) {
            return t.min(now + chrono::Duration::days(1));
        }
    }
    if let Some(s) = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("retryAfter").and_then(Value::as_f64))
    {
        return secs(s.ceil() as i64);
    }
    let l = body.to_ascii_lowercase();
    if l.contains("daily") || l.contains("quota") {
        return secs(3600);
    }
    secs(60)
}

fn busy(p: Provider, until: DateTime<Utc>) -> ApiError {
    ApiError::unavailable(&format!(
        "{} asked Tachyon to wait. Try again after {} UTC.",
        p.name(),
        until.format("%H:%M")
    ))
}

// ---- HTTP ---------------------------------------------------------------------------------

fn client() -> Result<reqwest::Client, ApiError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("Tachyon v", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| ApiError::internal(&e.to_string()))
}

/// The body of a response, refused past [`MAX_BYTES`] without reading the rest.
async fn body(p: Provider, mut res: reqwest::Response) -> Result<Vec<u8>, ApiError> {
    let mut out = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| {
        ApiError::bad_gateway(&format!("{} broke off: {}", p.name(), e.without_url()))
    })? {
        if out.len() + chunk.len() > MAX_BYTES {
            return Err(ApiError::bad_gateway("the subtitle file is too big"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Sends a GET unless the provider asked us to wait. `Ok(None)` for "nothing there" (404, and
/// Gestdown's 423 "still fetching this show"). Errors never carry the address, which can hold
/// a key.
async fn get(
    p: Provider,
    base: &str,
    what: &'static str,
    req: reqwest::RequestBuilder,
) -> Result<Option<reqwest::Response>, ApiError> {
    // per provider as well as per address, so one busy provider never silences another
    let who = format!("{} {base}", p.name());
    if let Some(until) = blocked(&who, what) {
        return Err(busy(p, until));
    }
    let res = req.send().await.map_err(|e| {
        ApiError::bad_gateway(&format!("{} is unreachable: {}", p.name(), e.without_url()))
    })?;
    let status = res.status();
    if status.is_success() {
        return Ok(Some(res));
    }
    match status.as_u16() {
        404 | 423 => Ok(None),
        429 => {
            let header = |n: &str| {
                res.headers()
                    .get(n)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
            };
            let (after, reset) = (header("retry-after"), header("x-ratelimit-reset"));
            let text = body(p, res).await.unwrap_or_default();
            let until = reset_time(
                after.as_deref(),
                reset.as_deref(),
                &String::from_utf8_lossy(&text),
                Utc::now(),
            );
            block(&who, what, until);
            tracing::warn!(provider = p.name(), %until, "told to wait; leaving it alone until then");
            Err(busy(p, until))
        }
        401 | 403 => Err(ApiError::bad_gateway(&format!(
            "{} refused the API key",
            p.name()
        ))),
        _ => Err(ApiError::bad_gateway(&format!(
            "{} answered {status}",
            p.name()
        ))),
    }
}

async fn json(p: Provider, res: reqwest::Response) -> Result<Value, ApiError> {
    serde_json::from_slice(&body(p, res).await?).map_err(|_| {
        ApiError::bad_gateway(&format!(
            "{} sent an answer Tachyon could not read",
            p.name()
        ))
    })
}

// ---- languages ----------------------------------------------------------------------------

/// `(app code, SubDL code, ISO 639-3 for Gestdown, SubSource name)`.
const LANGUAGES: &[(&str, &str, &str, &str)] = &[
    ("ar", "AR", "ara", "arabic"),
    ("bg", "BG", "bul", "bulgarian"),
    ("bn", "BN", "ben", "bengali"),
    ("bs", "BS", "bos", "bosnian"),
    ("ca", "CA", "cat", "catalan"),
    ("cs", "CS", "ces", "czech"),
    ("da", "DA", "dan", "danish"),
    ("de", "DE", "deu", "german"),
    ("el", "EL", "ell", "greek"),
    ("en", "EN", "eng", "english"),
    ("es", "ES", "spa", "spanish"),
    ("et", "ET", "est", "estonian"),
    ("eu", "EU", "eus", "basque"),
    ("fa", "FA", "fas", "farsi_persian"),
    ("fi", "FI", "fin", "finnish"),
    ("fr", "FR", "fra", "french"),
    ("he", "HE", "heb", "hebrew"),
    ("hi", "HI", "hin", "hindi"),
    ("hr", "HR", "hrv", "croatian"),
    ("hu", "HU", "hun", "hungarian"),
    ("id", "ID", "ind", "indonesian"),
    ("is", "IS", "isl", "icelandic"),
    ("it", "IT", "ita", "italian"),
    ("ja", "JA", "jpn", "japanese"),
    ("ko", "KO", "kor", "korean"),
    ("lt", "LT", "lit", "lithuanian"),
    ("lv", "LV", "lav", "latvian"),
    ("mk", "MK", "mkd", "macedonian"),
    ("ms", "MS", "msa", "malay"),
    ("nl", "NL", "nld", "dutch"),
    ("no", "NO", "nor", "norwegian"),
    ("pl", "PL", "pol", "polish"),
    ("pt", "PT", "por", "portuguese"),
    ("pt-br", "BR_PT", "", "brazilian_portuguese"),
    ("ro", "RO", "ron", "romanian"),
    ("ru", "RU", "rus", "russian"),
    ("sk", "SK", "slk", "slovak"),
    ("sl", "SL", "slv", "slovenian"),
    ("sq", "SQ", "sqi", "albanian"),
    ("sr", "SR", "srp", "serbian"),
    ("sv", "SV", "swe", "swedish"),
    ("th", "TH", "tha", "thai"),
    ("tr", "TR", "tur", "turkish"),
    ("uk", "UK", "ukr", "ukrainian"),
    ("vi", "VI", "vie", "vietnamese"),
    ("zh", "ZH", "zho", "chinese_bg_code"),
];

fn language(
    code: &str,
) -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    LANGUAGES.iter().find(|l| l.0 == code).or_else(|| {
        let (main, _) = code.split_once('-')?;
        LANGUAGES.iter().find(|l| l.0 == main)
    })
}

// ---- SubDL --------------------------------------------------------------------------------

/// The id in a SubDL download address such as `/subtitle/123-456.zip?api_key=…`. Only this is
/// kept: the address as sent carries the API key.
fn subdl_id(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let id = path.rsplit('/').next()?.strip_suffix(".zip")?;
    (!id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    .then(|| id.to_string())
}

fn subdl_hits(v: &Value, asked: &str) -> Vec<Found> {
    v.get("subtitles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let text = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("");
            let code = text("language");
            let lang = asked
                .split(',')
                .find(|a| language(a).is_some_and(|l| l.1.eq_ignore_ascii_case(code)))?;
            let release = Some(text("release_name"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| text("name").trim_end_matches(".zip"));
            let mut f = Found::new(
                Provider::SubDl,
                subdl_id(text("url"))?,
                lang.to_string(),
                release.to_string(),
            );
            f.hearing_impaired = d.get("hi").and_then(Value::as_bool).unwrap_or(false);
            f.fps = d.get("fps").and_then(Value::as_f64).filter(|f| *f > 0.0);
            Some(f)
        })
        .collect()
}

pub(crate) async fn subdl_search(
    c: &Config,
    w: &Wanted,
    langs: &str,
) -> Result<Vec<Found>, ApiError> {
    let codes: Vec<&str> = langs
        .split(',')
        .filter_map(|l| language(l).map(|l| l.1))
        .collect();
    if codes.is_empty() {
        return Ok(vec![]);
    }
    let base = c.base(SUBDL_API);
    let mut q: Vec<(&str, String)> = vec![
        ("api_key", c.api_key.clone()),
        ("languages", codes.join(",")),
        ("subs_per_page", "30".into()),
    ];
    if let Some(t) = w.tmdb {
        q.push(("tmdb_id", t.to_string()));
    } else if let Some(i) = &w.imdb {
        q.push(("imdb_id", i.clone()));
    } else {
        q.push(("film_name", w.name.clone()));
        if let (None, Some(y)) = (w.episode, w.year) {
            q.push(("year", y.to_string()));
        }
    }
    match w.episode {
        Some((s, e)) => {
            q.push(("type", "tv".into()));
            q.push(("season_number", s.to_string()));
            q.push(("episode_number", e.to_string()));
        }
        None => q.push(("type", "movie".into())),
    }
    let req = client()?.get(format!("{base}/api/v1/subtitles")).query(&q);
    let Some(res) = get(Provider::SubDl, base, "search", req).await? else {
        return Ok(vec![]);
    };
    let v = json(Provider::SubDl, res).await?;
    if v.get("status").and_then(Value::as_bool) == Some(false) {
        let why = v.get("error").and_then(Value::as_str).unwrap_or("");
        // "can't find movie or tv" is an ordinary empty answer
        if why.to_ascii_lowercase().contains("find") {
            return Ok(vec![]);
        }
        let why = why.replace(c.api_key.as_str(), "…");
        return Err(ApiError::bad_gateway(&format!("SubDL answered: {why}")));
    }
    Ok(subdl_hits(&v, langs))
}

// ---- Gestdown (television only, no key) ---------------------------------------------------

fn same_name(a: &str, b: &str) -> bool {
    let norm = tachyon_release_parser::normalize_title;
    norm(a) == norm(b)
}

/// The show in a Gestdown answer that is ours: same TVDB or TMDB id, else, for a show without
/// either on one side, the same name.
fn gestdown_show(v: &Value, w: &Wanted) -> Option<String> {
    let shows = v.get("shows")?.as_array()?;
    let num = |s: &Value, k: &str| s.get(k).and_then(Value::as_i64).filter(|n| *n > 0);
    let by_id = shows.iter().find(|s| {
        (w.tvdb.is_some() && num(s, "tvDbId") == w.tvdb)
            || (w.tmdb.is_some() && num(s, "tmdbId") == w.tmdb)
    });
    let by_name = || {
        shows.iter().find(|s| {
            let conflicting = (w.tvdb.is_some() && num(s, "tvDbId").is_some())
                || (w.tmdb.is_some() && num(s, "tmdbId").is_some());
            !conflicting
                && s.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| same_name(n, &w.name))
        })
    };
    by_id
        .or_else(by_name)?
        .get("id")?
        .as_str()
        .filter(|i| i.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(str::to_owned)
}

fn gestdown_hits(v: &Value, w: &Wanted, lang: &str) -> Vec<Found> {
    let Some((season, episode)) = w.episode else {
        return vec![];
    };
    v.get("matchingSubtitles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|d| d.get("completed").and_then(Value::as_bool) != Some(false))
        .filter_map(|d| {
            let path = d.get("downloadUri").and_then(Value::as_str)?;
            if !path.starts_with("/subtitles/download/")
                || !path
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "/-_".contains(c))
            {
                return None;
            }
            let version = d.get("version").and_then(Value::as_str).unwrap_or("");
            let mut release = format!(
                "{}.S{season:02}E{episode:02}",
                w.name.split_whitespace().collect::<Vec<_>>().join(".")
            );
            if !version.is_empty() {
                release = format!("{release}.{version}");
            }
            let mut f = Found::new(
                Provider::Gestdown,
                path.to_string(),
                lang.to_string(),
                release,
            );
            f.hearing_impaired = d
                .get("hearingImpaired")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            f.downloads = d.get("downloadCount").and_then(Value::as_i64);
            Some(f)
        })
        .collect()
}

pub(crate) async fn gestdown_search(
    c: &Config,
    w: &Wanted,
    langs: &str,
) -> Result<Vec<Found>, ApiError> {
    let Some((season, episode)) = w.episode else {
        return Ok(vec![]);
    };
    let base = c.base(GESTDOWN);
    let ask = |url: reqwest::Url| async move {
        let req = client()?.get(url);
        match get(Provider::Gestdown, base, "search", req).await? {
            Some(res) => json(Provider::Gestdown, res).await.map(Some),
            None => Ok::<_, ApiError>(None),
        }
    };
    let url = |parts: &[&str]| {
        let mut u = reqwest::Url::parse(base)
            .map_err(|_| ApiError::internal("the Gestdown address is not a URL"))?;
        u.path_segments_mut()
            .map_err(|_| ApiError::internal("the Gestdown address is not a URL"))?
            .pop_if_empty()
            .extend(parts);
        Ok::<_, ApiError>(u)
    };
    let mut show = None;
    if let Some(t) = w.tvdb {
        if let Some(v) = ask(url(&["shows", "external", "tvdb", &t.to_string()])?).await? {
            show = gestdown_show(&v, w);
        }
    }
    if show.is_none() {
        if let Some(v) = ask(url(&["shows", "search", &w.name])?).await? {
            show = gestdown_show(&v, w);
        }
    }
    let Some(show) = show else {
        return Ok(vec![]);
    };
    let mut out = Vec::new();
    for lang in langs.split(',') {
        let Some(code) = language(lang).map(|l| l.2).filter(|c| !c.is_empty()) else {
            continue;
        };
        let (s, e) = (season.to_string(), episode.to_string());
        if let Some(v) = ask(url(&["subtitles", "get", &show, &s, &e, code])?).await? {
            out.extend(gestdown_hits(&v, w, lang));
        }
    }
    Ok(out)
}

// ---- SubSource ----------------------------------------------------------------------------

/// The SubSource id of the title in a `movies/search` answer.
fn subsource_title(v: &Value, w: &Wanted, by_imdb: bool) -> Option<i64> {
    v.get("data")?
        .as_array()?
        .iter()
        .filter(|d| {
            let season = d.get("season").and_then(Value::as_i64);
            w.episode
                .zip(season)
                .is_none_or(|((s, _), have)| i64::from(s) == have)
        })
        .find(|d| {
            if by_imdb {
                return true;
            }
            let named = ["title", "alternateTitle"].iter().any(|k| {
                d.get(*k)
                    .and_then(Value::as_str)
                    .is_some_and(|n| same_name(n, &w.name))
            });
            // a show's year is that of its season, so only films are held to it
            let year = d.get("releaseYear").and_then(|y| {
                y.as_i64()
                    .or_else(|| y.as_str().and_then(|s| s.parse().ok()))
            });
            named
                && (w.episode.is_some() || w.year.zip(year).is_none_or(|(a, b)| i64::from(a) == b))
        })?
        .get("movieId")?
        .as_i64()
}

/// Whether a SubSource upload's release names say it covers the episode (itself, or as a pack
/// of its season).
fn covers(names: &[&str], (season, episode): (i32, i32)) -> bool {
    names.iter().any(|n| {
        let r = tachyon_release_parser::parse(n);
        r.season == u32::try_from(season).ok()
            && (r.episodes.is_empty()
                || r.episodes
                    .iter()
                    .any(|e| i64::from(*e) == i64::from(episode)))
    })
}

fn subsource_hits(v: &Value, w: &Wanted, asked: &str) -> Vec<Found> {
    v.get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let name = d.get("language").and_then(Value::as_str)?;
            let name = name.replace(' ', "_");
            let lang = asked
                .split(',')
                .find(|a| language(a).is_some_and(|l| l.3.eq_ignore_ascii_case(&name)))?;
            // forced (foreign parts only) subtitles are not what "find subtitles" means
            if d.get("foreignParts").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let names: Vec<&str> = match d.get("releaseInfo") {
                Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
                Some(Value::String(s)) => vec![s.as_str()],
                _ => vec![],
            };
            if w.episode.is_some_and(|e| !covers(&names, e)) {
                return None;
            }
            let mut f = Found::new(
                Provider::SubSource,
                d.get("subtitleId").and_then(Value::as_i64)?.to_string(),
                lang.to_string(),
                names.first().copied().unwrap_or("").to_string(),
            );
            f.hearing_impaired = d
                .get("hearingImpaired")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            f.downloads = d
                .get("downloads")
                .or_else(|| d.get("downloadCount"))
                .and_then(Value::as_i64);
            Some(f)
        })
        .collect()
}

pub(crate) async fn subsource_search(
    c: &Config,
    w: &Wanted,
    langs: &str,
) -> Result<Vec<Found>, ApiError> {
    let names: Vec<&str> = langs
        .split(',')
        .filter_map(|l| language(l).map(|l| l.3))
        .collect();
    if names.is_empty() {
        return Ok(vec![]);
    }
    let base = c.base(SUBSOURCE);
    let ask = |path: &'static str, q: Vec<(&'static str, String)>| async move {
        let req = client()?
            .get(format!("{base}/api/v1/{path}"))
            .header("X-API-Key", &c.api_key)
            .query(&q);
        match get(Provider::SubSource, base, "search", req).await? {
            Some(res) => json(Provider::SubSource, res).await.map(Some),
            None => Ok::<_, ApiError>(None),
        }
    };
    let season = w.episode.map(|(s, _)| ("season", s.to_string()));
    let mut title = None;
    if let Some(i) = &w.imdb {
        let mut q = vec![("searchType", "imdb".to_string()), ("imdb", i.clone())];
        q.extend(season.clone());
        if let Some(v) = ask("movies/search", q).await? {
            title = subsource_title(&v, w, true);
        }
    }
    if title.is_none() {
        let mut q = vec![
            ("searchType", "text".to_string()),
            ("q", w.name.to_lowercase()),
        ];
        q.extend(season);
        if let Some(v) = ask("movies/search", q).await? {
            title = subsource_title(&v, w, false);
        }
    }
    let Some(title) = title else {
        return Ok(vec![]);
    };
    let mut out = Vec::new();
    for name in names {
        let mut q = vec![
            ("movieId", title.to_string()),
            ("language", name.to_string()),
            ("limit", "100".to_string()),
        ];
        if let Some((s, e)) = w.episode {
            q.push(("seasonNumber", s.to_string()));
            q.push(("episodeNumber", e.to_string()));
        }
        if let Some(v) = ask("subtitles", q).await? {
            out.extend(subsource_hits(&v, w, langs));
        }
    }
    Ok(out)
}

// ---- download -----------------------------------------------------------------------------

/// The text of a subtitle found on SubDL, Gestdown or SubSource.
pub(crate) async fn download(
    c: &Config,
    f: &Found,
    episode: Option<(i32, i32)>,
) -> Result<String, ApiError> {
    let p = f.provider;
    let (base, req) = match p {
        Provider::SubDl => {
            let base = c.base(SUBDL_FILES);
            let req = client()?
                .get(format!("{base}/subtitle/{}.zip", f.id))
                .query(&[("api_key", &c.api_key)]);
            (base, req)
        }
        Provider::Gestdown => {
            let base = c.base(GESTDOWN);
            (base, client()?.get(format!("{base}{}", f.id)))
        }
        Provider::SubSource => {
            let base = c.base(SUBSOURCE);
            let req = client()?
                .get(format!("{base}/api/v1/subtitles/{}/download", f.id))
                .header("X-API-Key", &c.api_key);
            (base, req)
        }
        Provider::OpenSubtitles => {
            return Err(ApiError::internal("OpenSubtitles downloads elsewhere"))
        }
    };
    let gone = || ApiError::bad_gateway(&format!("{} no longer has that subtitle", p.name()));
    let res = get(p, base, "download", req).await?.ok_or_else(gone)?;
    let html = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/html"));
    // Gestdown answers with a web page once its own source's daily allowance is used up
    if html {
        let until = Utc::now() + chrono::Duration::hours(1);
        block(&format!("{} {base}", p.name()), "download", until);
        return Err(busy(p, until));
    }
    let bytes = body(p, res).await?;
    if bytes.is_empty() {
        return Err(gone());
    }
    match p {
        Provider::Gestdown => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        _ => extract(&bytes, episode, &f.release),
    }
}

/// The subtitle in a ZIP archive: for an episode, the file named for it; SRT before other
/// formats, and the largest of equals (the small ones are usually forced parts only).
pub(crate) fn extract(
    zipped: &[u8],
    episode: Option<(i32, i32)>,
    release: &str,
) -> Result<String, ApiError> {
    let unreadable = || {
        ApiError::bad_gateway(if zipped.starts_with(b"Rar!") {
            "that subtitle is packed as RAR, which Tachyon can't open. Pick another one."
        } else {
            "the subtitle archive could not be read. Pick another one."
        })
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zipped)).map_err(|_| unreadable())?;
    // (index, name, size, format rank)
    let mut files = Vec::new();
    for i in 0..zip.len().min(500) {
        let Ok(e) = zip.by_index(i) else { continue };
        let path = e.name().to_string();
        let name = path.rsplit('/').next().unwrap_or("").to_string();
        let lower = name.to_ascii_lowercase();
        let rank = match lower.rsplit_once('.').map(|(_, x)| x) {
            Some("srt") => 0,
            Some("ass" | "ssa" | "vtt") => 1,
            _ => continue,
        };
        if e.is_file() && !name.starts_with('.') && !path.starts_with("__MACOSX") {
            files.push((i, name, e.size(), rank));
        }
    }
    if let Some((season, ep)) = episode {
        let named: Vec<_> = files
            .iter()
            .map(|f| tachyon_release_parser::parse(&f.1))
            .collect();
        let matching: Vec<_> = files
            .iter()
            .zip(&named)
            .filter(|(_, r)| {
                r.episodes.iter().any(|e| i64::from(*e) == i64::from(ep))
                    && r.season.is_none_or(|s| i64::from(s) == i64::from(season))
            })
            .map(|(f, _)| f.clone())
            .collect();
        // a lone file with no episode in its name is the one asked for, unless it came from a pack
        let lone = files.len() == 1
            && named[0].episodes.is_empty()
            && !(tachyon_release_parser::parse(release).season.is_some()
                && tachyon_release_parser::parse(release).episodes.is_empty());
        if !matching.is_empty() {
            files = matching;
        } else if !lone {
            return Err(ApiError::bad_gateway(&format!(
                "that archive has no subtitle for S{season:02}E{ep:02}. Pick another one."
            )));
        }
    }
    files.sort_by(|a, b| a.3.cmp(&b.3).then(b.2.cmp(&a.2)).then(a.1.cmp(&b.1)));
    let Some(&(index, ..)) = files.first() else {
        return Err(ApiError::bad_gateway(
            "that archive has no subtitle Tachyon can show. Pick another one.",
        ));
    };
    let mut out = Vec::new();
    zip.by_index(index)
        .map_err(|_| unreadable())?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|_| unreadable())?;
    if out.len() > MAX_BYTES {
        return Err(ApiError::bad_gateway("the subtitle file is too big"));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

// ---- one list -----------------------------------------------------------------------------

/// A release name without a file extension or language suffix (`….en.srt`).
fn bare(release: &str) -> &str {
    let mut r = release.trim();
    while let Some((head, tail)) = r.rsplit_once('.') {
        let t = tail.to_ascii_lowercase();
        if ["srt", "zip", "mkv", "mp4", "avi", "en", "eng"].contains(&t.as_str()) {
            r = head;
        } else {
            break;
        }
    }
    r
}

fn squashed(release: &str) -> String {
    bare(release)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// How well a subtitle's release name fits the file being played: the same name, else the
/// same release group, source (BluRay, WEB…) and resolution.
fn fit(release: &str, file: &str) -> u32 {
    if release.is_empty() || file.is_empty() {
        return 0;
    }
    if squashed(release) == squashed(file) {
        return 100;
    }
    let (r, f) = (
        tachyon_release_parser::parse(bare(release)),
        tachyon_release_parser::parse(bare(file)),
    );
    let mut score = 0;
    if f.group.as_deref().is_some_and(|g| {
        bare(release)
            .split(|c: char| !c.is_alphanumeric())
            .any(|t| t.eq_ignore_ascii_case(g))
    }) {
        score += 4;
    }
    if r.source.is_some() && r.source == f.source {
        score += 2;
    }
    if r.resolution.is_some() && r.resolution == f.resolution {
        score += 1;
    }
    score
}

/// One list from every provider's results, best first: people-made before translated, the
/// closest release to the playing file (`file`, its name without folders), full subtitles
/// before hearing-impaired, then the most popular. Popularity is each provider's download count
/// against that provider's most downloaded result, on a log scale, so a provider with big
/// numbers doesn't bury the others; unknown counts sit in the middle. The same release in the
/// same language from two providers is listed once: the better placed one, or not the
/// `closed` provider (one that can't be downloaded from right now).
pub(crate) fn merge(found: Vec<Found>, file: &str, closed: Option<Provider>) -> Vec<Found> {
    let mut most: HashMap<Provider, i64> = HashMap::new();
    for f in &found {
        let m = most.entry(f.provider).or_insert(0);
        *m = (*m).max(f.downloads.unwrap_or(0));
    }
    let mut scored: Vec<(u32, f64, Found)> = found
        .into_iter()
        .map(|f| {
            let max = most.get(&f.provider).copied().unwrap_or(0);
            let popularity = match f.downloads {
                Some(d) if max > 0 => (d.max(0) as f64).ln_1p() / (max as f64).ln_1p(),
                _ => 0.5,
            };
            (fit(&f.release, file), popularity, f)
        })
        .collect();
    scored.sort_by(|(am, ap, a), (bm, bp, b)| {
        (a.machine_translated || a.ai_translated)
            .cmp(&(b.machine_translated || b.ai_translated))
            .then(bm.cmp(am))
            .then(a.hearing_impaired.cmp(&b.hearing_impaired))
            .then(bp.total_cmp(ap))
            .then(b.trusted.cmp(&a.trusted))
            .then(b.downloads.cmp(&a.downloads))
    });
    let key = |f: &Found| {
        let r = squashed(&f.release);
        (!r.is_empty()).then(|| {
            (
                r,
                f.language.to_ascii_lowercase(),
                f.hearing_impaired,
                f.machine_translated || f.ai_translated,
            )
        })
    };
    let open: HashSet<_> = scored
        .iter()
        .filter(|(.., f)| Some(f.provider) != closed)
        .filter_map(|(.., f)| key(f))
        .collect();
    let mut kept: HashMap<_, Provider> = HashMap::new();
    let mut numbers = HashSet::new();
    scored
        .into_iter()
        .map(|(.., f)| f)
        .filter(|f| {
            // apps key their lists on the number
            if !numbers.insert(f.number()) {
                return false;
            }
            let Some(k) = key(f) else { return true };
            if Some(f.provider) == closed && open.contains(&k) {
                return false;
            }
            *kept.entry(k).or_insert(f.provider) == f.provider
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn found(p: Provider, id: &str, release: &str, downloads: Option<i64>) -> Found {
        let mut f = Found::new(p, id.into(), "en".into(), release.into());
        f.downloads = downloads;
        f
    }

    fn ids(v: &[Found]) -> Vec<&str> {
        v.iter().map(|f| f.id.as_str()).collect()
    }

    #[test]
    fn providers_are_merged_and_ranked() {
        use Provider::*;
        let mut hi = found(SubSource, "hi", "Film.2010.HI", Some(999));
        hi.hearing_impaired = true;
        let mut mt = found(OpenSubtitles, "9", "Film.2010.MT", Some(9_000_000));
        mt.machine_translated = true;
        let list = merge(
            vec![
                mt,
                hi,
                found(OpenSubtitles, "1", "Film.2010.A", Some(100_000)),
                found(OpenSubtitles, "2", "Film.2010.B", Some(10)),
                found(SubSource, "low", "Film.2010.C", Some(2)),
                found(SubSource, "top", "Film.2010.D", Some(40)),
                found(SubDl, "unknown", "Film.2010.E", None),
                found(SubDl, "match", "Film.2010.1080p.BluRay.x264-GRP.en", None),
            ],
            "Film.2010.1080p.BluRay.x264-GRP.mkv",
            None,
        );
        // the matching release; then each provider's favourite before anyone's also-rans;
        // hearing-impaired after plain; translated last
        assert_eq!(
            ids(&list),
            ["match", "1", "top", "unknown", "low", "2", "hi", "9"]
        );
    }

    #[test]
    fn duplicates_across_providers_are_listed_once() {
        use Provider::*;
        let all = || {
            vec![
                found(OpenSubtitles, "1", "Film.2010.GRP", Some(50)),
                found(OpenSubtitles, "2", "Film.2010.GRP", Some(5)),
                found(SubDl, "a", "film 2010 grp", None),
                found(SubDl, "b", "", None),
                found(SubSource, "c", "", None),
            ]
        };
        assert_eq!(ids(&merge(all(), "", None)), ["1", "b", "c", "2"]);
        // out of OpenSubtitles downloads: the copy that can be had stays
        assert_eq!(ids(&merge(all(), "", Some(OpenSubtitles))), ["a", "b", "c"]);
    }

    #[test]
    fn numbers_identify_the_provider_without_new_apps() {
        use Provider::*;
        let os = found(OpenSubtitles, "1955012345", "", None);
        assert_eq!(os.number(), 1_955_012_345);
        assert_eq!(os.cache_key(Some((1, 2))), "1955012345");
        let a = found(SubDl, "3520139-8442783", "", None);
        let b = found(SubSource, "3520139-8442783", "", None);
        assert!(a.number() < 0 && a.number() > -(1i64 << 53));
        assert_ne!(a.number(), b.number());
        assert_ne!(a.cache_key(Some((2, 12))), a.cache_key(Some((2, 13))));
        remember(std::slice::from_ref(&a));
        assert_eq!(remembered(a.number()).unwrap().provider, SubDl);
        assert!(remembered(b.number()).is_none());
    }

    fn zipped(files: &[(&str, &str)]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(text.as_bytes()).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn the_right_subtitle_comes_out_of_an_archive() {
        let pack = zipped(&[
            ("readme.txt", "hello"),
            ("Show.S02E11.srt", "eleven"),
            ("subs/Show.S02E12.forced.srt", "f"),
            ("subs/Show.S02E12.srt", "twelve, all of it"),
            ("__MACOSX/Show.S02E12.srt", "junk junk junk junk junk junk"),
        ]);
        assert_eq!(
            extract(&pack, Some((2, 12)), "").unwrap(),
            "twelve, all of it"
        );
        assert!(extract(&pack, Some((2, 13)), "").is_err());
        let one = zipped(&[("english.srt", "only")]);
        assert_eq!(extract(&one, Some((2, 12)), "Show.S02E12").unwrap(), "only");
        assert_eq!(extract(&one, None, "Film").unwrap(), "only");
        assert!(extract(&zipped(&[("a.txt", "x")]), None, "").is_err());
        assert!(extract(b"Rar!....", None, "")
            .unwrap_err()
            .message
            .contains("RAR"));
        let big = "x".repeat(MAX_BYTES + 1);
        assert!(extract(&zipped(&[("big.srt", &big)]), None, "").is_err());
    }

    #[test]
    fn subdl_answers_are_read_without_keeping_the_key() {
        let v = json!({"status": true, "results": [{}], "subtitles": [{
            "release_name": "Seinfeld.S02E12.The Busboy.WEBDL-1080p-NTb.en", "name": "x.en.zip",
            "lang": "English", "author": "", "url": "/subtitle/3520139-8442783.zip?api_key=test-key",
            "season": 2, "episode": 12, "language": "EN", "framerate": 0, "fps": null, "hi": false,
            "episode_from": 12, "episode_end": 12, "full_season": false
        }], "totalPages": 4, "currentPage": 1});
        let h = subdl_hits(&v, "en");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].id, "3520139-8442783");
        assert_eq!((h[0].language.as_str(), h[0].downloads), ("en", None));
        assert!(!format!("{h:?}").contains("test-key"));
        assert_eq!(subdl_id("/subtitle/../x.txt"), None);
    }

    #[test]
    fn gestdown_finds_the_show_and_reads_its_subtitles() {
        let shows = json!({"shows": [{"id": "7jeml7j8gDQqmW6vljm71e", "name": "Seinfeld",
            "nbSeasons": 9, "seasons": [1, 2], "tvDbId": 79169, "tmdbId": 1400, "slug": "seinfeld"}]});
        let mut w = Wanted {
            name: "Seinfeld".into(),
            tmdb: Some(1400),
            episode: Some((2, 12)),
            ..Wanted::default()
        };
        assert_eq!(
            gestdown_show(&shows, &w).as_deref(),
            Some("7jeml7j8gDQqmW6vljm71e")
        );
        // another show of the same name is not ours
        w.tmdb = Some(1);
        assert_eq!(gestdown_show(&shows, &w), None);
        let v = json!({"episode": {"season": 2, "number": 12, "title": "The Busboy"}, "matchingSubtitles": [
            {"subtitleId": "ab-1", "version": "NTb", "completed": true, "hearingImpaired": true, "downloadUri": "/subtitles/download/ab-1", "downloadCount": 7},
            {"version": "X", "completed": false, "downloadUri": "/subtitles/download/ab-2"},
            {"version": "Y", "downloadUri": "https://elsewhere.invalid/x"}
        ]});
        let h = gestdown_hits(&v, &w, "en");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].release, "Seinfeld.S02E12.NTb");
        assert_eq!((h[0].downloads, h[0].hearing_impaired), (Some(7), true));
    }

    #[test]
    fn subsource_answers_are_read() {
        let w = Wanted {
            name: "Seinfeld".into(),
            episode: Some((2, 12)),
            ..Wanted::default()
        };
        let titles = json!({"success": true, "data": [
            {"movieId": 5, "title": "Seinfeld", "season": 1, "releaseYear": 1989},
            {"movieId": 6, "title": "Seinfeld", "season": 2, "releaseYear": 1991}
        ]});
        assert_eq!(subsource_title(&titles, &w, false), Some(6));
        let v = json!({"success": true, "data": [
            {"subtitleId": 11, "language": "english", "releaseInfo": ["Seinfeld.S02E12.DVDRip"], "hearingImpaired": false, "downloads": 30},
            {"subtitleId": 12, "language": "english", "releaseInfo": ["Seinfeld.S02.Complete.DVDRip"]},
            {"subtitleId": 13, "language": "english", "releaseInfo": ["Seinfeld.S02E11"]},
            {"subtitleId": 14, "language": "french", "releaseInfo": ["Seinfeld.S02E12"]},
            {"subtitleId": 15, "language": "english", "releaseInfo": ["Seinfeld.S02E12"], "foreignParts": true}
        ]});
        let h = subsource_hits(&v, &w, "en");
        assert_eq!(ids(&h), ["11", "12"]);
        assert_eq!(h[0].downloads, Some(30));
    }

    #[test]
    fn a_refusal_lasts_as_long_as_the_provider_says() {
        let now = DateTime::parse_from_rfc3339("2027-01-02T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let secs = |a, r, b| (reset_time(a, r, b, now) - now).num_seconds();
        assert_eq!(secs(Some("30"), None, ""), 30);
        assert_eq!(secs(None, Some("2027-01-02T10:05:00Z"), ""), 300);
        assert_eq!(secs(None, None, r#"{"retryAfter": 12}"#), 12);
        assert_eq!(secs(None, None, "daily limit reached"), 3600);
        assert_eq!(secs(None, None, ""), 60);
        block(
            "http://busy.invalid",
            "search",
            Utc::now() + chrono::Duration::hours(1),
        );
        assert!(blocked("http://busy.invalid", "search").is_some());
        assert!(blocked("http://busy.invalid", "download").is_none());
    }

    /// Against the real services: `SUBDL_KEY=... cargo test -p tachyon-api --lib live_providers -- --ignored`.
    /// Not run in CI (it needs the network and a key).
    #[tokio::test]
    #[ignore]
    async fn live_providers() {
        let w = Wanted {
            episode: Some((2, 12)),
            name: "Seinfeld".into(),
            year: Some(1989),
            tmdb: Some(1400),
            imdb: Some("tt0098904".into()),
            tvdb: Some(79169),
        };
        let gest = Config::default();
        let got = gestdown_search(&gest, &w, "en")
            .await
            .expect("gestdown search");
        eprintln!(
            "gestdown: {} hits, first {:?}",
            got.len(),
            got.first().map(|f| &f.release)
        );
        if let Some(f) = got.first() {
            let srt = download(&gest, f, w.episode)
                .await
                .expect("gestdown download");
            assert!(srt.contains("-->"), "gestdown gave a subtitle");
        }
        if let Ok(key) = std::env::var("SUBDL_KEY") {
            let c = Config {
                enabled: Some(true),
                api_key: key,
                base_url: String::new(),
            };
            let got = subdl_search(&c, &w, "en").await.expect("subdl search");
            eprintln!(
                "subdl: {} hits, first {:?}",
                got.len(),
                got.first().map(|f| &f.release)
            );
            assert!(!got.is_empty());
            assert!(
                got.iter().all(|f| !f.id.contains("api_key")),
                "the key never ends up in an id"
            );
            let srt = download(&c, &got[0], w.episode)
                .await
                .expect("subdl download");
            assert!(srt.contains("-->"), "subdl gave a subtitle");
            let film = Wanted {
                name: "Inception".into(),
                year: Some(2010),
                tmdb: Some(27205),
                imdb: Some("tt1375666".into()),
                ..Default::default()
            };
            let got = subdl_search(&c, &film, "en")
                .await
                .expect("subdl film search");
            eprintln!("subdl film: {} hits", got.len());
            assert!(!got.is_empty());
        }
    }
}
