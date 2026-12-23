//! Wrong-language copies: detection, the review flow and automatic replacement, against a mock
//! indexer and download client and a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a
//! note when unset or unreachable).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{Request, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use std::collections::HashMap;
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
}

type Sent = Arc<Mutex<Vec<String>>>;

fn rel(title: &str, gb: f64, seeders: u32, hash: &str) -> Value {
    json!({"title": title, "size": (gb * 1e9) as u64, "seeders": seeders, "magnetUrl": format!("magnet:?xt=urn:btih:{hash}")})
}

/// The mock indexer: German releases with lots of seeders, English ones with fewer.
async fn mock_search(Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let q = q.get("q").cloned().unwrap_or_default();
    Json(match q.as_str() {
        "lost show S01" => json!([
            rel("Lost.Show.S01.1080p.WEB.GERMAN-GRP", 20.0, 500, "aaaa"),
            rel("Lost.Show.S01.1080p.WEB.ENGLISH-GRP", 20.0, 40, "bbbb")
        ]),
        "hallo movie 2020" => json!([
            rel("Hallo.Movie.2020.1080p.WEB.GERMAN-GRP", 8.0, 900, "cccc"),
            rel("Hallo.Movie.2020.1080p.WEB.EN-A", 8.0, 50, "dddd"),
            rel("Hallo.Movie.2020.1080p.WEB.ENGLISH-B", 8.0, 5, "eeee")
        ]),
        _ => json!([]),
    })
}

async fn mock_add(State(sent): State<Sent>, Json(b): Json<Value>) -> Json<Value> {
    sent.lock()
        .unwrap()
        .push(b["name"].as_str().unwrap_or("").to_owned());
    Json(json!({"ok": true}))
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    sent: Sent,
    base: String,
}

impl T {
    async fn new() -> Option<Self> {
        let url = match std::env::var("TACHYON_TEST_DATABASE_URL") {
            Ok(u) if !u.is_empty() => u,
            _ => {
                eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
                return None;
            }
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = match PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
        {
            Ok(p) => p,
            Err(e) => {
                eprintln!("SKIP: {e}");
                return None;
            }
        };
        let name = format!(
            "tachyon_lang_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        );
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&admin)
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .connect_with(opts.database(&name))
            .await
            .unwrap();
        let cat = Catalog::from_pool(pool);
        cat.migrate().await.unwrap();
        let sent: Sent = Default::default();
        let base = serve(
            Router::new()
                .route("/api/search", get(mock_search))
                .route("/api/add", post(mock_add))
                .with_state(sent.clone()),
        )
        .await;
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        );
        let mut t = Self {
            app: Router::new().nest("/api/v1", router(state)),
            cat,
            admin,
            name,
            token: String::new(),
            sent,
            base,
        };
        let (_, v) = t
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
            )
            .await;
        t.token = v["token"].as_str().unwrap().to_owned();
        Some(t)
    }

    async fn finish(self) {
        self.cat.pool().close().await;
        let _ = sqlx::query(&format!(
            "DROP DATABASE IF EXISTS {} WITH (FORCE)",
            self.name
        ))
        .execute(&self.admin)
        .await;
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if !self.token.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.token));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap_or(Value::Null)
            },
        )
    }

    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.call("GET", path, None).await;
        assert_eq!(s, StatusCode::OK, "GET {path}: {v}");
        v
    }

    async fn post_ok(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.call("POST", path, Some(body)).await;
        assert!(s.is_success(), "POST {path}: {s} {v}");
        v
    }

    async fn put_ok(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.call("PUT", path, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "PUT {path}: {v}");
        v
    }

    async fn native(&self) {
        self.put_ok("/admin/requests/config", json!({"enabled": true, "mode": "native", "indexer": {"kind": "schrodrive", "url": self.base}, "client": {"kind": "schrodrive", "url": self.base}})).await;
    }

    /// A probed file with one audio track in `lang` attached to a title.
    async fn file(&self, src: SourceId, path: &str, title: TitleId, lang: &str) -> FileId {
        let f = self
            .cat
            .upsert_file(src, path, 1_000_000, None, None, &json!({}))
            .await
            .unwrap();
        self.cat.attach_file_to_title(f, title).await.unwrap();
        let a = StreamInfo {
            idx: 0,
            kind: StreamKind::Audio,
            codec: Some("aac".into()),
            language: Some(lang.into()),
            channels: Some(2),
            bitrate: None,
            width: None,
            height: None,
            hdr: None,
            is_default: true,
            pix_fmt: None,
        };
        self.cat.record_probe(f, 60_000, "mkv", &[a]).await.unwrap();
        f
    }

    async fn original(&self, title: TitleId, lang: &str) {
        sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('originalLanguage', $2::text) WHERE id = $1").bind(title.0).bind(lang).execute(self.cat.pool()).await.unwrap();
    }

    /// An English-original show with a German-only season 1 (two episodes), and a German-only movie.
    async fn german(&self, src: SourceId) -> (TitleId, [TitleId; 2], TitleId) {
        let show = self
            .cat
            .upsert_show(&NewTitle {
                year: Some(2000),
                ..NewTitle::new("Lost Show")
            })
            .await
            .unwrap();
        self.original(show, "en").await;
        let season = self
            .cat
            .upsert_season(show, 1, &NewTitle::new(""))
            .await
            .unwrap();
        let mut eps = [TitleId(0); 2];
        for e in 1..=2 {
            let t = self
                .cat
                .upsert_episode(season, e, &NewTitle::new(format!("E{e}")))
                .await
                .unwrap();
            self.file(src, &format!("/de/s01e0{e}.mkv"), t, "ger").await;
            eps[e as usize - 1] = t;
        }
        let movie = self
            .cat
            .upsert_movie(&NewTitle {
                year: Some(2020),
                ..NewTitle::new("Hallo Movie")
            })
            .await
            .unwrap();
        self.original(movie, "en").await;
        self.file(src, "/de/hallo.mkv", movie, "deu").await;
        (show, eps, movie)
    }

    async fn items(&self) -> Vec<Value> {
        self.get("/admin/languages").await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    async fn state_of(&self, path: &str) -> (String, bool) {
        sqlx::query_as("SELECT state, suppressed FROM files WHERE path = $1")
            .bind(path)
            .fetch_one(self.cat.pool())
            .await
            .unwrap()
    }
}

macro_rules! t {
    () => {
        match T::new().await {
            Some(t) => t,
            None => return,
        }
    };
}

#[tokio::test]
async fn detects_dubs_only_and_summarises_by_season() {
    let t = t!();
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let (_, _, _) = t.german(src).await;
    // A Korean drama in Korean, a German dub of another, an English title with an unknown track, and an English copy.
    let kr = t
        .cat
        .upsert_movie(&NewTitle {
            year: Some(2019),
            ..NewTitle::new("Hangul Film")
        })
        .await
        .unwrap();
    t.original(kr, "ko").await;
    t.file(src, "/kr/a.mkv", kr, "kor").await;
    let kr_de = t
        .cat
        .upsert_movie(&NewTitle {
            year: Some(2018),
            ..NewTitle::new("Hangul Dub")
        })
        .await
        .unwrap();
    t.original(kr_de, "ko").await;
    t.file(src, "/kr/b.mkv", kr_de, "ger").await;
    let und = t
        .cat
        .upsert_movie(&NewTitle {
            year: Some(2017),
            ..NewTitle::new("Unknown Track")
        })
        .await
        .unwrap();
    t.original(und, "en").await;
    t.file(src, "/en/u.mkv", und, "und").await;
    let ok = t
        .cat
        .upsert_movie(&NewTitle {
            year: Some(2016),
            ..NewTitle::new("Fine Film")
        })
        .await
        .unwrap();
    t.original(ok, "en").await;
    t.file(src, "/en/ok.mkv", ok, "eng").await;
    // A dub with an English copy beside it is fine.
    let both = t
        .cat
        .upsert_movie(&NewTitle {
            year: Some(2015),
            ..NewTitle::new("Both Film")
        })
        .await
        .unwrap();
    t.original(both, "en").await;
    t.file(src, "/b/de.mkv", both, "ger").await;
    t.file(src, "/b/en.mkv", both, "eng").await;

    assert_eq!(
        t.post_ok("/admin/languages/scan", json!({})).await["found"],
        3
    );
    let items = t.items().await;
    let mut lines: Vec<(String, String)> = items
        .iter()
        .map(|i| {
            (
                i["title"].as_str().unwrap().into(),
                i["summary"].as_str().unwrap().into(),
            )
        })
        .collect();
    lines.sort();
    assert_eq!(
        lines,
        [
            ("Hallo Movie".to_string(), "German audio only".to_string()),
            ("Hangul Dub".to_string(), "German audio only".to_string()),
            (
                "Lost Show".to_string(),
                "Season 1: 2 episodes German only".to_string()
            ),
        ]
    );
    assert!(items.iter().all(|i| i["status"] == "open"));
    // Scanning again changes nothing.
    t.post_ok("/admin/languages/scan", json!({})).await;
    assert_eq!(t.items().await.len(), 3);
    // A copy turning out to be English (probed again) clears its item.
    sqlx::query("UPDATE streams SET language = 'eng' WHERE file_id = (SELECT id FROM files WHERE path = '/kr/b.mkv')").execute(t.cat.pool()).await.unwrap();
    t.post_ok("/admin/languages/scan", json!({})).await;
    assert_eq!(t.items().await.len(), 2);
    t.finish().await;
}

#[tokio::test]
async fn review_flow_proposes_english_replaces_and_hides_the_old_copy() {
    let t = t!();
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let (show, eps, movie) = t.german(src).await;
    let cfg = t.get("/admin/languages/config").await;
    assert_eq!(
        (
            cfg["replace"].clone(),
            cfg["keepOld"].clone(),
            cfg["preferred"].clone()
        ),
        (json!("ask"), json!(false), json!(["en"]))
    );
    t.native().await;
    t.post_ok("/admin/languages/scan", json!({})).await;
    tachyon_api::languages::tick(t.cat.pool()).await.unwrap();

    let items = t.items().await;
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|i| i["status"] == "review"), "{items:?}");
    let season = items.iter().find(|i| i["kind"] == "show").unwrap();
    assert_eq!(season["proposal"].as_array().unwrap().len(), 1);
    assert_eq!(
        season["proposal"][0]["title"], "Lost.Show.S01.1080p.WEB.ENGLISH-GRP",
        "the German pack has more seeders but is refused"
    );
    assert_eq!(
        (
            season["proposal"][0]["label"].clone(),
            season["proposal"][0]["seeders"].clone()
        ),
        (json!("S01"), json!(40))
    );
    let mv = items.iter().find(|i| i["kind"] == "movie").unwrap();
    assert_eq!(
        mv["proposal"][0]["title"],
        "Hallo.Movie.2020.1080p.WEB.EN-A"
    );
    assert!(
        t.sent.lock().unwrap().is_empty(),
        "nothing is sent until an admin says so"
    );

    // Find another: the first proposal is set aside.
    let mid = mv["id"].as_str().unwrap();
    let again = t
        .post_ok(&format!("/admin/languages/{mid}/another"), json!({}))
        .await;
    assert_eq!(
        (
            again["status"].clone(),
            again["proposal"][0]["title"].clone()
        ),
        (
            json!("review"),
            json!("Hallo.Movie.2020.1080p.WEB.ENGLISH-B")
        )
    );
    // Ignore: it stays out of the way, and a rescan doesn't reopen it.
    t.post_ok(&format!("/admin/languages/{mid}/ignore"), json!({}))
        .await;
    t.post_ok("/admin/languages/scan", json!({})).await;
    let items = t.items().await;
    assert_eq!(
        items.iter().find(|i| i["kind"] == "movie").unwrap()["status"],
        "ignored"
    );
    // Nothing to replace with when nothing is proposed.
    assert_eq!(
        t.call("POST", &format!("/admin/languages/{mid}/replace"), None)
            .await
            .0,
        StatusCode::CONFLICT
    );

    // Replace the season.
    let sid = items.iter().find(|i| i["kind"] == "show").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let sent = t
        .post_ok(&format!("/admin/languages/{sid}/replace"), json!({}))
        .await;
    assert_eq!(sent["status"], "sent");
    assert_eq!(
        *t.sent.lock().unwrap(),
        ["Lost.Show.S01.1080p.WEB.ENGLISH-GRP"]
    );

    // Nothing has arrived: the German copies stay.
    tachyon_api::languages::tick(t.cat.pool()).await.unwrap();
    assert_eq!(
        t.items()
            .await
            .iter()
            .find(|i| i["kind"] == "show")
            .unwrap()["status"],
        "sent"
    );
    assert_eq!(
        t.state_of("/de/s01e01.mkv").await,
        ("available".to_string(), false)
    );
    // The English files arrive: the item closes and the German copies leave the catalog (not the source).
    for (n, ep) in eps.iter().enumerate() {
        t.file(src, &format!("/en/s01e0{}.mkv", n + 1), *ep, "eng")
            .await;
    }
    tachyon_api::languages::tick(t.cat.pool()).await.unwrap();
    let closed = t
        .items()
        .await
        .into_iter()
        .find(|i| i["kind"] == "show")
        .unwrap();
    assert_eq!(
        (closed["status"].clone(), closed["detail"].clone()),
        (json!("closed"), json!("Replaced"))
    );
    assert_eq!(
        t.state_of("/de/s01e01.mkv").await,
        ("dead".to_string(), true)
    );
    assert_eq!(
        t.state_of("/en/s01e01.mkv").await,
        ("available".to_string(), false)
    );
    // A rescan of the source doesn't bring the old file back.
    t.cat
        .upsert_file(src, "/de/s01e01.mkv", 1_000_000, None, None, &json!({}))
        .await
        .unwrap();
    assert_eq!(
        t.state_of("/de/s01e01.mkv").await,
        ("dead".to_string(), true)
    );
    let playable: bool = sqlx::query_scalar("SELECT playable FROM titles WHERE id = $1")
        .bind(show.0)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert!(playable);
    let _ = movie;
    t.finish().await;
}

#[tokio::test]
async fn automatic_mode_sends_and_keep_old_keeps_a_secondary_version() {
    let t = t!();
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let (_, _, movie) = t.german(src).await;
    t.native().await;
    t.put_ok(
        "/admin/languages/config",
        json!({"replace": "automatic", "keepOld": true}),
    )
    .await;
    t.post_ok("/admin/languages/scan", json!({})).await;
    tachyon_api::languages::tick(t.cat.pool()).await.unwrap();
    let mut sent = t.sent.lock().unwrap().clone();
    sent.sort();
    assert_eq!(
        sent,
        [
            "Hallo.Movie.2020.1080p.WEB.EN-A",
            "Lost.Show.S01.1080p.WEB.ENGLISH-GRP"
        ]
    );
    assert!(t.items().await.iter().all(|i| i["status"] == "sent"));
    t.file(src, "/en/hallo.mkv", movie, "eng").await;
    tachyon_api::languages::tick(t.cat.pool()).await.unwrap();
    let mv = t
        .items()
        .await
        .into_iter()
        .find(|i| i["kind"] == "movie")
        .unwrap();
    assert_eq!(mv["status"], "closed");
    assert_eq!(
        t.state_of("/de/hallo.mkv").await,
        ("available".to_string(), false),
        "kept as a secondary version"
    );
    let n: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM files WHERE title_id = $1 AND state = 'available'",
    )
    .bind(movie.0)
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(n, 2);
    t.finish().await;
}

#[tokio::test]
async fn title_page_notice_and_on_demand_item_work_even_when_off() {
    let t = t!();
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let (show, eps, _) = t.german(src).await;
    t.native().await;
    t.put_ok("/admin/languages/config", json!({"replace": "off"}))
        .await;
    let s = t.get(&format!("/admin/languages/title/{}", eps[0].0)).await;
    assert_eq!(
        (
            s["flagged"].clone(),
            s["found"].clone(),
            s["preferred"].clone()
        ),
        (json!(true), json!(["German"]), json!(["English"]))
    );
    assert_eq!(s["lines"], json!(["Season 1: 2 episodes German only"]));
    assert_eq!(s["items"], json!([]), "off mode raises nothing by itself");
    tachyon_api::languages::tick(t.cat.pool()).await.unwrap();
    assert!(t.items().await.is_empty());
    let c = t
        .post_ok(
            &format!("/admin/languages/title/{}/find", show.0),
            json!({}),
        )
        .await;
    assert_eq!(c["created"], 1);
    let items = t.items().await;
    assert_eq!(items.len(), 1);
    assert_eq!(
        (items[0]["status"].clone(), items[0]["manual"].clone()),
        (json!("review"), json!(true))
    );
    assert_eq!(
        items[0]["proposal"][0]["title"],
        "Lost.Show.S01.1080p.WEB.ENGLISH-GRP"
    );
    assert_eq!(
        t.call("GET", "/admin/languages/title/999999", None).await.0,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}
