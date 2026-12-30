//! Link previews: what iMessage, Discord, WhatsApp and the like show for a shared Tachyon link.
//!
//! A shared link (`/title/<id>`, `/party/<code>`) opens the web app. Those chat apps never sign in,
//! so they read the page's head: this module answers the web app's `index.html` for those two
//! routes with Open Graph and Twitter card tags added, and serves the 1200x630 card they point to
//! (`/api/v1/share/title/<id>/card.jpg`, drawn by `tachyon_poster::card`).
//!
//! These routes are public, so they are careful about what they say:
//!
//! - Only a film or a show (an episode or season speaks for its show) that is not hidden and has
//!   a known age rating below 18 gets its own card: its name, year, genres, score, short synopsis,
//!   poster, director and top cast, which is what TMDB shows anyone. Everything else (a missing
//!   title, one hidden by language rules, an adult or unrated one, a stopped feature, a bad link)
//!   gets the same plain Tachyon card, byte for byte, so the answer does not tell them apart.
//! - Title ids are counted up from 1, so a link's id is guessable. The admin setting
//!   `link_previews` (on by default) turns the cards off entirely, and each address may ask for
//!   only so many pages and cards a minute. Over that, the page is still the web app, just
//!   without the tags.
//! - Every value placed in a tag is HTML-escaped, and artwork comes only from the server's own
//!   store: nothing is fetched from another site while drawing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{FromRef, Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tachyon_catalog::{TitleId, TitleKind};
use tachyon_poster::card::{generic_jpeg, render_jpeg, Card};

use crate::admin::ClientInfo;
use crate::ApiState;

/// Pages and cards one address may ask for in a minute.
const PER_MINUTE: u32 = 90;
/// Cards drawn at once.
const RENDER_SLOTS: usize = 2;
/// What the card cache keeps: this many cards, this many bytes.
const CACHE_CARDS: usize = 64;
const CACHE_BYTES: usize = 16 * 1024 * 1024;
/// The oldest age rating that still gets a preview of its own (R, TV-MA).
const MAX_PUBLIC_AGE: i32 = 17;

// ---- routes --------------------------------------------------------------------------------

/// The cards, under `/api/v1`: no sign-in.
pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/share/card.jpg", get(generic_card))
        .route("/share/title/:id/card.jpg", get(title_card))
        .route("/share/party/:code/card.jpg", get(party_card))
}

#[derive(Clone)]
struct PageState {
    api: ApiState,
    index: PathBuf,
}

impl FromRef<PageState> for ApiState {
    fn from_ref(s: &PageState) -> ApiState {
        s.api.clone()
    }
}

/// The web app's `/title/<id>` and `/party/<code>` pages, with the preview tags in their head.
/// `web_dir` is the folder holding the built web app.
pub fn pages<S: Clone + Send + Sync + 'static>(api: ApiState, web_dir: PathBuf) -> Router<S> {
    Router::new()
        .route("/title/:id", get(title_page))
        .route("/party/:code", get(party_page))
        .with_state(PageState {
            api,
            index: web_dir.join("index.html"),
        })
}

// ---- what a link may say -------------------------------------------------------------------

/// What a title's card and tags say, and which of the store's images it is drawn from.
#[derive(Debug, Clone)]
struct Preview {
    card: Card,
    og_type: &'static str,
    title: String,
    description: String,
    poster_key: Option<String>,
    backdrop_key: Option<String>,
}

impl Preview {
    /// Changes when anything the card shows changes: the card's ETag and its cache key.
    fn version(&self) -> String {
        let c = &self.card;
        let mut h = Sha256::new();
        for part in [
            c.label.as_str(),
            &c.title,
            &c.synopsis,
            &c.directed_by,
            &c.starring,
            &c.facts.join("|"),
            &c.genres.join("|"),
            &format!("{:?}", c.rating),
            self.poster_key.as_deref().unwrap_or(""),
            self.backdrop_key.as_deref().unwrap_or(""),
        ] {
            h.update(part.as_bytes());
            h.update([0]);
        }
        hex::encode(&h.finalize()[..8])
    }
}

/// The facts a title's preview is made from.
#[derive(Debug, Default)]
struct Facts {
    show: bool,
    together: bool,
    name: String,
    year: Option<i32>,
    overview: Option<String>,
    rating: Option<f64>,
    genres: Vec<String>,
    certification: Option<String>,
    runtime_ms: Option<i64>,
    seasons: i64,
    episodes: i64,
    directors: Vec<String>,
    cast: Vec<String>,
    poster_url: Option<String>,
    backdrop_url: Option<String>,
}

fn runtime(ms: i64) -> Option<String> {
    let min = ms / 60_000;
    if min <= 0 {
        return None;
    }
    Some(match (min / 60, min % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    })
}

fn plural(n: i64, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// The first `n` characters of `s`, cut at a word with an ellipsis when there is more.
fn clip(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        return s;
    }
    let cut: String = s.chars().take(n).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(a, _)| a);
    format!("{}…", cut.trim_end_matches([',', ';', ':', '.', '-', ' ']))
}

fn names(v: &[String], n: usize) -> String {
    v.iter()
        .filter(|s| !s.trim().is_empty())
        .take(n)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ")
}

fn build(f: Facts) -> Preview {
    let mut facts: Vec<String> = Vec::new();
    if let Some(y) = f.year.filter(|y| *y > 0) {
        facts.push(y.to_string());
    }
    if f.show {
        if f.seasons > 0 {
            facts.push(plural(f.seasons, "season"));
        }
        if f.episodes > 0 {
            facts.push(plural(f.episodes, "episode"));
        }
    } else if let Some(r) = f.runtime_ms.and_then(runtime) {
        facts.push(r);
    }
    if let Some(c) = f
        .certification
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
    {
        facts.push(c.chars().take(12).collect());
    }
    let rating = f
        .rating
        .filter(|r| *r > 0.0)
        .map(|r| (r * 10.0).round() as f32 / 10.0);
    let synopsis = f
        .overview
        .as_deref()
        .map(|o| clip(o, 320))
        .unwrap_or_default();
    let label = if f.together {
        "Watch together"
    } else if f.show {
        "Show"
    } else {
        "Movie"
    };
    let card = Card {
        label: label.into(),
        title: f.name.clone(),
        rating,
        facts,
        genres: f.genres.iter().take(3).cloned().collect(),
        synopsis,
        directed_by: names(&f.directors, 2),
        starring: names(&f.cast, 3),
    };
    // the line a chat app shows under the title
    let mut line: Vec<String> = Vec::new();
    if let Some(r) = rating {
        line.push(format!("★ {r:.1}"));
    }
    line.extend(card.facts.iter().cloned());
    if !card.genres.is_empty() {
        line.push(card.genres.join(", "));
    }
    let line = line.join(" · ");
    let description = match (line.is_empty(), card.synopsis.is_empty()) {
        (false, false) => format!("{line}. {}", clip(&card.synopsis, 200)),
        (false, true) => line,
        (true, false) => clip(&card.synopsis, 240),
        (true, true) => "Watch it on Tachyon.".to_owned(),
    };
    let title = match (f.together, f.year) {
        (true, _) => format!("Watch {} together on Tachyon", f.name),
        (false, Some(y)) if y > 0 => format!("{} ({y})", f.name),
        _ => f.name.clone(),
    };
    Preview {
        og_type: if f.show {
            "video.tv_show"
        } else {
            "video.movie"
        },
        title,
        description,
        poster_key: f.poster_url.as_deref().and_then(art_key),
        backdrop_key: f.backdrop_url.as_deref().and_then(art_key),
        card,
    }
}

/// The store key in one of our own artwork addresses; none for a picture hosted elsewhere.
fn art_key(url: &str) -> Option<String> {
    tachyon_metadata::art::key_from_url(url).map(str::to_owned)
}

async fn enabled(st: &ApiState) -> bool {
    crate::admin::setting(&st.catalog, "link_previews")
        .await
        .as_bool()
        .unwrap_or(true)
}

fn strings(meta: &Value, k: &str) -> Vec<String> {
    meta.get(k)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The preview of title `id`, or None when it may not have one (see the module notes).
async fn load_title(st: &ApiState, id: i64, together: bool) -> Option<Preview> {
    if !enabled(st).await {
        return None;
    }
    let pool = st.catalog.pool();
    let asked = st.catalog.title(TitleId(id)).await.ok()??;
    // a season or an episode speaks for its show
    let mut t = asked.clone();
    for _ in 0..3 {
        if !matches!(t.kind, TitleKind::Season | TitleKind::Episode) {
            break;
        }
        t = st.catalog.title(t.parent_id?).await.ok()??;
    }
    if !matches!(t.kind, TitleKind::Movie | TitleKind::Show) {
        return None;
    }
    let hidden: Vec<bool> = sqlx::query_scalar("SELECT lang_hidden FROM titles WHERE id = ANY($1)")
        .bind(vec![asked.id.0, t.id.0])
        .fetch_all(pool)
        .await
        .ok()?;
    if hidden.iter().any(|h| *h) {
        return None;
    }
    // a known age rating, below 18: unrated and adult titles stay private
    if crate::parental::filter_ids(pool, &[asked.id.0, t.id.0], MAX_PUBLIC_AGE)
        .await
        .ok()?
        .len()
        < if asked.id == t.id { 1 } else { 2 }
    {
        return None;
    }
    let show = t.kind == TitleKind::Show;
    let meta = &t.metadata;
    let (seasons, episodes) = if show {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT (SELECT count(*) FROM titles s WHERE s.parent_id = $1 AND s.season_number > 0),
                    (SELECT count(*) FROM titles s JOIN titles e ON e.parent_id = s.id WHERE s.parent_id = $1)",
        )
        .bind(t.id.0)
        .fetch_one(pool)
        .await
        .ok()?
    } else {
        (0, 0)
    };
    let runtime_ms = if show {
        None
    } else {
        sqlx::query_scalar::<_, Option<i64>>(
            "SELECT coalesce((SELECT max(f.duration_ms) FROM files f WHERE f.title_id = $1 AND f.state = 'available'),
                             (SELECT (metadata->>'runtimeMs')::bigint FROM titles WHERE id = $1))",
        )
        .bind(t.id.0)
        .fetch_one(pool)
        .await
        .ok()?
    };
    let credits: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT p.name, c.role, c.job FROM credits c JOIN people p ON p.id = c.person_id
         WHERE c.title_id = $1 ORDER BY (c.role <> 'cast'), c.position, c.id",
    )
    .bind(t.id.0)
    .fetch_all(pool)
    .await
    .ok()?;
    let directors: Vec<String> = credits
        .iter()
        .filter(|(_, role, job)| role == "director" || job.as_deref() == Some("Director"))
        .map(|(n, _, _)| n.clone())
        .collect();
    let mut cast: Vec<String> = credits
        .iter()
        .filter(|(_, role, _)| role == "cast")
        .map(|(n, _, _)| n.clone())
        .collect();
    if cast.is_empty() {
        // titles enriched before people existed keep their cast in the metadata
        cast = meta
            .get("cast")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.get("name")?.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
    }
    let str_of = |k: &str| meta.get(k).and_then(Value::as_str).map(str::to_owned);
    Some(build(Facts {
        show,
        together,
        name: t.name.clone(),
        year: t.year,
        overview: t
            .overview
            .as_deref()
            .and_then(tachyon_media::richtext::describe_plain),
        rating: meta.get("rating").and_then(Value::as_f64),
        genres: strings(meta, "genres"),
        certification: str_of("contentRating"),
        runtime_ms,
        seasons,
        episodes,
        directors,
        cast,
        poster_url: str_of("poster"),
        backdrop_url: str_of("backdrop"),
    }))
}

/// What title `id`'s preview says, as JSON, for tests that run the queries against real rows.
#[doc(hidden)]
pub async fn preview_for_test(st: &ApiState, id: i64) -> Option<Value> {
    let p = load_title(st, id, false).await?;
    Some(serde_json::json!({
        "title": p.title,
        "description": p.description,
        "label": p.card.label,
        "rating": p.card.rating,
        "facts": p.card.facts,
        "genres": p.card.genres,
        "directedBy": p.card.directed_by,
        "starring": p.card.starring,
        "synopsis": p.card.synopsis,
        "posterKey": p.poster_key,
    }))
}

/// The title a watch party is playing, as a preview, when the party exists and plays a title.
async fn load_party(st: &ApiState, code: &str) -> Option<Preview> {
    let code = norm_code(code)?;
    let title: Option<i64> = sqlx::query_scalar(
        "SELECT title_id FROM watch_parties WHERE code = $1 AND title_id IS NOT NULL",
    )
    .bind(&code)
    .fetch_optional(st.catalog.pool())
    .await
    .ok()??;
    load_title(st, title?, true).await
}

/// A party code as typed: six letters and digits, upper case.
fn norm_code(code: &str) -> Option<String> {
    let c: String = code
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase();
    (c.len() == 6).then_some(c)
}

// ---- limits and the cache ------------------------------------------------------------------

/// Whether this address may ask again: `PER_MINUTE` a minute, counted in memory.
fn allowed(ci: &ClientInfo) -> bool {
    static SEEN: OnceLock<Mutex<HashMap<String, (Instant, u32)>>> = OnceLock::new();
    let mut seen = SEEN
        .get_or_init(Default::default)
        .lock()
        .expect("preview limiter");
    let now = Instant::now();
    if seen.len() > 4096 {
        seen.retain(|_, (at, _)| now.duration_since(*at) < Duration::from_secs(60));
    }
    let e = seen
        .entry(ci.ip.clone().unwrap_or_else(|| "unknown".into()))
        .or_insert((now, 0));
    if now.duration_since(e.0) >= Duration::from_secs(60) {
        *e = (now, 0);
    }
    e.1 += 1;
    e.1 <= PER_MINUTE
}

#[derive(Default)]
struct CardCache {
    cards: HashMap<String, (u64, Arc<Vec<u8>>)>,
    bytes: usize,
    clock: u64,
}

fn cache() -> &'static Mutex<CardCache> {
    static C: OnceLock<Mutex<CardCache>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn cached(key: &str) -> Option<Arc<Vec<u8>>> {
    let mut c = cache().lock().expect("card cache");
    c.clock += 1;
    let now = c.clock;
    c.cards.get_mut(key).map(|e| {
        e.0 = now;
        e.1.clone()
    })
}

fn remember(key: String, bytes: Arc<Vec<u8>>) {
    let mut c = cache().lock().expect("card cache");
    c.clock += 1;
    let now = c.clock;
    c.bytes += bytes.len();
    if let Some((_, old)) = c.cards.insert(key, (now, bytes)) {
        c.bytes -= old.len();
    }
    while c.cards.len() > CACHE_CARDS || c.bytes > CACHE_BYTES {
        let Some(oldest) = c
            .cards
            .iter()
            .min_by_key(|(_, (t, _))| *t)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        if let Some((_, gone)) = c.cards.remove(&oldest) {
            c.bytes -= gone.len();
        }
    }
}

fn generic_bytes() -> Arc<Vec<u8>> {
    static G: OnceLock<Arc<Vec<u8>>> = OnceLock::new();
    G.get_or_init(|| Arc::new(generic_jpeg())).clone()
}

const GENERIC_ETAG: &str = "\"generic-1\"";

/// The card's picture: cached, else drawn (a couple at a time) from the store's artwork.
async fn card_bytes(st: &ApiState, p: &Preview) -> Arc<Vec<u8>> {
    let key = p.version();
    if let Some(hit) = cached(&key) {
        return hit;
    }
    static SLOTS: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    let slots = SLOTS
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(RENDER_SLOTS)))
        .clone();
    let _slot = slots.acquire().await.expect("semaphore open");
    if let Some(hit) = cached(&key) {
        return hit;
    }
    let art = |k: Option<String>, w: u32| {
        let store = st.art.clone();
        async move {
            let (store, k) = (store?, k?);
            store.variant(&k, Some(w)).await.ok().map(|v| v.bytes)
        }
    };
    let poster = art(p.poster_key.clone(), 480).await;
    let backdrop = art(p.backdrop_key.clone(), 320).await;
    let card = p.card.clone();
    let bytes = tokio::task::spawn_blocking(move || {
        render_jpeg(&card, poster.as_deref(), backdrop.as_deref())
    })
    .await
    .map(Arc::new)
    .unwrap_or_else(|_| generic_bytes());
    remember(key, bytes.clone());
    bytes
}

// ---- answers -------------------------------------------------------------------------------

fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|inm| {
            inm.split(',')
                .any(|t| t.trim().trim_start_matches("W/") == etag || t.trim() == "*")
        })
}

fn jpeg(etag: &str, headers: &HeaderMap, bytes: impl FnOnce() -> Arc<Vec<u8>>) -> Response {
    let h = [
        (header::CACHE_CONTROL, "public, max-age=3600".to_owned()),
        (header::ETAG, etag.to_owned()),
    ];
    if etag_matches(headers, etag) {
        return (StatusCode::NOT_MODIFIED, h).into_response();
    }
    let body = bytes().as_ref().clone();
    ([(header::CONTENT_TYPE, "image/jpeg".to_owned())], h, body).into_response()
}

fn slow_down() -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, HeaderValue::from_static("60"))],
        "too many requests",
    )
        .into_response()
}

async fn generic_card(headers: HeaderMap) -> Response {
    jpeg(GENERIC_ETAG, &headers, generic_bytes)
}

async fn answer_card(
    st: &ApiState,
    ci: &ClientInfo,
    headers: &HeaderMap,
    preview: impl std::future::Future<Output = Option<Preview>>,
) -> Response {
    if !allowed(ci) {
        return slow_down();
    }
    match preview.await {
        None => jpeg(GENERIC_ETAG, headers, generic_bytes),
        Some(p) => {
            let etag = format!("\"{}\"", p.version());
            if etag_matches(headers, &etag) {
                return jpeg(&etag, headers, generic_bytes);
            }
            let bytes = card_bytes(st, &p).await;
            jpeg(&etag, headers, || bytes)
        }
    }
}

async fn title_card(
    State(st): State<ApiState>,
    ci: ClientInfo,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let p = async {
        let id: i64 = id.parse().ok()?;
        load_title(&st, id, false).await
    };
    answer_card(&st, &ci, &headers, p).await
}

async fn party_card(
    State(st): State<ApiState>,
    ci: ClientInfo,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> Response {
    answer_card(&st, &ci, &headers, load_party(&st, &code)).await
}

// ---- the pages -----------------------------------------------------------------------------

/// `&`, `<`, `>`, `"` and `'` made safe for text and attribute values.
fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c if c.is_control() => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

/// The address the page was asked for at, e.g. `https://tv.example.com`: the saved public URL,
/// else the request's own host (only plain host names, so nothing can be slipped into a tag).
async fn base_url(st: &ApiState, headers: &HeaderMap) -> Option<String> {
    if let Some(u) = st.public_url().await {
        return Some(u.trim_end_matches('/').to_owned());
    }
    let host = headers.get(header::HOST)?.to_str().ok()?.trim();
    let plain = !host.is_empty()
        && host.len() <= 255
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'));
    if !plain {
        return None;
    }
    let https = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|p| p.eq_ignore_ascii_case("https"));
    Some(format!("{}://{host}", if https { "https" } else { "http" }))
}

struct Tags<'a> {
    og_type: &'a str,
    title: &'a str,
    description: &'a str,
    url: &'a str,
    image: &'a str,
    alt: &'a str,
}

/// The `<meta>` tags for a head. Every value is escaped here.
fn tags(t: &Tags) -> String {
    let (title, desc, url, image, alt) = (
        esc(t.title),
        esc(t.description),
        esc(t.url),
        esc(t.image),
        esc(t.alt),
    );
    let og_type = esc(t.og_type);
    format!(
        "    <meta name=\"description\" content=\"{desc}\" />\n\
         \x20   <meta property=\"og:site_name\" content=\"Tachyon\" />\n\
         \x20   <meta property=\"og:type\" content=\"{og_type}\" />\n\
         \x20   <meta property=\"og:title\" content=\"{title}\" />\n\
         \x20   <meta property=\"og:description\" content=\"{desc}\" />\n\
         \x20   <meta property=\"og:url\" content=\"{url}\" />\n\
         \x20   <meta property=\"og:image\" content=\"{image}\" />\n\
         \x20   <meta property=\"og:image:type\" content=\"image/jpeg\" />\n\
         \x20   <meta property=\"og:image:width\" content=\"1200\" />\n\
         \x20   <meta property=\"og:image:height\" content=\"630\" />\n\
         \x20   <meta property=\"og:image:alt\" content=\"{alt}\" />\n\
         \x20   <meta name=\"twitter:card\" content=\"summary_large_image\" />\n\
         \x20   <meta name=\"twitter:title\" content=\"{title}\" />\n\
         \x20   <meta name=\"twitter:description\" content=\"{desc}\" />\n\
         \x20   <meta name=\"twitter:image\" content=\"{image}\" />\n\
         \x20   <meta name=\"twitter:image:alt\" content=\"{alt}\" />\n"
    )
}

/// `html` with `tags` added to its head and `title` as its page title.
fn inject(html: &str, tags: &str, title: &str) -> String {
    let html = html.replacen(
        "<title>Tachyon</title>",
        &format!("<title>{}</title>", esc(title)),
        1,
    );
    match html.find("</head>") {
        Some(i) => format!("{}{}{}", &html[..i], tags, &html[i..]),
        None => html,
    }
}

async fn page(
    st: &PageState,
    ci: &ClientInfo,
    headers: &HeaderMap,
    path: String,
    image_path: String,
    preview: impl std::future::Future<Output = Option<Preview>>,
) -> Response {
    let Ok(html) = tokio::fs::read_to_string(&st.index).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut out = html.clone();
    if enabled(&st.api).await && allowed(ci) {
        if let Some(base) = base_url(&st.api, headers).await {
            let p = preview.await;
            let url = format!("{base}{path}");
            out = match &p {
                Some(p) => {
                    let image = format!("{base}{image_path}?v={}", p.version());
                    inject(
                        &html,
                        &tags(&Tags {
                            og_type: p.og_type,
                            title: &p.title,
                            description: &p.description,
                            url: &url,
                            image: &image,
                            alt: &p.title,
                        }),
                        &p.title,
                    )
                }
                None => inject(
                    &html,
                    &tags(&Tags {
                        og_type: "website",
                        title: "Tachyon",
                        description: "Open this link in Tachyon to watch.",
                        url: &url,
                        image: &format!("{base}/api/v1/share/card.jpg"),
                        alt: "Tachyon",
                    }),
                    "Tachyon",
                ),
            };
        }
    }
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        out,
    )
        .into_response()
}

async fn title_page(
    State(st): State<PageState>,
    ci: ClientInfo,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let n: Option<i64> = id.parse().ok().filter(|n| *n > 0);
    let p = async {
        match n {
            Some(n) => load_title(&st.api, n, false).await,
            None => None,
        }
    };
    page(
        &st,
        &ci,
        &headers,
        format!("/title/{}", n.unwrap_or(0)),
        format!("/api/v1/share/title/{}/card.jpg", n.unwrap_or(0)),
        p,
    )
    .await
}

async fn party_page(
    State(st): State<PageState>,
    ci: ClientInfo,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> Response {
    let code = norm_code(&code).unwrap_or_default();
    let p = load_party(&st.api, &code);
    page(
        &st,
        &ci,
        &headers,
        format!("/party/{code}"),
        format!("/api/v1/share/party/{code}/card.jpg"),
        p,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie() -> Facts {
        Facts {
            name: "Tom & Jerry <script>alert(1)</script> \"Quoted\"".into(),
            year: Some(2015),
            overview: Some("A long   story.\n".repeat(40)),
            rating: Some(7.44),
            genres: vec![
                "Drama".into(),
                "Comedy".into(),
                "War".into(),
                "Extra".into(),
            ],
            certification: Some("R".into()),
            runtime_ms: Some((2 * 60 + 47) * 60_000),
            directors: vec!["Ridley Scott".into()],
            cast: vec!["A".into(), "B".into(), "C".into(), "D".into()],
            poster_url: Some(format!("/api/v1/art/{}", "a".repeat(40))),
            ..Facts::default()
        }
    }

    #[test]
    fn a_film_says_what_the_card_shows() {
        let p = build(movie());
        assert_eq!(p.card.label, "Movie");
        assert_eq!(p.card.rating, Some(7.4));
        assert_eq!(p.card.facts, ["2015", "2h 47m", "R"]);
        assert_eq!(p.card.genres, ["Drama", "Comedy", "War"]);
        assert_eq!(p.card.starring, "A, B, C");
        assert_eq!(p.card.directed_by, "Ridley Scott");
        assert_eq!(p.og_type, "video.movie");
        assert!(p
            .description
            .starts_with("★ 7.4 · 2015 · 2h 47m · R · Drama, Comedy, War. A long story."));
        assert!(p.description.chars().count() < 300, "{}", p.description);
        assert!(p.title.ends_with("(2015)"));
        assert_eq!(p.poster_key.as_deref(), Some("a".repeat(40).as_str()));
        assert_eq!(p.backdrop_key, None);
    }

    #[test]
    fn a_show_counts_seasons_and_episodes_instead_of_a_runtime() {
        let p = build(Facts {
            show: true,
            seasons: 1,
            episodes: 8,
            runtime_ms: Some(3_600_000),
            ..movie()
        });
        assert_eq!(p.card.label, "Show");
        assert_eq!(p.card.facts, ["2015", "1 season", "8 episodes", "R"]);
        assert_eq!(p.og_type, "video.tv_show");
    }

    #[test]
    fn a_party_names_the_title_and_leaves_out_what_is_missing() {
        let p = build(Facts {
            together: true,
            name: "Heat".into(),
            ..Facts::default()
        });
        assert_eq!(p.card.label, "Watch together");
        assert_eq!(p.title, "Watch Heat together on Tachyon");
        assert!(
            p.card.facts.is_empty() && p.card.directed_by.is_empty() && p.card.starring.is_empty()
        );
        assert_eq!(p.description, "Watch it on Tachyon.");
        // a picture hosted elsewhere is not ours to draw
        let p = build(Facts {
            poster_url: Some("https://image.example/p.jpg".into()),
            ..Facts::default()
        });
        assert_eq!(p.poster_key, None);
    }

    #[test]
    fn every_value_in_the_tags_is_escaped() {
        let p = build(movie());
        let t = tags(&Tags {
            og_type: p.og_type,
            title: &p.title,
            description: "\"><script>x</script>",
            url: "http://h/title/1?a=1&b=2",
            image: "http://h/i.jpg?v=\"x",
            alt: "'",
        });
        assert!(!t.contains("<script"), "{t}");
        assert!(t.contains("Tom &amp; Jerry &lt;script&gt;"));
        assert!(t.contains("&quot;Quoted&quot;"));
        assert!(t.contains("title/1?a=1&amp;b=2"));
        assert!(t.contains("&#39;"));
        for k in [
            "og:title",
            "og:description",
            "og:image",
            "og:url",
            "og:type",
            "og:site_name",
            "twitter:card\" content=\"summary_large_image",
        ] {
            assert!(t.contains(k), "{k}");
        }
        assert!(
            t.contains("og:image:width\" content=\"1200\"")
                && t.contains("og:image:height\" content=\"630\"")
        );
    }

    #[test]
    fn tags_go_into_the_head_and_the_title_is_replaced() {
        let html = "<html><head><title>Tachyon</title></head><body></body></html>";
        let out = inject(html, "<meta a>", "Heat <1995>");
        assert!(
            out.contains("<title>Heat &lt;1995&gt;</title><meta a></head>"),
            "{out}"
        );
        assert_eq!(inject("no head", "<meta>", "t"), "no head");
    }

    #[test]
    fn small_helpers() {
        assert_eq!(runtime(47 * 60_000).as_deref(), Some("47m"));
        assert_eq!(runtime(2 * 3_600_000).as_deref(), Some("2h"));
        assert_eq!(runtime(0), None);
        assert_eq!(clip("one two three", 100), "one two three");
        assert_eq!(clip("one two three four", 9), "one two…");
        assert_eq!(norm_code("ab-c 23x").as_deref(), Some("ABC23X"));
        assert_eq!(norm_code("abc"), None);
        assert_eq!(esc("a\u{0}b"), "a b");
    }

    #[test]
    fn the_card_cache_stays_small() {
        for i in 0..(CACHE_CARDS + 10) {
            remember(format!("k{i}"), Arc::new(vec![0; 10]));
        }
        let c = cache().lock().unwrap();
        assert!(c.cards.len() <= CACHE_CARDS);
        assert!(c.bytes <= CACHE_BYTES);
    }

    #[test]
    fn an_address_is_limited_to_so_many_a_minute() {
        let ci = ClientInfo {
            client: "x".into(),
            ip: Some("203.0.113.77".into()),
            peer: None,
            lan: false,
        };
        let ok = (0..PER_MINUTE + 5).filter(|_| allowed(&ci)).count();
        assert_eq!(ok as u32, PER_MINUTE);
    }
}
