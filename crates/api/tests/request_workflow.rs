//! The request workflow (permissions, auto-approval, quotas, status changes), notifications
//! (in-app, email through a mock SMTP server, webhook, Discord) and issues, against a mock TMDB and
//! a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tachyon_metadata::{ArtStore, Enricher, TmdbClient};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
}

async fn mock_movie(Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> Response {
    if q.get("api_key").map(String::as_str) != Some("key") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({"id": id, "title": format!("Movie {id}"), "overview": "x", "release_date": "2010-01-01", "poster_path": "/p.jpg"})).into_response()
}

async fn mock_tv(Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> Response {
    if q.get("api_key").map(String::as_str) != Some("key") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({"id": id, "name": format!("Show {id}"), "overview": "x", "first_air_date": "2000-01-01", "poster_path": "/p.jpg",
                "seasons": [{"season_number": 1, "episode_count": 2, "name": "One", "air_date": "2000-01-01"}]}))
    .into_response()
}

/// Two episodes out, and one that isn't yet.
async fn mock_season(Path((_, n)): Path<(i64, i32)>) -> Response {
    Json(json!({"season_number": n, "episodes": [
        {"id": 1, "episode_number": 1, "season_number": n, "name": "A", "air_date": "2000-01-01"},
        {"id": 2, "episode_number": 2, "season_number": n, "name": "B", "air_date": "2000-01-08"},
        {"id": 3, "episode_number": 3, "season_number": n, "name": "C", "air_date": "2999-01-01"},
    ]}))
    .into_response()
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

/// A mock SMTP server that records every message it is given (plain text, no login needed).
async fn smtp_sink() -> (u16, Arc<Mutex<Vec<String>>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let g = got.clone();
    tokio::spawn(async move {
        loop {
            let (s, _) = l.accept().await.unwrap();
            let g = g.clone();
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let mut r = BufReader::new(r);
                w.write_all(b"220 sink ready\r\n").await.unwrap();
                let mut cur = String::new();
                let mut data = false;
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    if data {
                        if line == ".\r\n" {
                            data = false;
                            g.lock().unwrap().push(std::mem::take(&mut cur));
                            w.write_all(b"250 queued\r\n").await.unwrap();
                        } else {
                            cur.push_str(&line);
                        }
                        continue;
                    }
                    let up = line.to_uppercase();
                    if up.starts_with("DATA") {
                        data = true;
                        w.write_all(b"354 go on\r\n").await.unwrap();
                    } else if up.starts_with("QUIT") {
                        w.write_all(b"221 bye\r\n").await.unwrap();
                        return;
                    } else {
                        cur.push_str(&format!("[{}]\n", line.trim_end()));
                        w.write_all(b"250 ok\r\n").await.unwrap();
                    }
                }
            });
        }
    });
    (port, got)
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    enricher: Enricher,
    _art_dir: tempfile::TempDir,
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
            "tachyon_reqflow_{}_{}",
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
        let art_dir = tempfile::tempdir().unwrap();
        let art = ArtStore::new(art_dir.path()).unwrap();
        let base = serve(
            Router::new()
                .route("/3/movie/:id", get(mock_movie))
                .route("/3/tv/:id", get(mock_tv))
                .route("/3/tv/:id/season/:n", get(mock_season)),
        )
        .await;
        let tmdb = TmdbClient::new(
            "key",
            Some(&format!("{base}/3")),
            Some(&format!("{base}/t/p")),
        )
        .unwrap();
        let e = Enricher::new(cat.pool().clone(), tmdb.clone(), art.clone());
        let enricher = Enricher::new(cat.pool().clone(), tmdb, art.clone());
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_art(art)
        .with_enricher(e);
        let mut t = Self {
            app: Router::new().nest("/api/v1", router(state)),
            cat,
            admin,
            name,
            token: String::new(),
            enricher,
            _art_dir: art_dir,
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

    async fn call_as(
        &self,
        token: &str,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if !token.is_empty() {
            req = req.header("authorization", format!("Bearer {token}"));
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

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call_as(&self.token, method, path, body).await
    }

    async fn ok_as(&self, token: &str, method: &str, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.call_as(token, method, path, body).await;
        assert!(s.is_success(), "{method} {path}: {s} {v}");
        v
    }

    /// A signed-in ordinary user: (id, token).
    async fn user(&self, name: &str) -> (String, String) {
        let v = self
            .ok_as(
                &self.token,
                "POST",
                "/admin/users",
                Some(json!({"name": name, "password": "pw resu 2026"})),
            )
            .await;
        let id = v["id"].as_str().unwrap().to_owned();
        let l = self
            .ok_as(
                "",
                "POST",
                "/auth/login",
                Some(json!({"username": name, "password": "pw resu 2026"})),
            )
            .await;
        (id, l["token"].as_str().unwrap().to_owned())
    }

    async fn native(&self, extra: Value) {
        let mut b = json!({"enabled": true, "mode": "native", "indexer": {"kind": "schrodrive", "url": "http://127.0.0.1:1"}, "client": {"kind": "schrodrive", "url": "http://127.0.0.1:1"}});
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        let (s, v) = self.call("PUT", "/admin/requests/config", Some(b)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }

    async fn set_perms(&self, user: &str, requests: Value) {
        self.ok_as(
            &self.token,
            "PATCH",
            &format!("/admin/users/{user}"),
            Some(json!({"requests": requests})),
        )
        .await;
    }

    async fn notifications(&self, token: &str) -> Vec<Value> {
        self.ok_as(token, "GET", "/notifications", None).await["items"]
            .as_array()
            .unwrap()
            .clone()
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

fn status_of(v: &Value, id: &str) -> String {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .map(|r| r["status"].as_str().unwrap().to_owned())
        .unwrap_or_default()
}

#[tokio::test]
async fn permissions_approval_decline_and_retry() {
    let t = t!();
    t.native(json!({})).await;
    let (ann, tok) = t.user("ann").await;

    // Everyone may request by default, but nothing is approved for them.
    let r = t
        .ok_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 603})),
        )
        .await;
    assert_eq!(
        (r["status"].as_str(), r["lifecycle"].as_str()),
        (Some("pending"), Some("pending"))
    );
    let id = r["id"].as_str().unwrap().to_owned();
    let me = t.ok_as(&tok, "GET", "/requests/me", None).await;
    assert_eq!(
        (me["canManage"].clone(), me["canRequestMovies"].clone()),
        (json!(false), json!(true))
    );

    // Only managers see the queue and decide.
    assert_eq!(
        t.call_as(&tok, "GET", "/requests?scope=all", None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        t.call_as(
            &tok,
            "POST",
            &format!("/requests/{id}/approve"),
            Some(json!({}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let queue = t
        .ok_as(&t.token, "GET", "/requests?scope=all&status=pending", None)
        .await;
    assert_eq!(queue["items"].as_array().unwrap().len(), 1);
    assert_eq!(queue["items"][0]["user"], "ann");
    assert_eq!(
        t.ok_as(&t.token, "GET", "/requests/me", None).await["pending"],
        1
    );
    // The admin was told about it.
    let n = t.notifications(&t.token).await;
    assert_eq!(n[0]["kind"], "request_pending");

    // Approve: the requester is told, and the lifecycle moves on.
    let a = t
        .ok_as(
            &t.token,
            "POST",
            &format!("/requests/{id}/approve"),
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (a["status"].as_str(), a["lifecycle"].as_str()),
        (Some("approved"), Some("approved"))
    );
    assert_eq!(
        t.call("POST", &format!("/requests/{id}/approve"), Some(json!({})))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let n = t.notifications(&tok).await;
    assert_eq!(n[0]["kind"], "request_approved");
    assert_eq!(
        t.ok_as(&tok, "GET", "/notifications/count", None).await["unread"],
        1
    );
    t.ok_as(
        &tok,
        "POST",
        &format!("/notifications/{}/read", n[0]["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(
        t.ok_as(&tok, "GET", "/notifications/count", None).await["unread"],
        0
    );

    // Decline with a reason; the requester sees it, and an admin can approve it later.
    let r2 = t
        .ok_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 604})),
        )
        .await;
    let id2 = r2["id"].as_str().unwrap().to_owned();
    t.ok_as(
        &t.token,
        "POST",
        &format!("/requests/{id2}/decline"),
        Some(json!({"reason": "Too many already"})),
    )
    .await;
    let mine = t.ok_as(&tok, "GET", "/requests", None).await;
    let item = mine["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id2.as_str())
        .unwrap()
        .clone();
    assert_eq!(
        (item["status"].clone(), item["declineReason"].clone()),
        (json!("declined"), json!("Too many already"))
    );
    let n = t.notifications(&tok).await;
    assert_eq!(n[0]["kind"], "request_declined");
    assert!(n[0]["body"].as_str().unwrap().contains("Too many already"));
    assert_eq!(
        t.call("POST", &format!("/requests/{id2}/decline"), Some(json!({})))
            .await
            .0,
        StatusCode::CONFLICT
    );
    t.ok_as(
        &t.token,
        "POST",
        &format!("/requests/{id2}/approve"),
        Some(json!({})),
    )
    .await;

    // Failed requests are retried; stuck ones too; pending ones are not.
    sqlx::query("UPDATE media_requests SET status = 'failed', detail = 'no release' WHERE id = $1")
        .bind(id2.parse::<i64>().unwrap())
        .execute(t.cat.pool())
        .await
        .unwrap();
    let l = t.ok_as(&t.token, "GET", "/requests?scope=all", None).await;
    assert_eq!(
        l["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id2.as_str())
            .unwrap()["canRetry"],
        true
    );
    assert_eq!(
        t.ok_as(
            &t.token,
            "POST",
            &format!("/requests/{id2}/retry"),
            Some(json!({}))
        )
        .await["status"],
        "approved"
    );
    assert_eq!(
        t.call("POST", &format!("/requests/{id2}/retry"), Some(json!({})))
            .await
            .0,
        StatusCode::CONFLICT
    );

    // Per-type permissions and auto-approval.
    t.set_perms(
        &ann,
        json!({"requestSeries": false, "autoApproveMovies": true}),
    )
    .await;
    assert_eq!(
        t.call_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "tv", "tmdbId": 900}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let r3 = t
        .ok_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 605})),
        )
        .await;
    assert_eq!(r3["status"], "approved", "auto-approve movies");
    let users = t.ok_as(&t.token, "GET", "/admin/users", None).await;
    let u = users["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["name"] == "ann")
        .unwrap()
        .clone();
    assert_eq!(
        (
            u["requests"]["requestSeries"].clone(),
            u["requests"]["autoApproveMovies"].clone()
        ),
        (json!(false), json!(true))
    );
    // Changing something else on the user keeps the permissions.
    t.ok_as(
        &t.token,
        "PATCH",
        &format!("/admin/users/{ann}"),
        Some(json!({"maxRating": null})),
    )
    .await;
    assert_eq!(
        t.ok_as(&tok, "GET", "/requests/me", None).await["canRequestSeries"],
        false
    );
    // Managing requests implies auto-approval for everything.
    t.set_perms(&ann, json!({"requestSeries": true, "manageRequests": true}))
        .await;
    assert_eq!(
        t.ok_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "tv", "tmdbId": 900}))
        )
        .await["status"],
        "approved"
    );
    assert_eq!(
        t.ok_as(&tok, "GET", "/requests?scope=all", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    // Admin requests follow the global switch.
    assert_eq!(
        t.ok_as(
            &t.token,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 606}))
        )
        .await["status"],
        "approved"
    );
    t.native(json!({"autoApproveAdmins": false})).await;
    assert_eq!(
        t.ok_as(
            &t.token,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 607}))
        )
        .await["status"],
        "pending"
    );
    t.finish().await;
}

#[tokio::test]
async fn bulk_actions_and_editing_seasons() {
    let t = t!();
    t.native(json!({})).await;
    let (_, tok) = t.user("ann").await;
    let mut ids = Vec::new();
    for m in [603, 604, 605] {
        ids.push(
            t.ok_as(
                &tok,
                "POST",
                "/requests",
                Some(json!({"mediaType": "movie", "tmdbId": m})),
            )
            .await["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    let tv = t
        .ok_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "tv", "tmdbId": 900, "seasons": [1]})),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        t.call_as(
            &tok,
            "POST",
            "/requests/bulk",
            Some(json!({"ids": ids, "action": "approve"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let v = t
        .ok_as(
            &t.token,
            "POST",
            "/requests/bulk",
            Some(json!({"ids": [ids[0], ids[1], "999999"], "action": "approve"})),
        )
        .await;
    assert_eq!(
        (
            v["done"].as_array().unwrap().len(),
            v["failed"].as_array().unwrap().len()
        ),
        (2, 1)
    );
    let v = t
        .ok_as(
            &t.token,
            "POST",
            "/requests/bulk",
            Some(json!({"ids": [ids[2], ids[0]], "action": "decline", "reason": "no"})),
        )
        .await;
    assert_eq!(v["done"].as_array().unwrap().len(), 2);
    let all = t.ok_as(&t.token, "GET", "/requests?scope=all", None).await;
    assert_eq!(
        (
            status_of(&all, &ids[0]),
            status_of(&all, &ids[1]),
            status_of(&all, &ids[2])
        ),
        ("declined".into(), "approved".into(), "declined".into())
    );

    // The requester can edit their pending show request; a manager can too, after approval.
    let e = t
        .ok_as(
            &tok,
            "PUT",
            &format!("/requests/{tv}"),
            Some(json!({"seasons": [1, 2]})),
        )
        .await;
    assert_eq!(e["seasons"], json!([1, 2]));
    t.ok_as(
        &t.token,
        "POST",
        &format!("/requests/{tv}/approve"),
        Some(json!({})),
    )
    .await;
    assert_eq!(
        t.call_as(
            &tok,
            "PUT",
            &format!("/requests/{tv}"),
            Some(json!({"seasons": [3]}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        t.ok_as(
            &t.token,
            "PUT",
            &format!("/requests/{tv}"),
            Some(json!({"seasons": [3]}))
        )
        .await["seasons"],
        json!([3])
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/requests/{}", ids[1]),
            Some(json!({"seasons": [1]}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    // Title lookups for the state chips: managers see who asked, others only their own.
    let f = t.ok_as(&t.token, "GET", "/requests/for/tv/900", None).await;
    assert_eq!(
        (f["items"][0]["requestedBy"].clone(), f["canManage"].clone()),
        (json!("ann"), json!(true))
    );
    let (_, tok2) = t.user("bob").await;
    let f = t.ok_as(&tok2, "GET", "/requests/for/tv/900", None).await;
    assert_eq!(
        (
            f["items"][0]["requestedBy"].clone(),
            f["items"][0]["mine"].clone()
        ),
        (Value::Null, json!(false))
    );
    t.finish().await;
}

#[tokio::test]
async fn quotas_count_requests_and_seasons_and_are_shown() {
    let t = t!();
    t.native(json!({"movieQuota": {"limit": 2, "days": 7}}))
        .await;
    assert_eq!(
        t.call(
            "PUT",
            "/admin/requests/config",
            Some(json!({"movieQuota": {"limit": 2, "days": 0}}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (ann, tok) = t.user("ann").await;
    let me = t.ok_as(&tok, "GET", "/requests/me", None).await;
    assert_eq!(
        me["quotaText"]["movie"],
        "2 of 2 movie requests left this week"
    );
    assert_eq!(me["quota"]["tv"], Value::Null);
    t.ok_as(
        &tok,
        "POST",
        "/requests",
        Some(json!({"mediaType": "movie", "tmdbId": 603})),
    )
    .await;
    let second = t
        .ok_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 604})),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        t.ok_as(&tok, "GET", "/requests/me", None).await["quotaText"]["movie"],
        "0 of 2 movie requests left this week"
    );
    let (s, v) = t
        .call_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 605})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    assert!(
        v["error"].to_string().contains("request limit") || v.to_string().contains("request limit"),
        "{v}"
    );
    // A declined request gives its place back; admins are never limited.
    t.ok_as(
        &t.token,
        "POST",
        &format!("/requests/{second}/decline"),
        Some(json!({})),
    )
    .await;
    t.ok_as(
        &tok,
        "POST",
        "/requests",
        Some(json!({"mediaType": "movie", "tmdbId": 605})),
    )
    .await;
    for m in [610, 611, 612] {
        t.ok_as(
            &t.token,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": m})),
        )
        .await;
    }
    // A user's own limit overrides the default, and series count seasons.
    t.set_perms(
        &ann,
        json!({"movieQuota": {"limit": 0, "days": 0}, "seriesQuota": {"limit": 1, "days": 30}}),
    )
    .await;
    t.ok_as(
        &tok,
        "POST",
        "/requests",
        Some(json!({"mediaType": "movie", "tmdbId": 620})),
    )
    .await;
    assert_eq!(
        t.call_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "tv", "tmdbId": 900, "seasons": [1, 2]}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    t.ok_as(
        &tok,
        "POST",
        "/requests",
        Some(json!({"mediaType": "tv", "tmdbId": 900, "seasons": [1]})),
    )
    .await;
    assert_eq!(
        t.ok_as(&tok, "GET", "/requests/me", None).await["quotaText"]["tv"],
        "0 of 1 season requests left this month"
    );
    t.finish().await;
}

type Hooks3 = Arc<Mutex<Vec<(String, Option<String>, Value)>>>;

#[derive(Default, Clone)]
struct Hooked(Arc<Mutex<Vec<(String, String, String)>>>);

#[axum::async_trait]
impl tachyon_api::notify::Mailer for Hooked {
    async fn send(&self, to: &str, subject: &str, body: &str) -> std::result::Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .push((to.into(), subject.into(), body.into()));
        Ok(())
    }
}

fn event(kind: &str, to: Vec<i64>) -> tachyon_api::notify::Event {
    let mut e = tachyon_api::notify::Event {
        kind: kind.into(),
        subject: "Approved: Dune \"2021\"".into(),
        message: "Your request was approved.".into(),
        link: Some("/requests".into()),
        recipients: to,
        ..Default::default()
    };
    e.vars.insert("media_tmdbid".into(), "438631".into());
    e
}

#[tokio::test]
async fn notifications_reach_email_webhook_and_discord_and_respect_preferences() {
    let t = t!();
    let (ann, tok) = t.user("ann").await;
    let ann_id: i64 = ann.parse().unwrap();

    // Mock webhook receivers.
    let hooks: Hooks3 = Arc::default();
    async fn hook(
        State(h): State<Hooks3>,
        uri: axum::http::Uri,
        headers: axum::http::HeaderMap,
        Json(b): Json<Value>,
    ) -> StatusCode {
        h.lock().unwrap().push((
            uri.path().to_string(),
            headers
                .get("authorization")
                .map(|v| v.to_str().unwrap().to_string()),
            b,
        ));
        StatusCode::NO_CONTENT
    }
    let base = serve(
        Router::new()
            .route("/wh", axum::routing::post(hook))
            .route("/discord", axum::routing::post(hook))
            .with_state(hooks.clone()),
    )
    .await;
    let (port, mails) = smtp_sink().await;

    // Settings: secrets don't come back; bad templates are refused.
    let cfg = json!({"appUrl": "https://tachyon.example", "smtp": {"enabled": true, "host": "127.0.0.1", "port": port, "from": "tachyon@example.com", "security": "none", "password": "hunter2"},
                     "discord": {"enabled": true, "url": format!("{base}/discord"), "types": ["request_approved"]},
                     "webhook": {"enabled": true, "url": format!("{base}/wh"), "authHeader": "Bearer s3", "template": r#"{"type": "{{notification_type}}", "subject": "{{subject}}", "tmdb": "{{media_tmdbid}}", "link": "{{link}}"}"#}});
    let v = t
        .ok_as(&t.token, "PUT", "/admin/notifications/config", Some(cfg))
        .await;
    assert_eq!(
        (
            v["smtp"]["hasPassword"].clone(),
            v["discord"]["hasUrl"].clone()
        ),
        (json!(true), json!(true))
    );
    assert!(!v.to_string().contains("hunter2") && !v["discord"].to_string().contains("http"));
    assert_eq!(
        t.call(
            "PUT",
            "/admin/notifications/config",
            Some(json!({"webhook": {"template": "{ not json {{subject}}"}}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.call_as(&tok, "GET", "/admin/notifications/config", None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // Ann's preferences: an address, and no "declined" messages.
    t.ok_as(
        &tok,
        "PUT",
        "/notifications/prefs",
        Some(json!({"email": "ann@example.com", "types": {"request_declined": false}})),
    )
    .await;
    assert_eq!(
        t.call_as(
            &tok,
            "PUT",
            "/notifications/prefs",
            Some(json!({"email": "nope"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    let pool = t.cat.pool();
    let ev = event("request_approved", vec![ann_id]);
    assert_eq!(
        tachyon_api::notify::deliver_in_app(pool, &ev)
            .await
            .unwrap(),
        vec![ann_id]
    );
    tachyon_api::notify::deliver_external(pool, &ev, None)
        .await
        .unwrap();
    // The real SMTP client talked to the sink.
    let m = mails.lock().unwrap().clone();
    assert_eq!(m.len(), 1, "{m:?}");
    assert!(
        m[0].contains("RCPT TO:<ann@example.com>")
            && m[0].contains("MAIL FROM:<tachyon@example.com>"),
        "{}",
        m[0]
    );
    assert!(
        m[0].contains("Subject: Approved: Dune")
            && m[0].contains("https://tachyon.example/requests"),
        "{}",
        m[0]
    );
    // Webhook: templated, JSON-escaped, with the header; Discord: an embed.
    let h = hooks.lock().unwrap().clone();
    let wh = h.iter().find(|x| x.0 == "/wh").unwrap();
    assert_eq!(wh.1.as_deref(), Some("Bearer s3"));
    assert_eq!(
        wh.2,
        json!({"type": "REQUEST_APPROVED", "subject": "Approved: Dune \"2021\"", "tmdb": "438631", "link": "https://tachyon.example/requests"})
    );
    let d = h.iter().find(|x| x.0 == "/discord").unwrap();
    assert_eq!(d.2["embeds"][0]["title"], "Approved: Dune \"2021\"");
    assert_eq!(t.notifications(&tok).await.len(), 1);

    // A type ann switched off is skipped in-app and by email; Discord only takes its chosen types.
    let ev = event("request_declined", vec![ann_id]);
    assert!(tachyon_api::notify::deliver_in_app(pool, &ev)
        .await
        .unwrap()
        .is_empty());
    tachyon_api::notify::deliver_external(pool, &ev, None)
        .await
        .unwrap();
    assert_eq!(mails.lock().unwrap().len(), 1);
    let h = hooks.lock().unwrap().clone();
    assert_eq!(
        (
            h.iter().filter(|x| x.0 == "/wh").count(),
            h.iter().filter(|x| x.0 == "/discord").count()
        ),
        (2, 1)
    );
    // The actor isn't told about their own action.
    let mut ev = event("request_approved", vec![ann_id]);
    ev.actor = Some(ann_id);
    assert!(tachyon_api::notify::deliver_in_app(pool, &ev)
        .await
        .unwrap()
        .is_empty());

    // Channel switches, and a recording mailer instead of SMTP.
    t.ok_as(
        &tok,
        "PUT",
        "/notifications/prefs",
        Some(json!({"channels": {"inApp": false}, "types": {"request_declined": true}})),
    )
    .await;
    let rec = Hooked::default();
    let ev = event("request_declined", vec![ann_id]);
    assert!(tachyon_api::notify::deliver_in_app(pool, &ev)
        .await
        .unwrap()
        .is_empty());
    tachyon_api::notify::deliver_external(pool, &ev, Some(&rec))
        .await
        .unwrap();
    assert_eq!(rec.0.lock().unwrap()[0].0, "ann@example.com");

    // The admin test buttons.
    let r = t
        .ok_as(
            &t.token,
            "POST",
            "/admin/notifications/test",
            Some(json!({"channel": "email", "to": "me@example.com"})),
        )
        .await;
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(mails.lock().unwrap().len(), 2);
    assert_eq!(
        t.ok_as(
            &t.token,
            "POST",
            "/admin/notifications/test",
            Some(json!({"channel": "webhook"}))
        )
        .await["ok"],
        true
    );
    let bad = t
        .ok_as(
            &t.token,
            "POST",
            "/admin/notifications/test",
            Some(json!({"channel": "email", "to": "x@y.z", "smtp": {"port": 9}})),
        )
        .await;
    assert_eq!(bad["ok"], false);
    t.finish().await;
}

#[tokio::test]
async fn api_flow_creates_in_app_notifications_for_available_and_failed() {
    let t = t!();
    t.native(json!({})).await;
    let (_, tok) = t.user("ann").await;
    let id = t
        .ok_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 603})),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    t.ok_as(
        &t.token,
        "POST",
        &format!("/requests/{id}/approve"),
        Some(json!({})),
    )
    .await;
    // The movie turns up in the library: the next worker pass finishes the request and tells ann.
    let movie = t
        .cat
        .upsert_movie(&NewTitle {
            year: Some(2010),
            tmdb_id: Some(603),
            ..NewTitle::new("Movie 603")
        })
        .await
        .unwrap();
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let f = t
        .cat
        .upsert_file(src, "/x/m.mkv", 1_000_000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, movie).await.unwrap();
    tachyon_api::requests::tick(t.cat.pool(), None)
        .await
        .unwrap();
    tachyon_api::requests::tick(t.cat.pool(), None)
        .await
        .unwrap();
    let list = t.ok_as(&tok, "GET", "/requests", None).await;
    assert_eq!(status_of(&list, &id), "available");
    let n = t.notifications(&tok).await;
    assert_eq!(
        n.iter()
            .filter(|x| x["kind"] == "request_available")
            .count(),
        1,
        "told once: {n:?}"
    );
    assert_eq!(n[0]["link"], format!("/title/{}", movie.0));
    t.ok_as(&tok, "POST", "/notifications/read-all", None).await;
    assert_eq!(
        t.ok_as(&tok, "GET", "/notifications/count", None).await["unread"],
        0
    );
    assert_eq!(
        t.call_as(&tok, "POST", "/notifications/99999/read", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

#[tokio::test]
async fn issues_are_reported_discussed_and_resolved() {
    let t = t!();
    let (ann, tok) = t.user("ann").await;
    let movie = t
        .cat
        .upsert_movie(&NewTitle {
            year: Some(2010),
            tmdb_id: Some(603),
            ..NewTitle::new("The Movie")
        })
        .await
        .unwrap()
        .0
        .to_string();
    for bad in [
        json!({"titleId": movie, "kind": "smell", "message": "x"}),
        json!({"titleId": movie, "kind": "audio", "message": "  "}),
        json!({"titleId": "999999", "kind": "audio", "message": "x"}),
        json!({"titleId": movie, "problem": "smells_funny"}),
    ] {
        assert!(t
            .call_as(&tok, "POST", "/issues", Some(bad))
            .await
            .0
            .is_client_error());
    }
    // a problem picked from the list needs no comment, and names the issue
    let picked = t
        .ok_as(
            &tok,
            "POST",
            "/issues",
            Some(json!({"titleId": movie, "problem": "wrong_language"})),
        )
        .await;
    let p = t
        .ok_as(
            &tok,
            "GET",
            &format!("/issues/{}", picked["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(
        (p["kind"].as_str(), p["kindLabel"].as_str()),
        (Some("audio"), Some("Wrong audio language"))
    );
    assert!(
        t.ok_as(&tok, "GET", "/issues/problems", None).await["items"]
            .as_array()
            .unwrap()
            .len()
            > 10
    );
    assert!(t
        .call_as(
            &t.token.clone(),
            "DELETE",
            &format!("/issues/{}", picked["id"].as_str().unwrap()),
            None
        )
        .await
        .0
        .is_success());
    let created = t.ok_as(&tok, "POST", "/issues", Some(json!({"titleId": movie, "kind": "subtitle", "message": "Subtitles are out of sync"}))).await;
    let id = created["id"].as_str().unwrap().to_owned();
    // Admins are told; the reporter isn't told about their own report.
    let n = t.notifications(&t.token).await;
    assert_eq!(n[0]["kind"], "issue_created");
    assert!(n[0]["body"].as_str().unwrap().contains("out of sync"));
    assert!(t.notifications(&tok).await.is_empty());
    // Visibility: mine only, unless you manage issues.
    assert_eq!(
        t.call_as(&tok, "GET", "/issues?scope=all", None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        t.ok_as(&tok, "GET", "/issues", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (_, other) = t.user("bob").await;
    assert_eq!(
        t.call_as(&other, "GET", &format!("/issues/{id}"), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.ok_as(&t.token, "GET", "/issues?scope=all", None).await["items"][0]["reportedBy"],
        "ann"
    );
    assert_eq!(
        t.ok_as(
            &t.token,
            "GET",
            &format!("/issues?scope=all&titleId={movie}"),
            None
        )
        .await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Admin comments; ann hears; the thread has both comments.
    t.ok_as(
        &t.token,
        "POST",
        &format!("/issues/{id}/comments"),
        Some(json!({"message": "Looking into it"})),
    )
    .await;
    assert_eq!(t.notifications(&tok).await[0]["kind"], "issue_comment");
    let d = t.ok_as(&tok, "GET", &format!("/issues/{id}"), None).await;
    assert_eq!(d["thread"].as_array().unwrap().len(), 2);
    // Resolve and reopen.
    t.ok_as(&t.token, "POST", &format!("/issues/{id}/resolve"), None)
        .await;
    assert_eq!(t.notifications(&tok).await[0]["kind"], "issue_resolved");
    assert_eq!(
        t.call_as(&tok, "POST", &format!("/issues/{id}/resolve"), None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        t.ok_as(&tok, "GET", "/issues", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        t.ok_as(&tok, "GET", "/issues?status=resolved", None).await["items"][0]["resolvedBy"],
        "joe"
    );
    t.ok_as(&tok, "POST", &format!("/issues/{id}/reopen"), None)
        .await;
    assert_eq!(t.notifications(&t.token).await[0]["kind"], "issue_reopened");
    // Permissions: reporting can be taken away, and managing given.
    t.set_perms(&ann, json!({"reportIssues": false})).await;
    assert_eq!(
        t.call_as(
            &tok,
            "POST",
            "/issues",
            Some(json!({"titleId": movie, "kind": "video", "message": "x"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        t.call_as(&tok, "DELETE", &format!("/issues/{id}"), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    t.set_perms(&ann, json!({"manageIssues": true})).await;
    assert_eq!(
        t.ok_as(&tok, "GET", "/issues?scope=all", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        t.call_as(&tok, "DELETE", &format!("/issues/{id}"), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    t.finish().await;
}

/// Asking for something someone else already asked for doesn't make a second request: it puts
/// it on your list ("Notify me"). Lists keep what isn't here yet; when it arrives it moves to the
/// watchlist and you're told (unless your own request already told you).
#[tokio::test]
async fn notify_me_and_lists_for_what_isnt_here_yet() {
    let t = t!();
    t.native(json!({"autoApprove": true})).await;
    let (_, ann) = t.user("ann").await;
    let (_, ben) = t.user("ben").await;
    let v = t
        .ok_as(
            &ann,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 700})),
        )
        .await;
    assert_ne!(v["status"], "watching", "{v}");
    // ben asks for the same: no second request, just on his list
    let v = t
        .ok_as(
            &ben,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 700})),
        )
        .await;
    assert_eq!(v["status"], "watching", "{v}");
    assert_eq!(
        t.ok_as(&ben, "GET", "/requests", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    // and something nobody requested, put on his list from a Top 10
    let v = t.ok_as(&ben, "PUT", "/wanted/movie/701", None).await;
    assert_eq!(v["wanted"], true, "{v}");
    let w = t.ok_as(&ben, "GET", "/wanted", None).await;
    let items = w["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{w}");
    assert!(
        items
            .iter()
            .any(|i| i["tmdbId"] == 701 && i["title"] == "Movie 701"),
        "{w}"
    );
    // take one back off
    let (s, _) = t.call_as(&ben, "DELETE", "/wanted/movie/701", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    t.ok_as(
        &ben,
        "PUT",
        "/wanted/movie/701",
        Some(json!({"title": "Movie 701"})),
    )
    .await;

    // 700 arrives
    let movie = t
        .cat
        .upsert_movie(&NewTitle {
            year: Some(2010),
            tmdb_id: Some(700),
            ..NewTitle::new("Movie 700")
        })
        .await
        .unwrap();
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let f = t
        .cat
        .upsert_file(src, "/x/700.mkv", 1_000_000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, movie).await.unwrap();
    tachyon_api::requests::tick(t.cat.pool(), None)
        .await
        .unwrap();
    let w = t.ok_as(&ben, "GET", "/wanted", None).await;
    assert_eq!(
        w["items"].as_array().unwrap().len(),
        1,
        "700 left the list: {w}"
    );
    let wl = t.ok_as(&ben, "GET", "/watchlist", None).await;
    assert!(
        wl.to_string().contains(&movie.0.to_string()),
        "on his watchlist: {wl}"
    );
    let n = t.notifications(&ben).await;
    assert!(
        n.iter()
            .any(|x| x["kind"] == "list_available" && x["link"] == format!("/title/{}", movie.0)),
        "{n:?}"
    );
    // ann's own request told her; no second note
    let n = t.notifications(&ann).await;
    assert_eq!(
        n.iter().filter(|x| x["kind"] == "list_available").count(),
        0,
        "{n:?}"
    );
    // once it's here, "My List" puts it straight on the watchlist
    let v = t.ok_as(&ann, "PUT", "/wanted/movie/700", None).await;
    assert_eq!(v["titleId"], movie.0.to_string(), "{v}");
    // a copy this profile can't open (its language filter hides it) is, to them, not here yet:
    // "Notify me" waits on the list instead of failing with "no such title"
    sqlx::query("UPDATE titles SET lang_hidden = true WHERE id = $1")
        .bind(movie.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (s, _) = t.call_as(&ben, "DELETE", "/wanted/movie/700", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let v = t
        .ok_as(
            &ben,
            "PUT",
            "/wanted/movie/700",
            Some(json!({"title": "Movie 700"})),
        )
        .await;
    assert_eq!(v["wanted"], true, "hidden copy waits on the list: {v}");
    let w = t.ok_as(&ben, "GET", "/wanted", None).await;
    assert!(
        w["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["tmdbId"] == 700),
        "{w}"
    );
    t.finish().await;
}

#[tokio::test]
async fn music_and_book_requests_reach_discord_per_step() {
    let t = t!();
    let (ann, _tok) = t.user("ann").await;
    let ann_id: i64 = ann.parse().unwrap();
    let hooks: Hooks3 = Arc::default();
    async fn hook(
        State(h): State<Hooks3>,
        uri: axum::http::Uri,
        Json(b): Json<Value>,
    ) -> StatusCode {
        h.lock().unwrap().push((uri.path().to_string(), None, b));
        StatusCode::NO_CONTENT
    }
    let base = serve(
        Router::new()
            .route("/discord", axum::routing::post(hook))
            .with_state(hooks.clone()),
    )
    .await;
    // Approved and searching are ticked; "available" is not.
    t.ok_as(
        &t.token,
        "PUT",
        "/admin/notifications/config",
        Some(
            json!({"discord": {"enabled": true, "url": format!("{base}/discord"),
            "types": ["request_approved", "request_searching", "request_downloading"]}}),
        ),
    )
    .await;
    let pool = t.cat.pool();
    let new: i64 = sqlx::query_scalar(
        "INSERT INTO extra_requests (kind, ext_id, title, creator, user_id, status) VALUES ('album', 'x1', 'OK Computer', 'Radiohead', $1, 'approved') RETURNING id",
    )
    .bind(ann_id)
    .fetch_one(pool)
    .await
    .unwrap();
    let old: i64 = sqlx::query_scalar(
        "INSERT INTO extra_requests (kind, ext_id, title, creator, user_id, status, created_at) VALUES ('album', 'x2', 'Kid A', 'Radiohead', $1, 'approved', now() - interval '2 days') RETURNING id",
    )
    .bind(ann_id)
    .fetch_one(pool)
    .await
    .unwrap();
    use tachyon_api::music_requests::notify_extra;
    notify_extra(pool, new, "request_approved", Some(ann_id), true).await;
    notify_extra(pool, old, "request_approved", Some(ann_id), true).await; // asked again: no repeat
    notify_extra(pool, new, "request_searching", None, false).await;
    notify_extra(pool, new, "request_downloading", None, false).await;
    notify_extra(pool, new, "request_available", None, false).await; // not ticked
    for _ in 0..50 {
        if hooks.lock().unwrap().len() >= 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let h = hooks.lock().unwrap().clone();
    let mut titles: Vec<String> = h
        .iter()
        .map(|x| x.2["embeds"][0]["title"].as_str().unwrap().to_string())
        .collect();
    titles.sort();
    assert_eq!(
        titles,
        vec![
            "Approved: OK Computer by Radiohead",
            "Downloading: OK Computer by Radiohead",
            "Searching: OK Computer by Radiohead"
        ]
    );
    let fields = h[0].2["embeds"][0]["fields"].to_string();
    assert!(
        fields.contains("Requested by") && fields.contains("ann"),
        "{fields}"
    );
    assert!(!h
        .iter()
        .any(|x| x.2.to_string().contains("http://") && x.2.to_string().contains("discord\"")));
    t.finish().await;
}

/// A season whose only pack has one seeder is put together from its episodes; when those don't
/// cover it, the pack is sent after all. A download client's refusal reaches the person.
#[tokio::test]
async fn a_season_is_built_from_episodes_when_nobody_seeds_the_pack() {
    let t = t!();
    let titles: Arc<Mutex<Vec<(&str, u32)>>> = Arc::new(Mutex::new(vec![
        ("Show 77 S01 1080p WEB x264-PACK", 1),
        ("Show 77 S01E01 1080p WEB h264-ETHEL", 28),
        ("Show 77 S01E02 1080p WEB h264-ETHEL", 26),
        ("Show 77 S01E02 1080p WEB h264-FEW", 1),
    ]));
    let sent: Arc<Mutex<Vec<String>>> = Arc::default();
    let (list, log) = (titles.clone(), sent.clone());
    let url = serve(
        Router::new()
            .route(
                "/api/search",
                get(move || async move {
                    let rs: Vec<Value> = list.lock().unwrap().iter().enumerate().map(|(i, (n, s))| {
                        json!({"title": n, "size": 700_000_000u64, "seeders": s, "magnetUrl": format!("magnet:?xt=urn:btih:{i}")})
                    }).collect();
                    Json(json!({"ok": true, "results": rs}))
                }),
            )
            .route(
                "/api/add",
                axum::routing::post(move |Json(b): Json<Value>| async move {
                    let name = b["name"].as_str().unwrap().to_owned();
                    if name.ends_with("NO") {
                        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"ok": false, "error": "The debrid service said no"})));
                    }
                    log.lock().unwrap().push(name);
                    (StatusCode::OK, Json(json!({"ok": true})))
                }),
            ),
    )
    .await;
    let at = json!({"kind": "schrodrive", "url": url});
    t.native(json!({"indexer": at, "client": at})).await;
    let ask = |id: i64| {
        let t = &t;
        async move {
            let r = t
                .ok_as(
                    &t.token,
                    "POST",
                    "/requests",
                    Some(json!({"mediaType": "tv", "tmdbId": id, "seasons": [1]})),
                )
                .await;
            tachyon_api::requests::tick(t.cat.pool(), Some(&t.enricher))
                .await
                .unwrap();
            r["id"].as_str().unwrap().to_owned()
        }
    };
    ask(77).await;
    assert_eq!(
        *sent.lock().unwrap(),
        [
            "Show 77 S01E01 1080p WEB h264-ETHEL",
            "Show 77 S01E02 1080p WEB h264-ETHEL"
        ]
    );

    sent.lock().unwrap().clear();
    *titles.lock().unwrap() = vec![("Show 78 S01 1080p PACK", 1), ("Show 78 S01E01 1080p", 28)];
    ask(78).await;
    assert_eq!(*sent.lock().unwrap(), ["Show 78 S01 1080p PACK"]);

    *titles.lock().unwrap() = vec![("Show 79 S01 1080p NO", 50)];
    let id = ask(79).await;
    let (st, v) = t
        .call(
            "POST",
            &format!("/requests/{id}/release"),
            Some(json!({"part": "S01", "title": "Show 79 S01 1080p NO"})),
        )
        .await;
    // Not a 502, which a proxy would replace with a page of its own
    assert_eq!(st, StatusCode::FAILED_DEPENDENCY, "{v}");
    assert!(v["error"]["message"]
        .as_str()
        .unwrap()
        .contains("The debrid service said no"));
    let h = t
        .ok_as(&t.token, "GET", "/admin/requests/health", None)
        .await;
    assert!(h["state"].is_string(), "{h}");
    t.finish().await;
}

/// Each request in the lists says how far along it is, and a SchroDrive that offers its torrents
/// puts a percentage, speed and time left on the ones sent to it.
#[tokio::test]
async fn requests_show_their_download_progress() {
    let t = t!();
    let schro = serve(Router::new().route(
        "/api/progress",
        get(|| async {
            Json(json!({"ok": true, "torrents": [
                {"name": "Movie.603.2010.1080p", "where": "debrid", "state": "downloading", "providerName": "Real-Debrid", "percent": 40, "size": 4_000_000_000u64, "speedBps": 20_000_000, "etaSecs": 120},
                {"name": "Kid.A.2000.FLAC", "where": "debrid", "state": "queued", "providerName": "Real-Debrid", "percent": 0, "size": 300_000_000u64, "speedBps": 0, "etaSecs": null},
            ]}))
        }),
    ))
    .await;
    t.native(json!({"indexer": {"kind": "schrodrive", "url": schro}, "client": {"kind": "schrodrive", "url": schro}}))
        .await;
    let (ann_id, tok) = t.user("ann").await;
    let ids: Vec<String> = {
        let mut v = Vec::new();
        for m in [603, 604] {
            v.push(
                t.ok_as(
                    &tok,
                    "POST",
                    "/requests",
                    Some(json!({"mediaType": "movie", "tmdbId": m})),
                )
                .await["id"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            );
        }
        v
    };
    let pool = t.cat.pool();
    // 603 was sent and is downloading; 604 is still waiting for approval
    sqlx::query("UPDATE media_requests SET status = 'sent', tried = '[\"Movie.603.2010.1080p\"]', detail = 'Sent Movie.603.2010.1080p' WHERE id = $1")
        .bind(ids[0].parse::<i64>().unwrap())
        .execute(pool)
        .await
        .unwrap();
    let l = t.ok_as(&tok, "GET", "/requests", None).await;
    let of = |id: &str| {
        l["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()["progress"]
            .clone()
    };
    let p = of(&ids[0]);
    assert_eq!(
        (p["state"].as_str(), p["label"].as_str()),
        (Some("downloading"), Some("Downloading")),
        "{p}"
    );
    assert_eq!(
        (
            p["percent"].as_f64(),
            p["speedBps"].as_i64(),
            p["etaSecs"].as_i64()
        ),
        (Some(40.0), Some(20_000_000), Some(120))
    );
    assert_eq!(of(&ids[1])["state"], "waiting");

    // a series: the bar is one, with how many of its episodes the library has (none here)
    let tv = t
        .ok_as(
            &tok,
            "POST",
            "/requests",
            Some(json!({"mediaType": "tv", "tmdbId": 900, "seasons": [1]})),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    sqlx::query("UPDATE media_requests SET status = 'searching' WHERE id = $1")
        .bind(tv.parse::<i64>().unwrap())
        .execute(pool)
        .await
        .unwrap();
    let l = t.ok_as(&tok, "GET", "/requests", None).await;
    let p = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == tv.as_str())
        .unwrap()["progress"]
        .clone();
    assert_eq!(p["state"], "searching", "{p}");

    // an album that is queued at the provider
    sqlx::query(
        "INSERT INTO extra_requests (kind, ext_id, title, creator, user_id, status, tried, detail) VALUES ('album', 'k1', 'Kid A', 'Radiohead', $1, 'sent', '[\"Kid.A.2000.FLAC\"]', 'Sent Kid.A.2000.FLAC'),
            ('artist', 'a1', 'Radiohead', NULL, $1, 'approved', '[]', NULL),
            ('audiobook', 'b1', 'A Book', 'Someone', $1, 'pending', '[]', NULL)",
    )
    .bind(ann_id.parse::<i64>().unwrap())
    .execute(pool)
    .await
    .unwrap();
    let m = t.ok_as(&tok, "GET", "/music/requests", None).await;
    let by = |title: &str| {
        m["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["title"] == title)
            .unwrap()
            .clone()
    };
    assert_eq!(by("Kid A")["progress"]["label"], "Queued at Real-Debrid");
    assert!(by("Radiohead")["progress"].is_null());
    let b = t.ok_as(&tok, "GET", "/books/requests", None).await;
    assert_eq!(b["requests"][0]["progress"]["state"], "waiting");

    // a SchroDrive without the feed (or none): the state stays and there is no bar
    t.native(json!({})).await;
    let l = t.ok_as(&tok, "GET", "/requests", None).await;
    let p = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == ids[0].as_str())
        .unwrap()["progress"]
        .clone();
    assert_eq!(
        (p["state"].as_str(), p["percent"].is_null()),
        (Some("sent"), true),
        "{p}"
    );
    t.finish().await;
}

/// Requests that were downloaded again and again although the film or show was already here, and
/// ones that waited half a day on a release nobody seeds.
#[tokio::test]
async fn sent_requests_are_followed_up() {
    let t = t!();
    let sent: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = sent.clone();
    let hit = |n: &str, s: u32| json!({"title": n, "size": 2_000_000_000u64, "seeders": s, "magnetUrl": format!("magnet:?xt=urn:btih:{n}")});
    let results = json!({"ok": true, "results": [
        hit("Movie 811 2010 1080p WEB-DEAD", 41), hit("Movie 811 2010 720p WEB-ALIVE", 1), hit("Movie 811 2010 1080p WEB-NOBODY", 0),
        hit("Movie 812 2010 1080p BluRay-UNTAGGED", 90),
    ]});
    let tor = |n: &str, state: &str, seeders: Value| json!({"name": n, "state": state, "providerName": "Real-Debrid", "percent": if state == "finished" { 100 } else { 0 }, "size": 2_000_000_000u64, "speedBps": 0, "etaSecs": null, "seeders": seeders});
    let feed = json!({"ok": true, "torrents": [
        tor("Movie 810 (2010) 1080p BluRay GROUP", "finished", Value::Null),
        tor("Movie 811 2010 1080p WEB-DEAD", "downloading", json!(0)),
        tor("Movie 812 2010 1080p Chinese-GROUP", "finished", Value::Null),
        tor("Movie 813 2010 1080p WEB-SLOW", "downloading", json!(2)),
    ]});
    let schro = serve(
        Router::new()
            .route(
                "/api/search",
                get(move || async move { Json(results.clone()) }),
            )
            .route(
                "/api/progress",
                get(move || async move { Json(feed.clone()) }),
            )
            .route(
                "/api/add",
                axum::routing::post(move |Json(b): Json<Value>| async move {
                    log.lock()
                        .unwrap()
                        .push(b["name"].as_str().unwrap().to_owned());
                    Json(json!({"ok": true}))
                }),
            ),
    )
    .await;
    let at = json!({"kind": "schrodrive", "url": schro});
    t.native(json!({"indexer": at, "client": at})).await;
    let pool = t.cat.pool();
    sqlx::query("INSERT INTO settings (key, value) VALUES ('languageHiding', '{\"enabled\": true}') ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value")
        .execute(pool).await.unwrap();
    let src = t
        .cat
        .upsert_source("far", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let file = |path: &'static str, title: i64, release: Value| {
        let cat = &t.cat;
        async move {
            let f = cat
                .upsert_file(src, path, 1_000_000, None, None, &release)
                .await
                .unwrap();
            sqlx::query("UPDATE files SET title_id = $2 WHERE id = $1")
                .bind(f)
                .bind(title)
                .execute(cat.pool())
                .await
                .unwrap();
        }
    };
    let title = |kind: &'static str,
                 name: &'static str,
                 tmdb: Option<i64>,
                 imdb: Option<&'static str>,
                 parent: Option<i64>,
                 num: Option<i32>,
                 hidden: bool| async move {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO titles (kind, name, sort_name, year, tmdb_id, imdb_id, parent_id, season_number, episode_number, playable, lang_hidden, lang_found)
             VALUES ($1, $2, $2, 2010, $3, $4, $5, CASE WHEN $1 = 'season' THEN $6 END, CASE WHEN $1 = 'episode' THEN $6 END, true, $7, CASE WHEN $7 THEN ARRAY['zh'] ELSE ARRAY[]::text[] END) RETURNING id",
        )
        .bind(kind).bind(name).bind(tmdb).bind(imdb).bind(parent).bind(num).bind(hidden)
        .fetch_one(pool).await.unwrap()
    };
    // 810: the library knows the film under TMDB's other entry for it
    let a = title("movie", "Movie 810", Some(99_810), None, None, None, false).await;
    file(
        "m/Movie 810 (2010) 1080p BluRay {GROUP}/a.mkv",
        a,
        json!({}),
    )
    .await;
    // 812: here, but hidden because it is only in Chinese
    let c = title("movie", "Movie 812", Some(812), None, None, None, true).await;
    file("m/Movie 812 2010 1080p Chinese-GROUP/c.mkv", c, json!({})).await;
    // 90: one file with two episodes. 91: hidden in Chinese, and here again without its TMDB id
    let s90 = title("show", "Show 90", Some(90), None, None, None, false).await;
    let n = title("season", "Season 1", None, None, Some(s90), Some(1), false).await;
    let e = title("episode", "One", None, None, Some(n), Some(1), false).await;
    file("t/Show 90 S01E01-E02.mkv", e, json!({"episodes": [1, 2]})).await;
    title("show", "Zh 91", Some(91), Some("tt91"), None, None, true).await;
    let s91 = title("show", "Show 91", None, Some("tt91"), None, None, false).await;
    let n = title("season", "Season 1", None, None, Some(s91), Some(1), false).await;
    let e = title("episode", "One", None, None, Some(n), Some(1), false).await;
    file("t/Show 91 S01E01.mkv", e, json!({"episodes": [1]})).await;

    let (ann, _) = t.user("ann").await;
    let ann: i64 = ann.parse().unwrap();
    let ask = |kind: &'static str, id: i64, episodes: Value, sent: &'static str| async move {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO media_requests (backend, media_type, tmdb_id, title, year, user_id, status, episodes, tried, detail, updated_at, next_try_at)
             VALUES ('native', $1, $2, $3, 2010, $4, 'sent', NULLIF($5, 'null'::jsonb), jsonb_build_array($6::text), 'Sent ' || $6, now() - interval '40 minutes', now() + interval '11 hours') RETURNING id",
        )
        .bind(kind).bind(id).bind(format!("{} {id}", if kind == "tv" { "Show" } else { "Movie" })).bind(ann).bind(episodes).bind(sent)
        .fetch_one(pool).await.unwrap()
    };
    let m810 = ask(
        "movie",
        810,
        Value::Null,
        "Movie 810 2010 1080p BluRay GROUP",
    )
    .await;
    let m811 = ask("movie", 811, Value::Null, "Movie 811 2010 1080p WEB-DEAD").await;
    let m812 = ask(
        "movie",
        812,
        Value::Null,
        "Movie 812 2010 1080p Chinese-GROUP",
    )
    .await;
    let m813 = ask("movie", 813, Value::Null, "Movie 813 2010 1080p WEB-SLOW").await;
    let t90 = ask(
        "tv",
        90,
        json!([{"season": 1, "episode": 2}]),
        "Show 90 S01E02 1080p WEB",
    )
    .await;
    let t91 = ask("tv", 91, Value::Null, "Show 91 S01 1080p WEB-GROUP").await;
    tachyon_api::requests::tick(pool, Some(&t.enricher))
        .await
        .unwrap();
    let now = |id: i64| async move {
        sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT status, detail FROM media_requests WHERE id = $1",
        )
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
    };
    for (id, what) in [
        (m810, "another TMDB entry"),
        (t90, "two episodes in a file"),
        (t91, "the show twice"),
    ] {
        assert_eq!(now(id).await.0, "available", "{what}");
    }
    // The dead one is replaced by the one somebody seeds, although it is only 720p
    assert_eq!(*sent.lock().unwrap(), ["Movie 811 2010 720p WEB-ALIVE"]);
    assert_eq!(now(m811).await.0, "sent");
    let (st, why) = now(m812).await;
    assert_eq!(st, "failed");
    assert!(
        why.as_deref()
            .is_some_and(|w| w.starts_with("Only in Chinese so far")),
        "{why:?}"
    );
    // Three releases later it is told once, and left for a week
    sqlx::query("UPDATE media_requests SET tried = '[\"a\",\"b\",\"c\"]', status = 'sent', next_try_at = now() WHERE id = $1")
        .bind(m812)
        .execute(pool)
        .await
        .unwrap();
    tachyon_api::requests::tick(pool, Some(&t.enricher))
        .await
        .unwrap();
    let (st, why) = now(m812).await;
    assert_eq!(st, "failed");
    assert!(
        why.as_deref()
            .is_some_and(|w| w.starts_with("It's in the library, but only in Chinese")),
        "{why:?}"
    );
    let week: bool = sqlx::query_scalar(
        "SELECT next_try_at > now() + interval '6 days' FROM media_requests WHERE id = $1",
    )
    .bind(m812)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(week);
    let l = t.ok_as(&t.token, "GET", "/requests?scope=all", None).await;
    let mine = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"].as_str() == Some(&*m812.to_string()))
        .unwrap();
    assert_eq!(
        mine["progress"]["label"],
        "Here, but only in Chinese, so it's hidden"
    );
    assert_eq!(mine["hiddenTitleId"], c.to_string());
    assert_eq!(
        now(m813).await,
        (
            "sent".into(),
            Some("Sent Movie 813 2010 1080p WEB-SLOW".into())
        )
    );
    t.finish().await;
}

/// A SchroDrive with an API key gets it with every question, once it is entered.
#[tokio::test]
async fn schrodrive_is_asked_with_its_key() {
    let t = t!();
    let guard = axum::middleware::from_fn(
        |req: axum::extract::Request, next: axum::middleware::Next| async move {
            if req.headers().get("x-api-key").and_then(|v| v.to_str().ok()) == Some("s3cret") {
                next.run(req).await
            } else {
                axum::response::IntoResponse::into_response((
                    StatusCode::UNAUTHORIZED,
                    Json(json!({"ok": false, "error": "no key"})),
                ))
            }
        },
    );
    let url = serve(
        Router::new()
            .route("/api/status", get(|| async { Json(json!({"ok": true, "features": []})) }))
            .route("/api/search", get(|| async { Json(json!({"ok": true, "results": [{"title": "Movie 1", "size": 1, "seeders": 1, "magnetUrl": "magnet:?a"}]})) }))
            .layer(guard),
    )
    .await;
    let at = json!({"kind": "schrodrive", "url": url});
    t.native(json!({"indexer": at, "client": at})).await;
    let try_it = |target: &'static str| {
        let t = &t;
        async move {
            t.ok_as(
                &t.token,
                "POST",
                "/admin/requests/test",
                Some(json!({"target": target})),
            )
            .await
        }
    };
    let v = try_it("client").await;
    assert_eq!(v["ok"], false, "{v}");
    assert!(v["error"].as_str().unwrap().contains("API key"), "{v}");
    t.native(
        json!({"indexer": {"kind": "schrodrive", "url": url, "apiKey": "s3cret"}, "client": at}),
    )
    .await;
    for target in ["client", "indexer"] {
        let v = try_it(target).await;
        assert_eq!(v["ok"], true, "{target}: {v}");
    }
    t.finish().await;
}

/// What a site claims doesn't decide when SchroDrive can ask the trackers: a release nobody seeds
/// isn't sent when there is one that somebody does, and the list shows both numbers.
#[tokio::test]
async fn the_seeders_that_count_are_the_real_ones() {
    let t = t!();
    let sent: Arc<Mutex<Vec<String>>> = Arc::default();
    let searches: Arc<Mutex<u32>> = Arc::default();
    let (log, n) = (sent.clone(), searches.clone());
    let schro = serve(
        Router::new()
            .route(
                "/api/search",
                get(move || async move {
                    *n.lock().unwrap() += 1;
                    Json(json!({"ok": true, "results": [
                        {"title": "Movie 830 2010 1080p WEB DEAD", "size": 2_000_000_000u64, "seeders": 41, "magnetUrl": "magnet:?dead"},
                        {"title": "Movie 830 2010 1080p WEB GONE", "size": 2_000_000_000u64, "seeders": 30, "magnetUrl": "magnet:?gone"},
                        {"title": "Movie 830 2010 1080p WEB LIVE", "size": 2_000_000_000u64, "seeders": 6, "downloadUrl": "http://x/live"},
                        {"title": "Movie 830 2010 1080p WEB MYSTERY", "size": 2_000_000_000u64, "seeders": 2, "magnetUrl": "magnet:?mystery"},
                    ]}))
                }),
            )
            .route(
                "/api/seeders",
                axum::routing::post(|Json(b): Json<Value>| async move {
                    let counts: Vec<Value> = b["links"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|l| match l.as_str().unwrap() {
                            "magnet:?dead" | "magnet:?gone" => json!(0),
                            "http://x/live" => json!(7),
                            _ => Value::Null,
                        })
                        .collect();
                    Json(json!({"ok": true, "seeders": counts}))
                }),
            )
            .route(
                "/api/add",
                axum::routing::post(move |Json(b): Json<Value>| async move {
                    log.lock().unwrap().push(b["name"].as_str().unwrap().to_owned());
                    Json(json!({"ok": true}))
                }),
            ),
    )
    .await;
    let at = json!({"kind": "schrodrive", "url": schro});
    t.native(json!({"indexer": at, "client": at})).await;
    let id = t
        .ok_as(
            &t.token,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 830})),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    tachyon_api::requests::tick(t.cat.pool(), Some(&t.enricher))
        .await
        .unwrap();
    assert_eq!(*sent.lock().unwrap(), ["Movie 830 2010 1080p WEB LIVE"]);

    t.ok_as(&t.token, "GET", &format!("/requests/{id}/releases"), None)
        .await;
    let before = *searches.lock().unwrap();
    let named =
        |x: &str| json!({"title": format!("Movie 830 2010 1080p WEB {x}"), "indexer": null});
    let v = t
        .ok_as(
            &t.token,
            "POST",
            &format!("/requests/{id}/seeders"),
            Some(json!({"releases": [named("MYSTERY"), named("nothing like it"), named("DEAD"), named("LIVE")]})),
        )
        .await;
    assert_eq!(v, json!({"checked": true, "seeders": [null, null, 0, 7]}));
    assert_eq!(*searches.lock().unwrap(), before); // the list from a moment ago
    t.finish().await;
}

/// "Skip the queue", and a release picked by hand for debrid only.
#[tokio::test]
async fn a_request_can_skip_the_queue_and_stay_off_the_disk() {
    let t = t!();
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let knows: Arc<Mutex<bool>> = Arc::default();
    let (adds, starts, k) = (calls.clone(), calls.clone(), knows.clone());
    let schro = serve(
        Router::new()
            .route(
                "/api/status",
                get(move || async move {
                    Json(if *k.lock().unwrap() { json!({"ok": true, "features": ["add-fallback"]}) } else { json!({"ok": true}) })
                }),
            )
            .route(
                "/api/search",
                get(|| async {
                    Json(json!({"ok": true, "results": [
                        {"title": "Movie 820 2010 1080p WEB", "size": 2_000_000_000u64, "seeders": 5, "magnetUrl": "magnet:?xt=urn:btih:1"},
                        {"title": "Movie 820 2010 1080p SECRET", "size": 2_000_000_000u64, "seeders": 50, "downloadUrl": "indexer:x:1", "private": true},
                    ]}))
                }),
            )
            .route(
                "/api/add",
                axum::routing::post(move |Json(b): Json<Value>| async move {
                    adds.lock().unwrap().push(format!("add {} {}", b["name"].as_str().unwrap(), b["fallback"]));
                    Json(json!({"ok": true}))
                }),
            )
            .route(
                "/api/progress",
                get(|| async {
                    Json(json!({"ok": true, "torrents": [
                        {"name": "Movie 820 2010 1080p WEB", "state": "queued", "provider": "torbox", "providerName": "TorBox", "percent": 0, "size": 0, "speedBps": 0, "etaSecs": null, "seeders": null, "startId": "77"},
                    ]}))
                }),
            )
            .route(
                "/api/progress/start",
                axum::routing::post(move |Json(b): Json<Value>| async move {
                    starts.lock().unwrap().push(format!("start {} {}", b["provider"], b["id"]));
                    Json(json!({"ok": true}))
                }),
            ),
    )
    .await;
    let at = json!({"kind": "schrodrive", "url": schro});
    t.native(json!({"indexer": at, "client": at})).await;
    let id = t
        .ok_as(
            &t.token,
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 820})),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let pool = t.cat.pool();

    // Waiting to be looked for: to the front of the line
    let v = t
        .ok_as(&t.token, "POST", &format!("/requests/{id}/first"), None)
        .await;
    assert!(
        v["message"].as_str().unwrap().starts_with("It's next"),
        "{v}"
    );
    let old: bool =
        sqlx::query_scalar("SELECT updated_at < '2000-01-01' FROM media_requests WHERE id = $1")
            .bind(id.parse::<i64>().unwrap())
            .fetch_one(pool)
            .await
            .unwrap();
    assert!(old);

    // By hand, debrid only: refused by a SchroDrive that would use the disk anyway
    let list = t
        .ok_as(&t.token, "GET", &format!("/requests/{id}/releases"), None)
        .await;
    assert_eq!(list["fallback"], true);
    assert!(list["releases"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["private"] == true));
    let pick = |title: &str, fallback: Value| {
        let (t, path, b) = (
            &t,
            format!("/requests/{id}/release"),
            json!({"title": title, "fallback": fallback}),
        );
        async move { t.call("POST", &path, Some(b)).await }
    };
    let (st, v) = pick("Movie 820 2010 1080p WEB", json!(false)).await;
    assert_eq!(st, StatusCode::FAILED_DEPENDENCY, "{v}");
    assert!(calls.lock().unwrap().is_empty());
    *knows.lock().unwrap() = true;
    let (st, v) = pick("Movie 820 2010 1080p SECRET", json!(false)).await;
    assert_eq!(st, StatusCode::FAILED_DEPENDENCY, "{v}");
    let (st, v) = pick("Movie 820 2010 1080p WEB", json!(false)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    pick("Movie 820 2010 1080p WEB", Value::Null).await;
    assert_eq!(
        *calls.lock().unwrap(),
        [
            "add Movie 820 2010 1080p WEB false",
            "add Movie 820 2010 1080p WEB null"
        ]
    );

    // In TorBox's queue: started
    calls.lock().unwrap().clear();
    let l = t.ok_as(&t.token, "GET", "/requests", None).await;
    assert_eq!(l["items"][0]["progress"]["canSkipQueue"], true, "{l}");
    let v = t
        .ok_as(&t.token, "POST", &format!("/requests/{id}/first"), None)
        .await;
    assert_eq!(v["message"], "Started");
    assert_eq!(*calls.lock().unwrap(), ["start \"torbox\" \"77\""]);

    // The server's own setting: private ones aren't even looked at
    let c = t
        .ok_as(
            &t.token,
            "PUT",
            "/admin/requests/config",
            Some(json!({"client": {"fallback": false}})),
        )
        .await;
    assert_eq!(c["client"]["fallback"], false, "{c}");
    calls.lock().unwrap().clear();
    t.ok_as(
        &t.token,
        "POST",
        &format!("/admin/requests/{id}/retry"),
        None,
    )
    .await;
    sqlx::query("UPDATE media_requests SET tried = '[]'")
        .execute(pool)
        .await
        .unwrap();
    tachyon_api::requests::tick(pool, Some(&t.enricher))
        .await
        .unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        ["add Movie 820 2010 1080p WEB false"]
    );
    let (_, ben) = t.user("ben").await;
    let (st, _) = t
        .call_as(&ben, "POST", &format!("/requests/{id}/first"), None)
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    t.finish().await;
}
