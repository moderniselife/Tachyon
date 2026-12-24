//! The built-in TV channels admin API against a real Postgres (`TACHYON_TEST_DATABASE_URL`;
//! skipped when unset), a fake Tunarr over HTTP and a mock language model.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_ai::{AiService, FileConfig};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::Catalog;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _: &str, _: &str) -> bool {
        true
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    source: i64,
    _dir: tempfile::TempDir,
}

impl T {
    async fn new() -> Option<T> {
        let url = match std::env::var("TACHYON_TEST_DATABASE_URL") {
            Ok(u) if !u.is_empty() => u,
            _ => {
                eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
                return None;
            }
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
            .ok()?;
        let name = format!(
            "tachyon_chan_{}_{}",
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
        let cat = Catalog::from_pool(pool.clone());
        cat.migrate().await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let ai = AiService::new(pool.clone(), dir.path().join("ai"), FileConfig::default());
        let art = tachyon_metadata::art::ArtStore::new(dir.path().join("art")).unwrap();
        // Live TV with the built-in channels, as the server wires it (the periodic sync has run once, on nothing)
        let tv = tachyon_livetv::LiveTv::new(
            pool.clone(),
            tachyon_livetv::Settings::default(),
            None,
            None,
        );
        tv.enable_virtual(
            Arc::new(tachyon_livetv::virt::PgSchedule::new(pool.clone())),
            None,
        );
        tv.start().await.unwrap();
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"k".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_ai(ai)
        .with_art(art)
        .with_livetv(Arc::new(tv));
        let app = Router::new().nest("/api/v1", router(state));
        let source: i64 = sqlx::query_scalar(
            "INSERT INTO sources (name, kind) VALUES ('t', 'local') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let mut t = T {
            app,
            cat,
            admin,
            name,
            token: String::new(),
            source,
            _dir: dir,
        };
        let (s, v) = t
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        t.token = v["token"].as_str().unwrap().into();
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

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, String)>,
        auth: bool,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if auth {
            req = req.header("authorization", format!("Bearer {}", self.token));
        }
        let req = match body {
            Some((ct, b)) => req.header("content-type", ct).body(Body::from(b)).unwrap(),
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

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(
            method,
            path,
            body.map(|b| ("application/json", b.to_string())),
            true,
        )
        .await
    }

    async fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.call(method, path, body).await;
        assert!(s.is_success(), "{method} {path}: {s} {v}");
        v
    }

    async fn show(
        &self,
        name: &str,
        genres: &[&str],
        rating: &str,
        eps: i32,
        minutes: i64,
    ) -> Vec<i64> {
        let p = self.cat.pool();
        let show: i64 = sqlx::query_scalar("INSERT INTO titles (kind, name, sort_name, metadata) VALUES ('show', $1, $1, $2) RETURNING id").bind(name).bind(json!({"genres": genres, "contentRating": rating})).fetch_one(p).await.unwrap();
        let season: i64 = sqlx::query_scalar("INSERT INTO titles (kind, parent_id, name, sort_name, season_number) VALUES ('season', $1, 'S1', 'S1', 1) RETURNING id").bind(show).fetch_one(p).await.unwrap();
        let mut ids = vec![];
        for e in 1..=eps {
            let id: i64 = sqlx::query_scalar("INSERT INTO titles (kind, parent_id, name, sort_name, episode_number, season_number, metadata) VALUES ('episode', $1, $2, $2, $3, 1, $4) RETURNING id").bind(season).bind(format!("Ep {e}")).bind(e).bind(json!({"plexKey": format!("pk-{name}-{e}")})).fetch_one(p).await.unwrap();
            sqlx::query("INSERT INTO files (source_id, title_id, path, size, duration_ms) VALUES ($1,$2,$3,1,$4)").bind(self.source).bind(id).bind(format!("/{name}/{e}.mkv")).bind(minutes * 60_000).execute(p).await.unwrap();
            ids.push(id);
        }
        ids
    }

    async fn seed(&self) {
        for n in ["Frasier", "Friends", "Seinfeld", "Cheers", "Scrubs"] {
            self.show(n, &["Comedy"], "TV-PG", 30, 22).await;
        }
        self.show("Bluey", &["Animation", "Kids"], "TV-Y", 30, 8)
            .await;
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

async fn serve(app: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

const SYNDICATE: &str = include_str!("../../channels/tests/fixtures/syndicate-channels.toml");

#[tokio::test]
async fn admin_only_and_channel_crud() {
    let t = t!();
    assert_eq!(
        t.send("GET", "/admin/channels", None, false).await.0,
        StatusCode::UNAUTHORIZED
    );
    let c = t.ok("POST", "/admin/channels", Some(json!({"number": 801, "name": "Solo", "kind": "single-show", "config": {"show": "Frasier"}}))).await;
    assert_eq!(c["kind"], "single-show");
    assert_eq!(c["classification"], "none");
    let id = c["id"].as_i64().unwrap();
    assert_eq!(
        t.call(
            "POST",
            "/admin/channels",
            Some(json!({"number": 801, "name": "Dup"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        t.call(
            "POST",
            "/admin/channels",
            Some(json!({"number": 802, "name": "x", "kind": "bogus"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let u = t
        .ok(
            "PATCH",
            &format!("/admin/channels/{id}"),
            Some(json!({"name": "Frasier 24/7", "logo": "http://x/l.png", "enabled": false})),
        )
        .await;
    assert_eq!(
        (u["name"].as_str(), u["enabled"].as_bool()),
        (Some("Frasier 24/7"), Some(false))
    );
    assert_eq!(
        t.ok("GET", "/admin/channels", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        t.call("DELETE", &format!("/admin/channels/{id}"), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.call("GET", &format!("/admin/channels/{id}"), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

#[tokio::test]
async fn syndicate_import_schedule_and_replan() {
    let t = t!();
    t.seed().await;
    let r = t
        .send(
            "POST",
            "/admin/channels/import/syndicate",
            Some(("text/plain", SYNDICATE.to_owned())),
            true,
        )
        .await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    assert!(r.1["created"].as_u64().unwrap() >= 30);
    assert_eq!(
        t.send(
            "POST",
            "/admin/channels/import/syndicate",
            Some(("text/plain", "[broken".into())),
            true
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    let rep = t.ok("GET", "/admin/channels/import/report", None).await;
    assert_eq!(rep["source"], "syndicate");
    assert!(rep["channels"].as_array().unwrap().len() >= 30);

    // 761 South Park has no content here; Frasier (770) does
    let list = t.ok("GET", "/admin/channels", None).await;
    let frasier = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["number"] == 770)
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let r = t.ok("POST", "/admin/channels/replan", None).await;
    assert!(r["channelsPlanned"].as_u64().unwrap() >= 1, "{r}");
    let list = t.ok("GET", "/admin/channels", None).await;
    let active: Vec<i64> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["active"] == true)
        .map(|c| c["number"].as_i64().unwrap())
        .collect();
    assert!(
        active.contains(&770) && !active.contains(&761),
        "{active:?}"
    );

    let s = t
        .ok(
            "GET",
            &format!("/admin/channels/{frasier}/schedule?days=2"),
            None,
        )
        .await;
    let days = s["days"].as_array().unwrap();
    assert_eq!(days.len(), 2);
    let items = days[0]["items"].as_array().unwrap();
    assert!(items.len() > 20 && items.iter().all(|i| i["title"] == "Frasier"));
    assert_eq!(days[0]["preview"], false);
    // a day far in the future is a preview, not stored
    let far = t
        .ok(
            "GET",
            &format!("/admin/channels/{frasier}/schedule?from=2031-01-05&days=1"),
            None,
        )
        .await;
    assert_eq!(far["days"][0]["preview"], true);
    assert!(!far["days"][0]["items"].as_array().unwrap().is_empty());
    let r = t
        .ok("POST", &format!("/admin/channels/{frasier}/replan"), None)
        .await;
    assert_eq!(r["channelsPlanned"], 1);
    assert_eq!(
        t.call("POST", "/admin/channels/99999/replan", None).await.0,
        StatusCode::NOT_FOUND
    );

    let settings = t.ok("GET", "/admin/channels/settings", None).await;
    assert_eq!(settings["day_start"], "05:00");
    assert_eq!(settings["shows"]["Neighbours"]["mode"], "ordered");
    t.finish().await;
}

#[tokio::test]
async fn tunarr_import_over_http_with_friend_server_report() {
    let t = t!();
    let eps = t.show("King Gary", &["Comedy"], "TV-PG", 3, 22).await;
    let fixture: std::collections::HashMap<String, Value> =
        serde_json::from_str(include_str!("../../channels/tests/fixtures/tunarr.json")).unwrap();
    let fixture = Arc::new(fixture);
    let f = fixture.clone();
    let app = Router::new().fallback(get(move |uri: axum::http::Uri| {
        let f = f.clone();
        async move {
            match f.get(uri.path()) {
                Some(v) => Json(v.clone()).into_response_(),
                None => axum::http::StatusCode::NOT_FOUND.into_response_(),
            }
        }
    }));
    let base = serve(app).await;
    let r = t
        .ok(
            "POST",
            "/admin/channels/import/tunarr",
            Some(json!({"baseUrl": base, "ownServers": ["Home Plex"]})),
        )
        .await;
    assert_eq!(r["channels"], 3, "{r}");
    assert!(r["friendServer"].as_u64().unwrap() >= 1);
    let rep = t
        .ok("GET", "/admin/channels/import/report?source=tunarr", None)
        .await;
    let friend = rep["friendServer"].as_array().unwrap();
    assert!(friend
        .iter()
        .all(|x| x["remote"]["machineIdentifier"] == "bob-machine"));
    assert!(rep["unmatched"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["title"] == "Fun with Debra"));
    assert_eq!(rep["matched"].as_array().unwrap().len(), 2);
    let list = t.ok("GET", "/admin/channels", None).await;
    let five = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["number"] == 701)
        .unwrap();
    assert_eq!(five["kind"], "manual");
    assert_eq!(five["allowFriendServers"], false);
    assert_eq!(five["config"]["lineup"][0]["titleId"], eps[0]);
    // an unreachable Tunarr is a 4xx/5xx, not a hang
    let (s, _) = t
        .call(
            "POST",
            "/admin/channels/import/tunarr",
            Some(json!({"baseUrl": "http://127.0.0.1:1"})),
        )
        .await;
    assert!(s.is_client_error() || s.is_server_error());
    t.finish().await;
}

const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 10, 73, 68, 65, 84, 120, 156, 99, 0, 1, 0, 0, 5, 0, 1, 13, 10,
    45, 180, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

/// Import plans the channels and mirrors them into the "Tachyon channels" tuner by itself; logos
/// are copied into the art store (the port Tunarr reports may be wrong: the import's base URL is
/// tried too); channels with nothing to air are shown as empty and kept out of the guide.
#[tokio::test]
async fn tunarr_import_plans_mirrors_and_keeps_logos() {
    let t = t!();
    t.show("King Gary", &["Comedy"], "TV-PG", 3, 22).await;
    let fixture: std::collections::HashMap<String, Value> =
        serde_json::from_str(include_str!("../../channels/tests/fixtures/tunarr.json")).unwrap();
    let fixture = Arc::new(fixture);
    let f = fixture.clone();
    let app = Router::new().fallback(get(move |uri: axum::http::Uri| {
        let f = f.clone();
        async move {
            if uri.path().starts_with("/images/") {
                return (
                    [(axum::http::header::CONTENT_TYPE, "image/png")],
                    PNG.to_vec(),
                )
                    .into_response_();
            }
            match f.get(uri.path()) {
                Some(v) => Json(v.clone()).into_response_(),
                None => axum::http::StatusCode::NOT_FOUND.into_response_(),
            }
        }
    }));
    let base = serve(app).await;
    // nothing is mirrored yet
    assert_eq!(
        t.ok("GET", "/livetv/channels", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let r = t
        .ok(
            "POST",
            "/admin/channels/import/tunarr",
            Some(json!({"baseUrl": base, "ownServers": ["Home Plex"]})),
        )
        .await;
    assert_eq!(r["empty"], 2, "{r}");

    // no manual replan or tuner refresh: the playable channel is scheduled and mirrored
    let list = t.ok("GET", "/admin/channels", None).await;
    let items = list["items"].as_array().unwrap();
    let by = |n: i64| items.iter().find(|c| c["number"] == n).unwrap();
    assert_eq!(by(701)["active"], true, "{}", by(701));
    assert_eq!(by(701)["empty"], false);
    // flex-only channels are shown as empty and are not scheduled
    for n in [1, 790] {
        assert_eq!(
            (by(n)["empty"].clone(), by(n)["active"].clone()),
            (json!(true), json!(false)),
            "{}",
            by(n)
        );
    }
    let live = t.ok("GET", "/livetv/channels", None).await;
    let numbers: Vec<String> = live["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["number"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        numbers,
        vec!["701".to_string()],
        "only the channel with content is in the guide"
    );
    assert_eq!(live["items"][0]["network"]["name"], "Your channels");

    // an empty channel's schedule answers at once, with the note and no days
    let t0 = std::time::Instant::now();
    let sc = t
        .ok(
            "GET",
            &format!("/admin/channels/{}/schedule", by(1)["id"]),
            None,
        )
        .await;
    assert!(
        t0.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        t0.elapsed()
    );
    assert_eq!(
        (sc["days"].as_array().unwrap().len(), &sc["empty"]),
        (0, &json!(true)),
        "{sc}"
    );
    // logos live in Tachyon's art store: the reported address worked on Tunarr's base URL; none for no icon
    let logo = by(701)["logo"].as_str().unwrap();
    assert!(logo.starts_with("/api/v1/art/"), "{logo}");
    assert!(
        by(1)["logo"]
            .as_str()
            .is_some_and(|l| l.starts_with("/api/v1/art/")),
        "the wrong port falls back to the base URL: {}",
        by(1)
    );
    assert!(by(790)["logo"].is_null());
    // the mirrored channel carries it too, so no failed request for a tuner address
    assert_eq!(live["items"][0]["logo"], logo);
    t.finish().await;
}

trait IntoResp {
    fn into_response_(self) -> axum::response::Response;
}
impl<T: axum::response::IntoResponse> IntoResp for T {
    fn into_response_(self) -> axum::response::Response {
        axum::response::IntoResponse::into_response(self)
    }
}

#[tokio::test]
async fn ai_channel_and_lineup_with_a_mock_model() {
    let t = t!();
    t.seed().await;
    // not configured yet
    assert_eq!(
        t.call(
            "POST",
            "/admin/channels/ai/channel",
            Some(json!({"brief": "sitcoms"}))
        )
        .await
        .0,
        StatusCode::SERVICE_UNAVAILABLE
    );

    let answer = json!({"name": "Sitcom Central", "classification": "fta", "template": {
        "fallback": "sit", "pools": {"sit": {"kinds": ["sitcom"], "prefer": ["Frasier", "Imaginary"]}, "kids": {"kinds": ["kids"]}, "nothing": {"kinds": ["anime"]}},
        "daily": [{"at": "05:00", "pool": "kids", "block": [1, 3]}, {"at": "09:00", "pool": ["sit", "nothing"], "block": [2, 3]}, {"at": "19:30", "pool": "sit", "tentpole": true}]}});
    let lineup = json!({"channels": [
        {"name": "Laughs", "brief": "sitcoms", "classification": "subscription", "template": {"pools": {"s": {"kinds": ["sitcom"]}}, "fallback": "s", "daily": [{"at": "05:00", "pool": "s"}]}},
        {"name": "Anime", "template": {"pools": {"a": {"kinds": ["anime"]}}, "daily": [{"at": "05:00", "pool": "a"}]}}]});
    let (a1, a2) = (answer.to_string(), lineup.to_string());
    let app = Router::new().route("/v1/chat/completions", post(move |body: axum::body::Bytes| {
        let (a1, a2) = (a1.clone(), a2.clone());
        async move {
            let v: Value = serde_json::from_slice(&body).unwrap();
            let user = v["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap_or("").to_owned();
            let text = if user.starts_with("Propose") { a2 } else { a1 };
            Json(json!({"choices": [{"message": {"content": text}}], "usage": {"prompt_tokens": 10, "completion_tokens": 5}}))
        }
    }));
    let base = serve(app).await;
    t.ok("PUT", "/admin/ai/config", Some(json!({"llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": "sk-x"}, "features": {"organise": true}, "retries": 0}))).await;

    let d = t
        .ok(
            "POST",
            "/admin/channels/ai/channel",
            Some(json!({"brief": "an all-day sitcom channel with cartoons at breakfast"})),
        )
        .await;
    assert_eq!(d["name"], "Sitcom Central");
    assert!(
        d["template"]["pools"]["nothing"].is_null(),
        "pool with no content dropped"
    );
    assert_eq!(d["template"]["pools"]["sit"]["prefer"], json!(["Frasier"]));
    assert!(d["notes"].as_array().unwrap().len() >= 2);
    assert!(d["preview"].as_array().unwrap().len() > 20);

    // keep it: a kind=ai channel with the draft's template
    let c = t.ok("POST", "/admin/channels", Some(json!({"number": 810, "name": d["name"], "kind": "ai", "brief": "x", "classification": d["classification"], "template": d["template"]}))).await;
    assert_eq!(c["kind"], "ai");
    // or let the server draft it from the brief alone
    let c2 = t
        .ok(
            "POST",
            "/admin/channels",
            Some(json!({"number": 811, "name": "Auto", "kind": "ai", "brief": "sitcoms"})),
        )
        .await;
    assert!(c2["template"]["daily"].is_array());

    let l = t
        .ok(
            "POST",
            "/admin/channels/ai/lineup",
            Some(json!({"count": 3, "firstNumber": 810})),
        )
        .await;
    let items = l["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "the anime channel has nothing to air");
    assert_eq!(items[0]["name"], "Laughs");
    assert_eq!(items[0]["number"], 812, "skips the numbers already taken");

    let audit = t.ok("GET", "/admin/channels/ai/audit", None).await;
    let a = audit["items"].as_array().unwrap();
    assert!(a.len() >= 3);
    assert!(
        a.iter().any(|x| x["action"] == "ai.lineup")
            && a.iter()
                .any(|x| x["prompt"].as_str().unwrap().contains("all-day sitcom"))
    );
    t.finish().await;
}

/// A backup holds everything that matters and can be put back, over whatever is there by then.
#[tokio::test]
async fn a_backup_puts_everything_back() {
    let Some(t) = T::new().await else { return };
    let pool = t.cat.pool();
    let title: i64 = sqlx::query_scalar("INSERT INTO titles (kind, name, sort_name, metadata) VALUES ('movie', E'Tab\\there \\\\ \"quoted\" \\n line', 'x', '{\"a\": null}') RETURNING id").fetch_one(pool).await.unwrap();
    for i in 0..500 {
        sqlx::query("INSERT INTO files (source_id, path, size, title_id) VALUES ($1, $2, 1, $3)")
            .bind(t.source)
            .bind(format!("m/{i}.mkv"))
            .bind(title)
            .execute(pool)
            .await
            .unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tachyon-1.sql.gz");
    let bytes = tachyon_api::backup::write(pool, &file).await.unwrap();
    assert!(bytes > 0);
    let list = tachyon_api::backup::list(dir.path());
    assert_eq!((list.len(), list[0].bytes), (1, bytes));
    let name: String = sqlx::query_scalar("SELECT name FROM titles WHERE id = $1")
        .bind(title)
        .fetch_one(pool)
        .await
        .unwrap();

    sqlx::query("DELETE FROM users")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM titles")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO settings (key, value) VALUES ('later', '1')")
        .execute(pool)
        .await
        .unwrap();
    tachyon_api::backup::restore(pool, &file).await.unwrap();
    let back: (String, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT name FROM titles WHERE id = $1), (SELECT count(*) FROM files WHERE title_id = $1), (SELECT count(*) FROM users WHERE name = 'joe'), (SELECT count(*) FROM settings WHERE key = 'later')",
    )
    .bind(title)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(back, (name, 500, 1, 0));
    // new ones don't get numbers that are taken
    let next: i64 = sqlx::query_scalar(
        "INSERT INTO titles (kind, name, sort_name) VALUES ('movie', 'New', 'new') RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(next > title);
    // the account still works
    let (st, v) = t
        .call(
            "POST",
            "/auth/login",
            Some(json!({"username": "joe", "password": "correct horse"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // cut short: refused, and nothing changes
    let whole = std::fs::read(&file).unwrap();
    std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();
    assert!(tachyon_api::backup::restore(pool, &file).await.is_err());
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM titles")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(n, 2);
    t.finish().await;
}

/// Channels that never worked are left out until one does, or the setting is switched off.
#[tokio::test]
async fn channels_that_never_worked_are_hidden() {
    use tachyon_api::chanhealth::{record, sweep, Source};
    let Some(t) = T::new().await else { return };
    let pool = t.cat.pool();
    let tuner: i64 = sqlx::query_scalar(
        "INSERT INTO tv_tuners (name, kind, url) VALUES ('list', 'm3u', 'http://x/') RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let mut ids = vec![];
    for n in ["dead", "alive", "new"] {
        ids.push(sqlx::query_scalar::<_, i64>("INSERT INTO tv_channels (tuner_id, source_key, number, name, stream_url) VALUES ($1, $2, '1', $2, 'http://x/') RETURNING id").bind(tuner).bind(n).fetch_one(pool).await.unwrap());
    }
    record(pool, ids[1], true, Source::Check, None).await;
    for _ in 0..5 {
        record(pool, ids[0], false, Source::Check, Some("gone")).await;
        record(pool, ids[1], false, Source::Check, Some("gone")).await;
    }
    assert_eq!(sweep(pool).await.unwrap(), 1);
    let store = tachyon_livetv::store::Store::new(pool.clone());
    let names = || async {
        let mut n: Vec<String> = store
            .channels(0, true)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        n.sort();
        n
    };
    assert_eq!(names().await, ["alive", "new"]);
    // it works after all
    record(pool, ids[0], true, Source::Check, None).await;
    assert_eq!(names().await, ["alive", "dead", "new"]);
    // off: everything shows
    sqlx::query("UPDATE tv_channel_health SET ok = 0")
        .execute(pool)
        .await
        .unwrap();
    sweep(pool).await.unwrap();
    assert_eq!(names().await, ["new"]);
    sqlx::query("INSERT INTO settings (key, value) VALUES ('hide_dead_channels', 'false')")
        .execute(pool)
        .await
        .unwrap();
    sweep(pool).await.unwrap();
    assert_eq!(names().await.len(), 3);
    t.finish().await;
}
