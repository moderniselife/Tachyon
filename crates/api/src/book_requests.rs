//! Audiobook and e-book requests: find a book on Open Library, request it as an audiobook or an
//! e-book, and it is searched on the same indexer and sent to the same download client as films
//! and shows (Tachyon's own requests): an audiobook as M4B first, then MP3; an e-book as EPUB
//! first, then AZW3, MOBI, PDF. A request is done when a books library has that title (and
//! author) in that form.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use tachyon_media::names::match_key;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::error::ApiError;
use crate::releases::Release;
use crate::{ApiState, Authed};

const OL: &str = "https://openlibrary.org";
const UA: &str = "Tachyon/0.1 (https://github.com/moderniselife/Tachyon)";
const ARRIVAL_HOURS: i32 = 12;
const MAX_ATTEMPTS: i32 = 8;

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/books/catalog/search", get(search))
        .route("/books/requests", get(list).post(create))
        .route("/books/requests/:id/approve", post(approve))
        .route("/books/requests/:id/decline", post(decline))
        .route("/books/requests/:id", axum::routing::delete(remove))
}

/// Open Library asks for gentle use: one request a second, cached ten minutes.
async fn ol(path: &str, query: &[(&str, &str)]) -> Result<Value, ApiError> {
    static LAST: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    static CACHE: OnceLock<std::sync::Mutex<HashMap<String, (Instant, Value)>>> = OnceLock::new();
    let key = format!("{path}?{query:?}");
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, v)) = cache.lock().unwrap().get(&key) {
        if at.elapsed() < Duration::from_secs(3600) {
            return Ok(v.clone());
        }
    }
    {
        let mut last = LAST.get_or_init(Default::default).lock().await;
        if let Some(at) = *last {
            let next = at + Duration::from_millis(1000);
            if next > Instant::now() {
                tokio::time::sleep_until(next).await;
            }
        }
        *last = Some(Instant::now());
    }
    let res = reqwest::Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| ApiError::outside(&e.to_string()))?
        .get(format!("{OL}{path}"))
        .query(query)
        .send()
        .await
        .map_err(|e| ApiError::outside(&format!("Open Library: {}", e.without_url())))?;
    if !res.status().is_success() {
        return Err(ApiError::outside(&format!(
            "Open Library answered {}",
            res.status()
        )));
    }
    let bytes = res
        .bytes()
        .await
        .map_err(|e| ApiError::outside(&format!("Open Library: {}", e.without_url())))?;
    let v: Value = serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::outside("Open Library answered something that isn't JSON"))?;
    let mut c = cache.lock().unwrap();
    if c.len() > 500 {
        c.clear();
    }
    c.insert(key, (Instant::now(), v.clone()));
    Ok(v)
}

/// A book (an Open Library work).
#[derive(Debug, Clone, PartialEq)]
pub struct Book {
    /// `OL893415W`.
    pub work: String,
    pub title: String,
    pub author: Option<String>,
    pub year: Option<i32>,
    pub cover: Option<String>,
}

pub fn book_from(v: &Value) -> Option<Book> {
    let work = v
        .get("key")?
        .as_str()?
        .trim_start_matches("/works/")
        .to_string();
    Some(Book {
        work,
        title: v.get("title")?.as_str()?.to_string(),
        author: v
            .get("author_name")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .map(String::from),
        year: v
            .get("first_publish_year")
            .and_then(Value::as_i64)
            .map(|y| y as i32),
        cover: v
            .get("cover_i")
            .and_then(Value::as_i64)
            .map(|c| format!("https://covers.openlibrary.org/b/id/{c}-M.jpg")),
    })
}

/// Other books by this author that no books library has (in any form), from Open Library, as
/// search results (best known first). Empty when Open Library can't be reached.
pub async fn by_author(pool: &PgPool, author: &str) -> Vec<Value> {
    requestable(
        pool,
        "/search.json",
        &[
            ("author", author),
            ("limit", "20"),
            ("sort", "editions"),
            ("fields", "key,title,author_name,first_publish_year,cover_i"),
        ],
        "docs",
    )
    .await
}

/// The subjects offered as genre chips for books to request: (Open Library subject, name).
pub const SUBJECTS: &[(&str, &str)] = &[
    ("fantasy", "Fantasy"),
    ("science_fiction", "Sci-fi"),
    ("mystery", "Mystery"),
    ("thriller", "Thriller"),
    ("romance", "Romance"),
    ("historical_fiction", "Historical fiction"),
    ("biography", "Biography"),
    ("history", "History"),
    ("young_adult_fiction", "Young adult"),
    ("horror", "Horror"),
];

/// Books readers want in a subject that no books library has, from Open Library.
pub async fn by_subject(pool: &PgPool, subject: &str) -> Vec<Value> {
    if !SUBJECTS.iter().any(|s| s.0 == subject) {
        return vec![];
    }
    requestable(
        pool,
        "/search.json",
        &[
            ("subject", subject),
            ("limit", "30"),
            // what readers want to read: sorting by editions put Alice in Wonderland and
            // A Christmas Carol first under Fantasy
            ("sort", "want_to_read"),
            ("fields", "key,title,author_name,first_publish_year,cover_i"),
        ],
        "docs",
    )
    .await
}

/// What readers are picking up today, from Open Library, minus what the libraries have.
pub async fn trending(pool: &PgPool) -> Vec<Value> {
    requestable(pool, "/trending/daily.json", &[("limit", "30")], "works").await
}

/// Books from an Open Library list (`field` holds them) that no books library has, in any form.
async fn requestable(
    pool: &PgPool,
    path: &str,
    params: &[(&str, &str)],
    field: &str,
) -> Vec<Value> {
    let Ok(Ok(v)) = tokio::time::timeout(std::time::Duration::from_secs(5), ol(path, params)).await
    else {
        return vec![];
    };
    let books: Vec<Book> = v
        .get(field)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(book_from)
        .collect();
    let (Ok(audio), Ok(ebook)) = (
        have_books(pool, "audiobook", &books).await,
        have_books(pool, "ebook", &books).await,
    ) else {
        return vec![];
    };
    books
        .iter()
        .zip(audio.into_iter().zip(ebook))
        .filter(|(_, (a, e))| !a && !e)
        .take(12)
        .map(|(b, _)| json!({ "work": b.work, "title": b.title, "author": b.author, "year": b.year, "cover": b.cover, "inLibrary": false }))
        .collect()
}

fn valid_kind(k: &str) -> Result<&str, ApiError> {
    match k {
        "audiobook" | "ebook" => Ok(k),
        _ => Err(ApiError::bad_request("kind must be audiobook or ebook")),
    }
}

/// The title without its subtitle ("Dune: Deluxe Edition" → "Dune").
fn main_title(t: &str) -> &str {
    t.split([':', '(']).next().unwrap_or(t).trim()
}

/// Which of these books the books libraries have as `kind` (by title and author).
async fn have_books(pool: &PgPool, kind: &str, books: &[Book]) -> Result<Vec<bool>, ApiError> {
    if books.is_empty() {
        return Ok(vec![]);
    }
    let rows: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT title, author FROM books WHERE kind = $1 AND title ILIKE ANY($2)")
            .bind(kind)
            .bind(
                books
                    .iter()
                    .map(|b| format!("%{}%", main_title(&b.title).replace(['%', '_'], "")))
                    .collect::<Vec<_>>(),
            )
            .fetch_all(pool)
            .await?;
    Ok(books
        .iter()
        .map(|b| {
            let t = match_key(main_title(&b.title));
            rows.iter().any(|(title, author)| {
                match_key(main_title(title)) == t
                    && match (&b.author, author) {
                        (Some(a), Some(la)) => {
                            let surname = match_key(a)
                                .split(' ')
                                .next_back()
                                .unwrap_or("")
                                .to_string();
                            surname.is_empty() || match_key(la).contains(&surname)
                        }
                        _ => true,
                    }
            })
        })
        .collect())
}

async fn my_requests(
    pool: &PgPool,
    a: &Authed,
) -> Result<HashMap<(String, String), String>, ApiError> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT kind, ext_id, status FROM extra_requests
          WHERE user_id = $1 AND (profile_id IS NULL OR profile_id = $2) AND kind IN ('audiobook', 'ebook')",
    )
    .bind(a.user)
    .bind(a.profile.0)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(k, e, s)| ((k, e), s)).collect())
}

async fn may_request(state: &ApiState, a: &Authed) -> Result<crate::reqperm::Perms, ApiError> {
    let pool = state.catalog.pool();
    if crate::requests::fulfiller(pool).await?.is_none() {
        return Err(ApiError::not_found(
            "book requests need Tachyon's own requests with an indexer and download client (Admin › Requests)",
        ));
    }
    if state.qa(a).await?.max_age.is_some() {
        return Err(ApiError::forbidden("this profile can't request"));
    }
    let p = crate::reqperm::perms_of(pool, a.user).await?;
    if !p.request_movies && !p.request_series {
        return Err(ApiError::forbidden("you don't have permission to request"));
    }
    Ok(p)
}

#[derive(Deserialize)]
struct SearchQ {
    q: String,
    #[serde(default)]
    kind: Option<String>,
}

async fn search(
    State(state): State<ApiState>,
    a: Authed,
    Query(sq): Query<SearchQ>,
) -> Result<Json<Value>, ApiError> {
    may_request(&state, &a).await?;
    let kind = valid_kind(sq.kind.as_deref().unwrap_or("audiobook"))?.to_string();
    let q = sq.q.trim();
    if q.len() < 2 {
        return Ok(Json(json!({ "books": [] })));
    }
    let pool = state.catalog.pool();
    let v = ol(
        "/search.json",
        &[
            ("q", q),
            ("limit", "20"),
            ("fields", "key,title,author_name,first_publish_year,cover_i"),
        ],
    )
    .await?;
    let books: Vec<Book> = v
        .get("docs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(book_from)
        .collect();
    let have = have_books(pool, &kind, &books).await?;
    let mine = my_requests(pool, &a).await?;
    Ok(Json(json!({
        "books": books.iter().zip(have).map(|(b, h)| json!({
            "work": b.work, "title": b.title, "author": b.author, "year": b.year, "cover": b.cover,
            "inLibrary": h, "requested": mine.get(&(kind.clone(), b.work.clone())),
        })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct NewBook {
    kind: String,
    work: String,
}

async fn create(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<NewBook>,
) -> Result<Json<Value>, ApiError> {
    let p = may_request(&state, &a).await?;
    let pool = state.catalog.pool();
    let kind = valid_kind(&b.kind)?;
    let work = b.work.trim().trim_start_matches("/works/");
    if !(work.starts_with("OL")
        && work.ends_with('W')
        && work[2..work.len() - 1].chars().all(|c| c.is_ascii_digit()))
    {
        return Err(ApiError::bad_request(
            "work must be an Open Library work id (OL…W)",
        ));
    }
    let v = ol(&format!("/works/{work}.json"), &[]).await?;
    let title = v
        .get("title")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::not_found("Open Library has no such book"))?
        .to_string();
    // the work has author keys only; the search answer has names
    let found = ol(
        "/search.json",
        &[
            ("q", &format!("key:/works/{work}")),
            ("fields", "key,title,author_name,first_publish_year,cover_i"),
        ],
    )
    .await
    .ok()
    .and_then(|s| s.pointer("/docs/0").and_then(book_from));
    let author = found.as_ref().and_then(|f| f.author.clone());
    let year = found.as_ref().and_then(|f| f.year);
    let cover = found.as_ref().and_then(|f| f.cover.clone());
    let auto = crate::requests::fulfiller(pool)
        .await?
        .is_some_and(|f| f.auto_approve)
        || p.auto_approves("movie");
    let status = if auto { "approved" } else { "pending" };
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO extra_requests (kind, ext_id, title, creator, year, cover, user_id, profile_id, status)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (kind, ext_id, user_id, (coalesce(profile_id, 0))) DO UPDATE
            SET status = CASE WHEN extra_requests.status IN ('declined', 'failed') THEN EXCLUDED.status ELSE extra_requests.status END,
                attempts = CASE WHEN extra_requests.status IN ('declined', 'failed') THEN 0 ELSE extra_requests.attempts END,
                updated_at = now()
         RETURNING id",
    )
    .bind(kind)
    .bind(work)
    .bind(&title)
    .bind(&author)
    .bind(year)
    .bind(&cover)
    .bind(a.user)
    .bind(a.profile.0)
    .bind(status)
    .fetch_one(pool)
    .await?;
    if status == "approved" {
        crate::music_requests::notify_extra(pool, id, "request_approved", Some(a.user), true).await;
    }
    if status == "pending" {
        if let Ok(recipients) = crate::notify::managers(pool, true).await {
            let what = if kind == "audiobook" {
                "Audiobook"
            } else {
                "E-book"
            };
            crate::notify::emit(
                pool,
                crate::notify::Event {
                    kind: "request_pending".into(),
                    subject: format!("{what} request: {title}"),
                    message: format!("{title} is waiting for approval."),
                    link: Some("/requests".into()),
                    image: cover.clone(),
                    recipients,
                    actor: Some(a.user),
                    vars: Default::default(),
                    raw_body: None,
                },
            )
            .await;
        }
    }
    Ok(Json(
        json!({ "id": id.to_string(), "status": status, "title": title }),
    ))
}

#[derive(sqlx::FromRow)]
struct ListRow {
    id: i64,
    kind: String,
    ext_id: String,
    title: String,
    creator: Option<String>,
    year: Option<i32>,
    cover: Option<String>,
    status: String,
    detail: Option<String>,
    tried: serde_json::Value,
    username: String,
    created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Deserialize)]
struct ListQ {
    scope: Option<String>,
}

async fn list(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQ>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let p = crate::reqperm::perms_of(pool, a.user).await?;
    let all = lq.scope.as_deref() == Some("all") && p.manage_requests;
    let rows: Vec<ListRow> = sqlx::query_as(
        "SELECT r.id, r.kind, r.ext_id, r.title, r.creator, r.year, r.cover, r.status, r.detail, r.tried, u.name AS username, r.created_at
           FROM extra_requests r JOIN users u ON u.id = r.user_id
          WHERE r.kind IN ('audiobook', 'ebook') AND ($1 OR (r.user_id = $2 AND (r.profile_id IS NULL OR r.profile_id = $3)))
          ORDER BY r.created_at DESC, r.id DESC LIMIT 500",
    )
    .bind(all)
    .bind(a.user)
    .bind(a.profile.0)
    .fetch_all(pool)
    .await?;
    let torrents = if rows.iter().any(|r| r.status == "sent") {
        crate::progress::feed(pool).await
    } else {
        None
    };
    Ok(Json(json!({
        "requests": rows.into_iter().map(|r| json!({
            "progress": if r.kind == "artist" { None } else {
                crate::progress::describe(
                    &crate::progress::Input { kind: &r.kind, status: &r.status, detail: r.detail.as_deref(), tried: &r.tried, episodes: None, hidden: None },
                    torrents.as_deref().map(|v| v.as_slice()),
                )
            },
            "id": r.id.to_string(), "kind": r.kind, "work": r.ext_id, "title": r.title, "author": r.creator,
            "year": r.year, "cover": r.cover, "status": r.status, "detail": r.detail,
            "userName": r.username, "createdAt": r.created_at,
        })).collect::<Vec<_>>(),
        "canManage": p.manage_requests,
    })))
}

async fn approve(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    crate::music_requests::set_status(&state, &a, &id, "approved").await
}

async fn decline(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    crate::music_requests::set_status(&state, &a, &id, "declined").await
}

async fn remove(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    crate::music_requests::remove_request(&state, &a, &id).await
}

// ---------- fulfilment ----------

/// The form a release comes in, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BookFormat {
    M4b,
    Mp3,
    Epub,
    Azw3,
    Mobi,
    Pdf,
}

impl BookFormat {
    pub fn label(self) -> &'static str {
        match self {
            BookFormat::M4b => "M4B",
            BookFormat::Mp3 => "MP3",
            BookFormat::Epub => "EPUB",
            BookFormat::Azw3 => "AZW3",
            BookFormat::Mobi => "MOBI",
            BookFormat::Pdf => "PDF",
        }
    }
}

fn words(s: &str) -> Vec<String> {
    match_key(s)
        .split(' ')
        .filter(|w| !w.is_empty() && !matches!(*w, "the" | "a" | "an" | "and" | "of"))
        .map(String::from)
        .collect()
}

/// Words that can follow a title in a release name without making it another book.
const TAGS: &[&str] = &[
    "audiobook",
    "audiobooks",
    "unabridged",
    "abridged",
    "narrated",
    "read",
    "by",
    "m4b",
    "mp3",
    "aac",
    "epub",
    "azw3",
    "azw",
    "mobi",
    "pdf",
    "ebook",
    "ebooks",
    "retail",
    "kbps",
    "novel",
    "book",
    "english",
    "eng",
];

/// The title isn't the start of a longer one ("Dune" in "Dune Messiah"): the word after it is a
/// number, a format word, the author's name, or nothing.
fn title_stands_alone(rw: &[&str], tw: &[String], author: Option<&str>) -> bool {
    let Some(last) = tw.last() else { return true };
    let author_words: Vec<String> = author.map(words).unwrap_or_default();
    rw.iter()
        .enumerate()
        .filter(|(_, w)| **w == last.as_str())
        .any(|(i, _)| match rw.get(i + 1) {
            None => true,
            Some(next) => {
                next.chars().any(|c| c.is_ascii_digit())
                    || TAGS.contains(next)
                    || author_words.iter().any(|a| a == next)
            }
        })
}

/// The release to send for a book: its name has the title's words and the author's surname,
/// says it's the right form (audio for an audiobook, an e-book format for an e-book), wasn't
/// tried before, and has seeders. Audiobooks: M4B, then MP3 (unabridged preferred). E-books:
/// EPUB, AZW3, MOBI, then PDF.
pub fn pick_book<'a>(
    rs: &'a [Release],
    kind: &str,
    title: &str,
    author: Option<&str>,
    tried: &[String],
) -> Option<(&'a Release, BookFormat)> {
    let tw = words(main_title(title));
    let surname = author
        .map(|a| {
            match_key(a)
                .split(' ')
                .next_back()
                .unwrap_or("")
                .to_string()
        })
        .filter(|s| !s.is_empty());
    let mut ok: Vec<(&Release, BookFormat, bool)> = rs
        .iter()
        .filter(|r| r.seeders > 0 && !tried.contains(&r.title))
        .filter_map(|r| {
            let k = match_key(&r.title);
            let rw: Vec<&str> = k.split(' ').collect();
            if !tw.iter().all(|w| rw.contains(&w.as_str())) || !title_stands_alone(&rw, &tw, author)
            {
                return None;
            }
            if let Some(s) = &surname {
                if !rw.contains(&s.as_str()) {
                    return None;
                }
            }
            let has = |w: &str| rw.contains(&w);
            let audio = has("audiobook")
                || has("audiobooks")
                || has("unabridged")
                || has("narrated")
                || has("m4b")
                || has("mp3")
                || has("aac");
            let format = if kind == "audiobook" {
                if !audio {
                    return None;
                }
                if has("m4b") {
                    BookFormat::M4b
                } else {
                    BookFormat::Mp3
                }
            } else {
                if audio {
                    return None;
                }
                if has("epub") {
                    BookFormat::Epub
                } else if has("azw3") || has("azw") {
                    BookFormat::Azw3
                } else if has("mobi") {
                    BookFormat::Mobi
                } else if has("pdf") {
                    BookFormat::Pdf
                } else {
                    return None;
                }
            };
            let abridged = has("abridged") && !has("unabridged");
            Some((r, format, abridged))
        })
        .collect();
    ok.sort_by(|a, b| {
        (a.0.last.cmp(&b.0.last))
            .then(a.2.cmp(&b.2))
            .then(a.1.cmp(&b.1))
            .then(b.0.seeders.cmp(&a.0.seeders))
    });
    ok.into_iter().next().map(|(r, f, _)| (r, f))
}

#[derive(sqlx::FromRow)]
struct Job {
    id: i64,
    kind: String,
    title: String,
    creator: Option<String>,
    status: String,
    tried: Value,
    attempts: i32,
}

/// Every minute: books the library now has are done; approved ones are searched and sent; sent
/// ones that never arrived are tried again with the next release.
pub async fn tick(pool: &PgPool) -> Result<(), ApiError> {
    let open: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, kind, title, creator FROM extra_requests WHERE kind IN ('audiobook', 'ebook') AND status NOT IN ('available', 'declined')",
    )
    .fetch_all(pool)
    .await?;
    let mut done = vec![];
    for (id, kind, title, creator) in &open {
        let b = Book {
            work: String::new(),
            title: title.clone(),
            author: creator.clone(),
            year: None,
            cover: None,
        };
        if have_books(pool, kind, std::slice::from_ref(&b))
            .await?
            .first()
            == Some(&true)
        {
            done.push(*id);
        }
    }
    if !done.is_empty() {
        sqlx::query("UPDATE extra_requests SET status = 'available', detail = NULL, next_try_at = NULL, updated_at = now() WHERE id = ANY($1)")
            .bind(&done)
            .execute(pool)
            .await?;
        for id in &done {
            crate::music_requests::notify_extra(pool, *id, "request_available", None, false).await;
        }
    }
    let Some(f) = crate::requests::fulfiller(pool).await? else {
        return Ok(());
    };
    let jobs: Vec<Job> = sqlx::query_as(
        "SELECT id, kind, title, creator, status, tried, attempts FROM extra_requests
          WHERE kind IN ('audiobook', 'ebook') AND status IN ('approved', 'searching', 'sent', 'failed')
            AND (next_try_at IS NULL OR next_try_at <= now()) AND NOT (status = 'failed' AND attempts >= $1)
          ORDER BY updated_at LIMIT 2",
    )
    .bind(MAX_ATTEMPTS)
    .fetch_all(pool)
    .await?;
    for job in jobs {
        if job.status == "approved" {
            crate::music_requests::notify_extra(pool, job.id, "request_searching", None, false)
                .await;
        }
        let tried: Vec<String> = serde_json::from_value(job.tried.clone()).unwrap_or_default();
        let author = job.creator.clone().unwrap_or_default();
        let (cats, extra): (&str, &[&str]) = if job.kind == "audiobook" {
            ("3030,3000", &["audiobook", ""])
        } else {
            ("7020,7000", &["epub", ""])
        };
        let mut found = None;
        for x in extra {
            let q = format!("{author} {} {x}", main_title(&job.title));
            match crate::fulfil::search_in(&f.indexer, q.trim(), cats).await {
                Ok(rs) => {
                    if let Some((r, fmt)) =
                        pick_book(&rs, &job.kind, &job.title, job.creator.as_deref(), &tried)
                    {
                        found = Some((r.clone(), fmt));
                        break;
                    }
                }
                Err(e) => {
                    tracing::warn!(book = %job.title, "book search: {e}");
                    break;
                }
            }
        }
        let attempts = job.attempts + 1;
        let backoff = |n: i32| {
            chrono::Duration::hours(match n {
                0..=1 => 1,
                2 => 6,
                _ => 24,
            })
        };
        match found {
            Some((r, fmt)) => match crate::fulfil::send_as(
                &f.client,
                &r,
                Some(if job.kind == "audiobook" {
                    "audiobooks"
                } else {
                    "books"
                }),
            )
            .await
            {
                Ok(()) => {
                    let mut t = tried.clone();
                    t.push(r.title.clone());
                    sqlx::query(
                        "UPDATE extra_requests SET status = 'sent', detail = $2, tried = $3, attempts = $4,
                                next_try_at = now() + make_interval(hours => $5), updated_at = now() WHERE id = $1",
                    )
                    .bind(job.id)
                    .bind(format!("Sent {} ({})", r.title, fmt.label()))
                    .bind(json!(t))
                    .bind(attempts)
                    .bind(ARRIVAL_HOURS)
                    .execute(pool)
                    .await?;
                    if job.status != "sent" {
                        crate::music_requests::notify_extra(
                            pool,
                            job.id,
                            "request_downloading",
                            None,
                            false,
                        )
                        .await;
                    }
                }
                Err(e) => {
                    sqlx::query("UPDATE extra_requests SET status = 'failed', detail = $2, attempts = $3, next_try_at = now() + $4, updated_at = now() WHERE id = $1")
                        .bind(job.id)
                        .bind(format!("The download client refused it: {e}"))
                        .bind(attempts)
                        .bind(backoff(attempts))
                        .execute(pool)
                        .await?;
                    if job.status != "failed" {
                        crate::music_requests::notify_extra(
                            pool,
                            job.id,
                            "request_failed",
                            None,
                            false,
                        )
                        .await;
                    }
                }
            },
            None => {
                let status = if attempts >= MAX_ATTEMPTS {
                    "failed"
                } else {
                    "searching"
                };
                let detail = if job.status == "sent" {
                    "What was sent never arrived; looking for another release"
                } else if job.kind == "audiobook" {
                    "No audiobook release found yet; trying again later"
                } else {
                    "No e-book release found yet; trying again later"
                };
                sqlx::query("UPDATE extra_requests SET status = $2, detail = $3, attempts = $4, next_try_at = now() + $5, updated_at = now() WHERE id = $1")
                    .bind(job.id)
                    .bind(status)
                    .bind(detail)
                    .bind(attempts)
                    .bind(backoff(attempts))
                    .execute(pool)
                    .await?;
                if status == "failed" && job.status != "failed" {
                    crate::music_requests::notify_extra(
                        pool,
                        job.id,
                        "request_failed",
                        None,
                        false,
                    )
                    .await;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(title: &str, seeders: u32) -> Release {
        Release {
            title: title.into(),
            seeders,
            magnet: Some("magnet:?x".into()),
            ..Default::default()
        }
    }

    #[test]
    fn audiobooks_prefer_m4b_and_unabridged_and_never_the_ebook() {
        let rs = vec![
            r("Frank Herbert - Dune (Abridged) Audiobook MP3", 90),
            r("Frank Herbert - Dune Unabridged Audiobook MP3 64kbps", 40),
            r("Frank Herbert - Dune [M4B] Narrated by Scott Brick", 12),
            r("Frank Herbert - Dune (epub)", 500),
            r("Brian Herbert - Dune Messiah Audiobook M4B", 70),
        ];
        let (best, fmt) = pick_book(&rs, "audiobook", "Dune", Some("Frank Herbert"), &[]).unwrap();
        assert_eq!(
            (best.title.as_str(), fmt),
            (
                "Frank Herbert - Dune [M4B] Narrated by Scott Brick",
                BookFormat::M4b
            )
        );
        let tried = vec![best.title.clone()];
        let (next, _) = pick_book(&rs, "audiobook", "Dune", Some("Frank Herbert"), &tried).unwrap();
        assert_eq!(
            next.title, "Frank Herbert - Dune Unabridged Audiobook MP3 64kbps",
            "unabridged before abridged"
        );
    }

    #[test]
    fn ebooks_prefer_epub_and_need_the_author() {
        let rs = vec![
            r("Andy Weir - Project Hail Mary (2021) PDF", 300),
            r("Andy Weir - Project Hail Mary (2021) EPUB", 20),
            r("Project Hail Mary EPUB", 999),
            r("Andy Weir - Project Hail Mary Audiobook M4B", 400),
        ];
        let (best, fmt) = pick_book(
            &rs,
            "ebook",
            "Project Hail Mary: A Novel",
            Some("Andy Weir"),
            &[],
        )
        .unwrap();
        assert_eq!(
            (best.title.as_str(), fmt),
            (
                "Andy Weir - Project Hail Mary (2021) EPUB",
                BookFormat::Epub
            )
        );
        assert!(pick_book(&rs, "ebook", "The Martian", Some("Andy Weir"), &[]).is_none());
    }

    #[test]
    fn open_library_answers_read_right() {
        let v = json!({"key": "/works/OL893415W", "title": "Dune", "author_name": ["Frank Herbert"], "first_publish_year": 1965, "cover_i": 11481354});
        let b = book_from(&v).unwrap();
        assert_eq!(b.work, "OL893415W");
        assert_eq!(b.author.as_deref(), Some("Frank Herbert"));
        assert_eq!(b.year, Some(1965));
        assert_eq!(
            b.cover.as_deref(),
            Some("https://covers.openlibrary.org/b/id/11481354-M.jpg")
        );
        assert_eq!(main_title("Dune: Deluxe Edition"), "Dune");
    }
}
