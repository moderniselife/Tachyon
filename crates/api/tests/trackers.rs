//! Private trackers and the Downloads page, against a tracker and a SchroDrive that are stand-ins,
//! and a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::Request as Req;
use axum::http::{Request, StatusCode};
use axum::response::IntoResponse;
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::fulfil::{search, send, Client, Indexer};
use tachyon_api::trackers::Tracker;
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

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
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
            "tachyon_trackers_{}_{}",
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
}

type Log = Arc<Mutex<Vec<(String, Value)>>>;

/// A stand-in for both a tracker's Torznab feed and SchroDrive. `log` is every request it got.
async fn fake(enabled: bool) -> (String, Log) {
    let log: Log = Default::default();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let (seen, me) = (log.clone(), base.clone());
    let app = Router::new().fallback(move |r: Req| {
        let (seen, me) = (seen.clone(), me.clone());
        async move {
            let what = format!("{} {}", r.method(), r.uri());
            let bytes = r.into_body().collect().await.unwrap().to_bytes();
            seen.lock().unwrap().push((what.clone(), serde_json::from_slice(&bytes).unwrap_or(Value::Null)));
            let js = |v: Value| ([("content-type", "application/json")], v.to_string()).into_response();
            let (m, path) = what.split_once(' ').unwrap();
            match (m, path.split('?').next().unwrap()) {
                ("GET", "/feed/api") if !path.contains("apikey=good") => {
                    r#"<?xml version="1.0"?><error code="100" description="Invalid API Key"/>"#.into_response()
                }
                ("GET", "/feed/api") => format!(r#"<rss><channel><item><title>Rare.Film.2024.1080p.WEB</title><size>4000000000</size>
                    <enclosure url="{me}/dl/1?passkey=pk" length="1"/><torznab:attr name="seeders" value="5"/>
                    <torznab:attr name="minimumseedtime" value="3600"/></item></channel></rss>"#).into_response(),
                ("GET", "/dl/1") => "d8:announce3:x:y4:infod4:name1:aee".into_response(),
                ("GET", "/api/search") => js(json!({ "results": [] })),
                ("GET", "/api/local-torrents") if !enabled => js(json!({ "ok": true, "enabled": false, "torrents": [] })),
                ("GET", "/api/local-torrents") => js(json!({ "ok": true, "enabled": true, "status": { "free_bytes": 5 }, "trackers": [],
                    "torrents": [{ "hash": "aa", "need_met": false, "path": "/secret/place", "files": [{ "path": "x" }] }] })),
                ("GET", "/api/local-torrents/vpn") => js(json!({ "ok": true, "enabled": true, "vpn": { "state": "off", "from": null } })),
                ("PUT", "/api/local-torrents/vpn") => js(json!({ "ok": true, "vpn": { "state": "connected", "kind": "wireguard" } })),
                ("POST", "/api/local-torrents/vpn/check") => js(json!({ "ok": true, "hidden": true, "inside": { "address": "1.2.3.4", "dns_seen_as": ["1.2.3.4"] }, "outside": { "address": "5.6.7.8" } })),
                ("POST" | "PUT" | "DELETE", p) if p.starts_with("/api/local-torrents") => js(json!({ "ok": true, "hash": "aa", "removed": false })),
                ("GET", "/api/indexers") => js(json!({ "ok": true, "problems": [], "prowlarr": true, "indexers": [
                    { "id": "0a1b", "name": "Site", "last_ok": 5, "settings": [{ "name": "cat-id", "options": { "size_desc": "Size" } }] }] })),
                ("POST", "/api/indexers/import") => js(json!({ "ok": true, "import": { "added": ["A"], "needs_login": ["B"], "already": [], "not_available": [] } })),
                ("POST", "/api/indexers/0a1b/test") => js(json!({ "ok": true, "results": 0, "error": "The site is down" })),
                ("POST", "/api/indexers") => (StatusCode::BAD_REQUEST, js(json!({ "ok": false, "error": "There is no tracker called \"x\"" }))).into_response(),
                ("PUT" | "DELETE", "/api/indexers/0a1b") => js(json!({ "ok": true, "indexer": { "id": "0a1b", "retry_at": null } })),
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
    });
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (base, log)
}

fn tracker(base: &str) -> Tracker {
    Tracker {
        id: "t1".into(),
        name: "Private".into(),
        kind: "torznab".into(),
        url: format!("{base}/feed/api"),
        api_key: "good".into(),
        ratio: Some(1.0),
        hours: Some(72.0),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_private_release_reaches_schrodrive_as_a_file_and_never_as_a_link() {
    let (base, log) = fake(true).await;
    let ix = Indexer {
        kind: "schrodrive".into(),
        url: base.clone(),
        trackers: vec![tracker(&base)],
        ..Default::default()
    };
    let cl = Client {
        kind: "schrodrive".into(),
        url: base.clone(),
        trackers: vec![tracker(&base)],
        ..Default::default()
    };
    let rs = search(&ix, "Rare Film 2024", true).await.unwrap();
    assert_eq!(rs.len(), 1);
    assert!(rs[0].magnet.is_none() && rs[0].last);
    send(&cl, &rs[0]).await.unwrap();
    // The same search again is answered from memory
    search(&ix, "Rare Film 2024", true).await.unwrap();
    let log = log.lock().unwrap();
    assert_eq!(log.iter().filter(|l| l.0.contains("/feed/api")).count(), 1);
    assert!(
        !log.iter().any(|l| l.0.contains("/api/add")),
        "nothing for debrid"
    );
    let (_, sent) = log
        .iter()
        .find(|l| l.0 == "POST /api/local-torrents")
        .unwrap();
    assert!(sent["torrent"].as_str().unwrap().starts_with("ZDg6"));
    assert_eq!(sent["need"]["minutes"], 60);
    assert_eq!(sent["tracker"]["minutes"], 4320.0);
    assert!(
        !sent.to_string().contains("pk"),
        "the download link stays here: {sent}"
    );
}

#[tokio::test]
async fn nothing_is_downloaded_from_the_tracker_when_schrodrive_cant_take_it() {
    let (base, log) = fake(false).await;
    let ix = Indexer {
        trackers: vec![tracker(&base)],
        ..Default::default()
    };
    let cl = Client {
        kind: "schrodrive".into(),
        url: base.clone(),
        trackers: vec![tracker(&base)],
        ..Default::default()
    };
    let rs = search(&ix, "Rare Film 2024", true).await.unwrap();
    let e = send(&cl, &rs[0]).await.unwrap_err();
    assert!(e.contains("LOCAL_TORRENTS_ENABLED"), "{e}");
    assert!(!log.lock().unwrap().iter().any(|l| l.0.contains("/dl/")));
}

#[tokio::test]
async fn trackers_are_saved_without_showing_their_keys_and_can_be_tested() {
    let Some(t) = T::new().await else { return };
    let (base, _) = fake(true).await;
    let list = |key: Value| json!([{ "name": "Private", "kind": "torznab", "url": format!("{base}/feed/api"), "apiKey": key, "hours": 72 }]);
    let (s, v) = t
        .call(
            "POST",
            "/admin/requests/test",
            Some(json!({ "target": "tracker", "tracker": 0, "trackers": list(json!("bad")) })),
        )
        .await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::OK, Some("Private: Invalid API Key"))
    );
    let (_, v) = t
        .call(
            "POST",
            "/admin/requests/test",
            Some(json!({ "target": "tracker", "tracker": 0, "trackers": list(json!("good")) })),
        )
        .await;
    assert_eq!(v, json!({ "ok": true, "results": 1 }));
    let (s, v) = t
        .call(
            "PUT",
            "/admin/requests/config",
            Some(json!({ "mode": "native", "trackers": list(json!("good")) })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(!v.to_string().contains("good"));
    let (_, v) = t.call("GET", "/admin/requests/config", None).await;
    assert_eq!(
        (
            v["trackers"][0]["hasKey"].as_bool(),
            v["trackers"][0]["hours"].as_f64()
        ),
        (Some(true), Some(72.0))
    );
    // Saving other settings leaves them, and saving them back without a key keeps it
    t.call(
        "PUT",
        "/admin/requests/config",
        Some(json!({ "autoApprove": true })),
    )
    .await;
    let (_, v) = t.call("GET", "/admin/requests/config", None).await;
    let (_, v) = t
        .call(
            "POST",
            "/admin/requests/test",
            Some(json!({ "target": "tracker", "trackers": v["trackers"] })),
        )
        .await;
    assert_eq!(v["ok"], true, "{v}");
    t.finish().await;
}

#[tokio::test]
async fn the_downloads_page_goes_through_to_schrodrive() {
    let Some(t) = T::new().await else { return };
    let (_, v) = t.call("GET", "/admin/torrents", None).await;
    assert_eq!(v, json!({ "configured": false, "enabled": false }));
    let (s, v) = t
        .call(
            "POST",
            "/admin/torrents",
            Some(json!({ "magnet": "magnet:?xt=urn:btih:x" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (base, log) = fake(true).await;
    t.call(
        "PUT",
        "/admin/requests/config",
        Some(json!({ "client": { "kind": "schrodrive", "url": base } })),
    )
    .await;
    let (s, v) = t.call("GET", "/admin/torrents", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            v["status"]["freeBytes"].as_i64(),
            v["torrents"][0]["needMet"].as_bool()
        ),
        (Some(5), Some(false))
    );
    assert!(!v.to_string().contains("secret"));
    let (_, v) = t.call("GET", "/admin/torrent-vpn", None).await;
    assert_eq!(v["vpn"]["state"], "off", "{v}");
    let (s, _) = t.call("PUT", "/admin/torrent-vpn", Some(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, v) = t
        .call(
            "PUT",
            "/admin/torrent-vpn",
            Some(json!({ "config": "[Interface]" })),
        )
        .await;
    assert_eq!(v["state"], "connected", "{v}");
    let (_, v) = t.call("POST", "/admin/torrent-vpn/check", None).await;
    assert_eq!(
        (&v["hidden"], &v["inside"]["dnsSeenAs"]),
        (&json!(true), &json!(["1.2.3.4"]))
    );
    let hash = "ab".repeat(20);
    for (m, p, b) in [
        ("POST", format!("/admin/torrents/{hash}/pause"), None),
        (
            "DELETE",
            format!("/admin/torrents/{hash}?files=true&keepOwing=true"),
            None,
        ),
        (
            "PUT",
            "/admin/torrent-limits".into(),
            Some(json!({ "downKbps": 5, "upKbps": 0 })),
        ),
        (
            "PUT",
            "/admin/torrent-trackers/t.example.org".into(),
            Some(json!({ "name": "T", "ratio": 1, "keepRatio": 1 })),
        ),
    ] {
        let (s, v) = t.call(m, &p, b).await;
        assert_eq!(s, StatusCode::OK, "{m} {p}: {v}");
    }
    for (m, p) in [
        ("POST", "/admin/torrents/nope/pause".to_string()),
        ("POST", format!("/admin/torrents/{hash}/explode")),
    ] {
        assert_eq!(t.call(m, &p, None).await.0, StatusCode::NOT_FOUND);
    }
    let log = log.lock().unwrap().clone();
    let got: Vec<&str> = log.iter().map(|l| l.0.as_str()).collect();
    assert!(
        got.contains(
            &format!("DELETE /api/local-torrents/{hash}?files=true&keep_owing=true").as_str()
        ),
        "{got:?}"
    );
    let rules = &log
        .iter()
        .find(|l| l.0 == "PUT /api/local-torrents/trackers/t.example.org")
        .unwrap()
        .1;
    assert_eq!(
        (rules["ratio"].as_f64(), rules["keep_ratio"].as_f64()),
        (Some(1.0), Some(1.0))
    );
    t.finish().await;
}

#[tokio::test]
async fn the_indexers_page_goes_through_to_schrodrive() {
    let Some(t) = T::new().await else { return };
    let (_, v) = t.call("GET", "/admin/indexers", None).await;
    assert_eq!(v, json!({ "configured": false }));
    let (base, log) = fake(false).await;
    t.call(
        "PUT",
        "/admin/requests/config",
        Some(json!({ "client": { "kind": "schrodrive", "url": base } })),
    )
    .await;
    let (s, v) = t.call("GET", "/admin/indexers", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["searched"], &v["localTorrents"], &v["prowlarr"]),
        (&json!(false), &json!(false), &json!(true))
    );
    assert_eq!(v["indexers"][0]["lastOk"], 5);
    assert_eq!(
        v["indexers"][0]["settings"][0]["options"],
        json!({ "size_desc": "Size" }),
        "values that go back must not change"
    );
    let (_, v) = t.call("POST", "/admin/indexers/import", None).await;
    assert_eq!(v["needsLogin"], json!(["B"]));
    let (s, v) = t.call("POST", "/admin/indexers/0a1b/test", None).await;
    assert_eq!(
        (s, &v["error"]),
        (StatusCode::OK, &json!("The site is down"))
    );
    let (s, v) = t
        .call(
            "POST",
            "/admin/indexers",
            Some(json!({ "definition": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["error"]["message"]
        .as_str()
        .unwrap()
        .contains("no tracker called"));
    let set = json!({ "url": "https://a.example/", "settings": { "cat-id": "size_desc" } });
    let (s, _) = t
        .call("PUT", "/admin/indexers/0a1b", Some(set.clone()))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        t.call("DELETE", "/admin/indexers/0a1b", None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        t.call("DELETE", "/admin/indexers/..%2Flocal-torrents", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // An older SchroDrive has no such page
    let (_, v) = t.call("GET", "/admin/indexers/available", None).await;
    assert!(v["error"]["message"]
        .as_str()
        .unwrap()
        .contains("0.17 or newer"));
    {
        let log = log.lock().unwrap();
        let (_, sent) = log
            .iter()
            .find(|l| l.0 == "PUT /api/indexers/0a1b")
            .unwrap();
        assert_eq!(*sent, set);
    }
    t.finish().await;
}
