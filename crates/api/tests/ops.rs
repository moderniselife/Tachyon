//! First-run setup, remote access (rate limiting, trusted proxies, remote bitrate cap, the
//! reachability test) and update notices, against a real Postgres (`TACHYON_TEST_DATABASE_URL`;
//! skipped with a note when unset or unreachable).

use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use axum::Router;
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::admin::{AdminHooks, ProbeResult};
use tachyon_api::remote::RemoteConfig;
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tachyon_source::{SourceConfig, SourceKind as CfgKind};
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
}

#[derive(Default)]
struct Admin {
    restart_ok: bool,
    restarted: Arc<AtomicBool>,
    /// What `apply_source_tuning` was last given, per source.
    tuned: Arc<std::sync::Mutex<Vec<(String, tachyon_api::ops::SourceTuning)>>>,
}

#[async_trait::async_trait]
impl AdminHooks for Admin {
    fn listen(&self) -> Option<String> {
        Some("0.0.0.0:8790".into())
    }
    async fn probe_config(&self, cfg: &SourceConfig) -> Option<ProbeResult> {
        let ok = match cfg.kind {
            CfgKind::Local => cfg.root.as_ref().is_some_and(|r| r.is_dir()),
            CfgKind::Http => cfg.base_url.contains("good"),
        };
        Some(ProbeResult {
            ok,
            health: if ok { "healthy" } else { "down" }.into(),
            status: None,
            latency_ms: 3,
            error: (!ok).then(|| "cannot reach it".into()),
            method: "test".into(),
            checked_at: Utc::now(),
        })
    }
    /// "filesrc" stands for a source from tachyon.toml with a 120 a minute budget.
    fn source_info(&self, name: &str) -> Option<tachyon_api::admin::SourceInfo> {
        (name == "filesrc").then(|| tachyon_api::admin::SourceInfo {
            kind: "http".into(),
            base_url: Some("https://files.example/dav".into()),
            has_auth: true,
            max_connections: 16,
            learned_requests_per_minute: None,
            file_tuning: tachyon_api::ops::SourceTuning {
                max_connections: Some(16),
                requests_per_minute: Some(120),
                ..Default::default()
            },
            ..Default::default()
        })
    }
    fn apply_source_tuning(&self, name: &str, t: &tachyon_api::ops::SourceTuning) -> bool {
        self.tuned.lock().unwrap().push((name.into(), t.clone()));
        true
    }
    fn can_restart(&self) -> bool {
        self.restart_ok
    }
    fn restart(&self) -> std::result::Result<(), String> {
        if self.restart_ok {
            self.restarted.store(true, Ordering::SeqCst);
            Ok(())
        } else {
            Err("not supervised".into())
        }
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: Option<String>,
    restarted: Arc<AtomicBool>,
    tuned: Arc<std::sync::Mutex<Vec<(String, tachyon_api::ops::SourceTuning)>>>,
}

#[derive(Default)]
struct Opts {
    remote: RemoteConfig,
    update_url: Option<String>,
    restart_ok: bool,
}

impl T {
    async fn new(o: Opts) -> Option<Self> {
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
            "tachyon_ops_{}_{}",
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
        let restarted = Arc::new(AtomicBool::new(false));
        let tuned = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_admin(Arc::new(Admin {
            restart_ok: o.restart_ok,
            restarted: restarted.clone(),
            tuned: tuned.clone(),
        }))
        .with_remote(o.remote);
        if let Some(u) = &o.update_url {
            state = state.with_update_url(u);
        }
        let app = Router::new().nest("/api/v1", router(state));
        Some(Self {
            app,
            cat,
            admin,
            name,
            token: None,
            restarted,
            tuned,
        })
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

    /// `peer` is the connection's address; `headers` are extra request headers.
    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        token: Option<&str>,
        peer: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, axum::http::HeaderMap, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let addr: SocketAddr = format!("{peer}:50000")
            .parse()
            .unwrap_or_else(|_| format!("[{peer}]:50000").parse().unwrap());
        req.extensions_mut().insert(ConnectInfo(addr));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            headers,
            if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap_or(Value::Null)
            },
        )
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (s, _, v) = self
            .send(method, path, body, self.token.as_deref(), "127.0.0.1", &[])
            .await;
        (s, v)
    }

    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.call("GET", path, None).await;
        assert_eq!(s, StatusCode::OK, "GET {path}: {v}");
        v
    }

    async fn setup_admin(&mut self) -> String {
        let (s, v) = self
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "root", "password": "correct horse"})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let tok = v["token"].as_str().unwrap().to_owned();
        self.token = Some(tok.clone());
        tok
    }
}

macro_rules! t {
    () => {
        t!(Opts::default())
    };
    ($o:expr) => {
        match T::new($o).await {
            Some(t) => t,
            None => return,
        }
    };
}

// ---- first-run setup ----------------------------------------------------------------------

#[tokio::test]
async fn wizard_flow_account_source_library_key() {
    let mut t = t!(Opts {
        restart_ok: true,
        ..Opts::default()
    });
    assert_eq!(t.get("/auth/setup").await["needed"], true);
    t.setup_admin().await;
    assert_eq!(t.get("/auth/setup").await["needed"], false);
    let (s, _) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "again", "password": "pw rehtona 2026"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "setup works once");

    let st = t.get("/admin/setup").await;
    assert_eq!(
        (
            st["libraries"].as_i64(),
            st["restartRequired"].as_bool(),
            st["canRestart"].as_bool()
        ),
        (Some(0), Some(false), Some(true))
    );

    // test a source without saving: a folder that exists, one that does not, and a bad kind
    let dir = std::env::temp_dir();
    let (s, v) = t
        .call(
            "POST",
            "/admin/sources/test",
            Some(json!({"kind": "local", "root": dir.to_str().unwrap()})),
        )
        .await;
    assert_eq!((s, v["ok"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
    let (_, v) = t
        .call(
            "POST",
            "/admin/sources/test",
            Some(json!({"kind": "local", "root": "/definitely/not/here"})),
        )
        .await;
    assert_eq!(v["ok"], false);
    assert!(v["error"].is_string());
    let (_, v) = t.call("POST", "/admin/sources/test", Some(json!({"kind": "http", "baseUrl": "https://good.example/dav", "user": "u", "password": "secret"}))).await;
    assert_eq!(v["ok"], true);
    assert!(
        !v.to_string().contains("secret"),
        "no secrets in the answer"
    );
    for bad in [
        json!({"kind": "smb"}),
        json!({"kind": "local", "root": "relative"}),
        json!({"kind": "http", "baseUrl": "ftp://x"}),
    ] {
        let (s, v) = t
            .call("POST", "/admin/sources/test", Some(bad.clone()))
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }

    // add it
    let add = json!({"name": "nas", "kind": "local", "root": dir.to_str().unwrap()});
    let (s, v) = t.call("POST", "/admin/sources", Some(add.clone())).await;
    assert_eq!(
        (s, v["restartRequired"].as_bool()),
        (StatusCode::CREATED, Some(true)),
        "{v}"
    );
    let (s, _) = t.call("POST", "/admin/sources", Some(add)).await;
    assert_eq!(s, StatusCode::CONFLICT, "names are unique");
    let (s, _) = t
        .call(
            "POST",
            "/admin/sources",
            Some(json!({"name": "Bad Name", "kind": "local", "root": "/x"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, v) = t.call("POST", "/admin/sources", Some(json!({"name": "dav", "kind": "http", "baseUrl": "https://good.example/dav", "user": "u", "password": "hunter2"}))).await;
    assert_eq!(v["name"], "dav");

    // it is in the catalog right away, without credentials, and the stored config keeps them for the server
    let listed = t.get("/admin/sources").await;
    let names: Vec<&str> = listed["sources"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["name"].as_str())
        .collect();
    assert_eq!(names, ["nas", "dav"]);
    assert!(!listed.to_string().contains("hunter2"));
    let stored: Value =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'extra_sources'")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(stored.as_array().unwrap().len(), 2);
    assert_eq!(stored[1]["password"], "hunter2");
    let settings = t.get("/admin/settings").await;
    assert!(
        !settings.to_string().contains("hunter2"),
        "the settings page never shows stored sources"
    );

    // libraries on it, for each kind the wizard offers
    for (name, kind) in [
        ("Movies", "movies"),
        ("Shows", "shows"),
        ("Anime", "anime"),
        ("Music", "music"),
        ("Photos", "photos"),
        ("Books", "books"),
    ] {
        let (s, v) = t.call("POST", "/admin/libraries", Some(json!({"name": name, "kind": kind, "rules": [{"sources": ["nas"], "pathPrefixes": [name.to_lowercase()]}]}))).await;
        assert_eq!(s, StatusCode::CREATED, "{kind}: {v}");
    }
    let st = t.get("/admin/setup").await;
    assert_eq!(st["libraries"], 6);
    assert_eq!(st["addedInWebApp"], json!(["nas", "dav"]));
    assert_eq!(
        st["restartRequired"], true,
        "the new sources are not serving yet"
    );

    // remove one
    let (s, _) = t.call("DELETE", "/admin/sources/dav", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t.call("DELETE", "/admin/sources/dav", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // TMDB key: junk is refused before any network call; empty clears
    let (s, _) = t
        .call(
            "POST",
            "/admin/setup/tmdb",
            Some(json!({"apiKey": "has spaces in it"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = t
        .call("POST", "/admin/setup/tmdb", Some(json!({"apiKey": ""})))
        .await;
    assert_eq!(
        (s, v["configured"].as_bool()),
        (StatusCode::OK, Some(false))
    );

    // restart
    assert!(!t.restarted.load(Ordering::SeqCst));
    let (s, _) = t.call("POST", "/admin/restart", None).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    assert!(t.restarted.load(Ordering::SeqCst));
    t.finish().await;
}

#[tokio::test]
async fn setup_routes_are_admin_only_and_restart_needs_a_supervisor() {
    let mut t = t!();
    let admin = t.setup_admin().await;
    let (s, _) = t
        .call(
            "POST",
            "/admin/users",
            Some(json!({"name": "kid", "password": "pw dik 2026"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, _, v) = t
        .send(
            "POST",
            "/auth/login",
            Some(json!({"username": "kid", "password": "pw dik 2026"})),
            None,
            "127.0.0.1",
            &[],
        )
        .await;
    let kid = v["token"].as_str().unwrap().to_owned();
    let routes = [
        ("GET", "/admin/setup"),
        ("POST", "/admin/setup/tmdb"),
        ("POST", "/admin/restart"),
        ("POST", "/admin/sources/test"),
        ("POST", "/admin/sources"),
        ("DELETE", "/admin/sources/x"),
        ("GET", "/admin/remote"),
        ("POST", "/admin/remote/nonce"),
        ("POST", "/admin/remote/check"),
        ("GET", "/admin/update"),
    ];
    for (m, p) in routes {
        let body = (m == "POST").then(|| json!({}));
        let (s, _, _) = t.send(m, p, body.clone(), None, "127.0.0.1", &[]).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{m} {p} without a token");
        let (s, _, _) = t.send(m, p, body, Some(&kid), "127.0.0.1", &[]).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{m} {p} as a non-admin");
    }
    let _ = admin;
    let (s, v) = t.call("POST", "/admin/restart", None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    t.finish().await;
}

// ---- rate limiting and trusted proxies ----------------------------------------------------

async fn login_as(
    t: &T,
    user: &str,
    pass: &str,
    peer: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, axum::http::HeaderMap, Value) {
    t.send(
        "POST",
        "/auth/login",
        Some(json!({"username": user, "password": pass})),
        None,
        peer,
        headers,
    )
    .await
}

#[tokio::test]
async fn login_is_rate_limited_per_address_and_user() {
    let mut t = t!();
    t.setup_admin().await;
    let (s, _, _) = login_as(&t, "root", "correct horse", "203.0.113.9", &[]).await;
    assert_eq!(s, StatusCode::OK);
    for i in 0..5 {
        let (s, _, v) = login_as(&t, "root", "pw gnorw 2026", "203.0.113.9", &[]).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "attempt {i}: {v}");
    }
    // locked out: even the right password is refused, with a Retry-After
    let (s, h, v) = login_as(&t, "root", "correct horse", "203.0.113.9", &[]).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{v}");
    assert_eq!(v["error"]["code"], "too_many_requests");
    let wait: u64 = h
        .get("retry-after")
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=5).contains(&wait), "first lock-out is 5 s, got {wait}");
    // user names are case-insensitive for the lock
    let (s, _, _) = login_as(&t, "ROOT", "correct horse", "203.0.113.9", &[]).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    // another address, and the same address with another name, are not locked
    let (s, _, _) = login_as(&t, "root", "correct horse", "203.0.113.10", &[]).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _, _) = login_as(&t, "nobody", "whatever", "203.0.113.9", &[]).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // a forwarded address from an untrusted peer does not dodge the lock
    let (s, _, _) = login_as(
        &t,
        "root",
        "correct horse",
        "203.0.113.9",
        &[("x-forwarded-for", "198.51.100.1")],
    )
    .await;
    assert_eq!(
        s,
        StatusCode::TOO_MANY_REQUESTS,
        "X-Forwarded-For is ignored from a stranger"
    );
    // unknown names are throttled the same way (no name probing by speed of lock-out)
    for _ in 0..5 {
        login_as(&t, "ghost", "x", "203.0.113.20", &[]).await;
    }
    let (s, _, _) = login_as(&t, "ghost", "x", "203.0.113.20", &[]).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    t.finish().await;
}

#[tokio::test]
async fn behind_a_trusted_proxy_clients_are_limited_individually() {
    let mut t = t!();
    t.setup_admin().await;
    // the proxy is loopback (trusted by default); two clients behind it
    for _ in 0..5 {
        login_as(
            &t,
            "root",
            "bad",
            "127.0.0.1",
            &[("x-forwarded-for", "198.51.100.1")],
        )
        .await;
    }
    let (s, _, _) = login_as(
        &t,
        "root",
        "correct horse",
        "127.0.0.1",
        &[("x-forwarded-for", "198.51.100.1")],
    )
    .await;
    assert_eq!(
        s,
        StatusCode::TOO_MANY_REQUESTS,
        "the attacker is locked out"
    );
    let (s, _, _) = login_as(
        &t,
        "root",
        "correct horse",
        "127.0.0.1",
        &[("x-forwarded-for", "198.51.100.2")],
    )
    .await;
    assert_eq!(
        s,
        StatusCode::OK,
        "another client behind the same proxy is not"
    );
    // a forged left-hand hop is ignored: the proxy appended the real address on the right
    let (s, _, _) = login_as(
        &t,
        "root",
        "correct horse",
        "127.0.0.1",
        &[("x-forwarded-for", "198.51.100.77, 198.51.100.1")],
    )
    .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    t.finish().await;
}

#[tokio::test]
async fn remote_page_reports_what_the_server_believes_about_the_caller() {
    let remote = RemoteConfig {
        trusted_proxies: vec!["10.0.0.0/8".parse().unwrap()],
        public_url: Some("http://tachyon.example.com".into()),
        ..RemoteConfig::default()
    };
    let mut t = t!(Opts {
        remote,
        ..Opts::default()
    });
    let tok = t.setup_admin().await;
    let ask = |peer: &'static str, h: Vec<(&'static str, &'static str)>| {
        let (t, tok) = (&t, tok.clone());
        async move {
            t.send("GET", "/admin/remote", None, Some(&tok), peer, &h)
                .await
                .2
        }
    };
    // via the trusted proxy, with a client address
    let v = ask("10.0.0.5", vec![("x-forwarded-for", "198.51.100.7")]).await;
    assert_eq!(
        (
            v["you"]["ip"].as_str(),
            v["you"]["lan"].as_bool(),
            v["you"]["viaTrustedProxy"].as_bool()
        ),
        (Some("198.51.100.7"), Some(false), Some(true))
    );
    assert_eq!(v["trustedProxies"], json!(["10.0.0.0/8"]));
    assert_eq!(v["publicUrl"], "http://tachyon.example.com");
    assert_eq!(v["publicUrlSource"], "config");
    let warns = v["warnings"].to_string();
    assert!(warns.contains("plain http"), "{warns}");
    assert!(v["snippets"]["nginx"]
        .as_str()
        .unwrap()
        .contains("tachyon.example.com"));
    assert!(v["lanUrls"]
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u.as_str().unwrap().ends_with(":8790")));
    // a LAN client talking directly
    let v = ask("192.168.1.20", vec![]).await;
    assert_eq!(
        (v["you"]["ip"].as_str(), v["you"]["lan"].as_bool()),
        (Some("192.168.1.20"), Some(true))
    );
    // a stranger who sets the header is not believed, and is told why
    let v = ask("203.0.113.9", vec![("x-forwarded-for", "10.1.1.1")]).await;
    assert_eq!(
        (v["you"]["ip"].as_str(), v["you"]["lan"].as_bool()),
        (Some("203.0.113.9"), Some(false))
    );
    assert!(v["warnings"].to_string().contains("not in trusted_proxies"));
    // the saved public URL wins over the file
    let (s, _) = t
        .call(
            "PUT",
            "/admin/settings",
            Some(json!({"public_url": "https://tv.example.org"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let v = ask("192.168.1.20", vec![]).await;
    assert_eq!(
        (v["publicUrl"].as_str(), v["publicUrlSource"].as_str()),
        (Some("https://tv.example.org"), Some("setting"))
    );
    t.finish().await;
}

// ---- remote bitrate cap -------------------------------------------------------------------

#[tokio::test]
async fn remote_clients_get_the_bitrate_cap_on_play() {
    let remote = RemoteConfig {
        remote_max_bitrate_kbps: 4000,
        ..RemoteConfig::default()
    };
    let mut t = t!(Opts {
        remote,
        ..Opts::default()
    });
    let tok = t.setup_admin().await;
    let c = &t.cat;
    let src = c
        .upsert_source(
            "webdav",
            SourceKind::Http,
            &json!({"base_url": "https://dav.example.com"}),
        )
        .await
        .unwrap();
    let movie = c
        .upsert_movie(&NewTitle {
            year: Some(1999),
            ..NewTitle::new("The Matrix")
        })
        .await
        .unwrap();
    let f = c
        .upsert_file(
            src,
            "movies/The Matrix (1999).mp4",
            5_000_000,
            None,
            None,
            &json!({}),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, movie).await.unwrap();
    let path = format!("/titles/{}/play", movie.0);
    // This test server has no transcoder, so the only visible trace of the cap is the note that
    // a profile was applied: it appears for a remote client and not for a LAN one.
    let (s, _, lan) = t
        .send("POST", &path, None, Some(&tok), "192.168.1.20", &[])
        .await;
    assert_eq!(s, StatusCode::OK, "{lan}");
    assert!(
        lan["reasons"].as_array().unwrap().is_empty(),
        "LAN clients are not capped: {lan}"
    );
    let (s, _, remote) = t
        .send("POST", &path, None, Some(&tok), "203.0.113.9", &[])
        .await;
    assert_eq!(s, StatusCode::OK, "{remote}");
    assert!(
        !remote["reasons"].as_array().unwrap().is_empty(),
        "remote clients go through the decision: {remote}"
    );
    // behind a trusted proxy the forwarded address decides
    let (_, _, via) = t
        .send(
            "POST",
            &path,
            None,
            Some(&tok),
            "127.0.0.1",
            &[("x-forwarded-for", "10.1.2.3")],
        )
        .await;
    assert!(
        via["reasons"].as_array().unwrap().is_empty(),
        "a LAN client behind the proxy is local"
    );
    let (_, _, via) = t
        .send(
            "POST",
            &path,
            None,
            Some(&tok),
            "127.0.0.1",
            &[("x-forwarded-for", "198.51.100.7")],
        )
        .await;
    assert!(
        !via["reasons"].as_array().unwrap().is_empty(),
        "an internet client behind the proxy is remote"
    );
    // a saved 0 turns the cap off
    t.call(
        "PUT",
        "/admin/settings",
        Some(json!({"remote_max_bitrate_kbps": 0})),
    )
    .await;
    let (_, _, remote) = t
        .send("POST", &path, None, Some(&tok), "203.0.113.9", &[])
        .await;
    assert!(
        remote["reasons"].as_array().unwrap().is_empty(),
        "the setting overrides the file"
    );
    t.finish().await;
}

// ---- reachability self-test ---------------------------------------------------------------

#[tokio::test]
async fn reachability_test_uses_a_server_issued_nonce() {
    let mut t = t!();
    let tok = t.setup_admin().await;
    // nothing to test yet
    let (s, _) = t.call("POST", "/admin/remote/nonce", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = t
        .call(
            "POST",
            "/admin/remote/nonce",
            Some(json!({"publicUrl": "https://tv.example.org/"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let nonce = v["nonce"].as_str().unwrap().to_owned();
    assert_eq!(
        v["url"],
        format!("https://tv.example.org/api/v1/health?nonce={nonce}")
    );

    // the check before anything arrived
    let (_, v) = t
        .call(
            "POST",
            "/admin/remote/check",
            Some(json!({"nonce": nonce, "ok": false, "error": "Failed to fetch"})),
        )
        .await;
    assert_eq!(
        (v["reachable"].as_bool(), v["arrived"].as_bool()),
        (Some(false), Some(false))
    );
    assert!(v["message"].as_str().unwrap().contains("did not answer"));

    // the public endpoint: no token, answers cross-origin, echoes only nonces this server issued
    let (s, h, v) = t
        .send(
            "GET",
            &format!("/health?nonce={nonce}"),
            None,
            None,
            "198.51.100.4",
            &[("host", "tv.example.org")],
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h.get("access-control-allow-origin").unwrap(), "*");
    assert_eq!(
        (v["ok"].as_bool(), v["nonce"].as_str()),
        (Some(true), Some(nonce.as_str()))
    );
    let (_, _, v) = t
        .send(
            "GET",
            "/health?nonce=forged",
            None,
            None,
            "198.51.100.4",
            &[],
        )
        .await;
    assert_eq!(
        (v["ok"].as_bool(), v["nonce"].is_null()),
        (Some(true), true)
    );
    let (_, _, v) = t
        .send("GET", "/health", None, None, "198.51.100.4", &[])
        .await;
    assert!(v["nonce"].is_null());

    // success: the browser got the nonce back and the server saw it arrive
    let (_, v) = t
        .call(
            "POST",
            "/admin/remote/check",
            Some(json!({"nonce": nonce, "ok": true})),
        )
        .await;
    assert_eq!(
        (
            v["reachable"].as_bool(),
            v["arrived"].as_bool(),
            v["arrivedVia"].as_str(),
            v["arrivedFrom"].as_str()
        ),
        (
            Some(true),
            Some(true),
            Some("tv.example.org"),
            Some("198.51.100.4")
        )
    );
    // the browser could not read the answer although it arrived
    let (_, v) = t
        .call(
            "POST",
            "/admin/remote/check",
            Some(json!({"nonce": nonce, "ok": false})),
        )
        .await;
    assert_eq!(
        (v["reachable"].as_bool(), v["arrived"].as_bool()),
        (Some(false), Some(true))
    );
    assert!(v["message"].as_str().unwrap().contains("mixed content"));
    // something else answered: the browser read a reply, but never from this server
    let (_, v) = t
        .call(
            "POST",
            "/admin/remote/check",
            Some(json!({"nonce": "0123456789abcdef0123456789abcdef", "ok": true})),
        )
        .await;
    assert_eq!(
        (v["reachable"].as_bool(), v["arrived"].as_bool()),
        (Some(false), Some(false))
    );
    assert!(v["message"].as_str().unwrap().contains("not this server"));
    let _ = tok;
    t.finish().await;
}

// ---- update notices -----------------------------------------------------------------------

async fn release_server(body: &'static str) -> (String, Arc<AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let hits = Arc::new(AtomicUsize::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/latest", listener.local_addr().unwrap());
    let h = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            h.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf).await;
            let res = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            let _ = s.write_all(res.as_bytes()).await;
        }
    });
    (url, hits)
}

#[tokio::test]
async fn update_notice_checks_github_rarely_and_can_be_turned_off() {
    let (url, hits) = release_server(r#"{"tag_name":"v99.0.0","html_url":"https://github.com/moderniselife/Tachyon/releases/tag/v99.0.0","body":"Big release","draft":false,"prerelease":false}"#).await;
    let mut t = t!(Opts {
        update_url: Some(url),
        ..Opts::default()
    });
    t.setup_admin().await;
    let v = t.get("/admin/update").await;
    assert_eq!(v["enabled"], true);
    assert_eq!(v["current"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        (
            v["latest"].as_str(),
            v["updateAvailable"].as_bool(),
            v["notes"].as_str()
        ),
        (Some("99.0.0"), Some(true), Some("Big release"))
    );
    assert!(v["url"].as_str().unwrap().contains("/releases/tag/v99.0.0"));
    assert!(v["checkedAt"].is_string());
    assert!(
        v["install"]["command"]
            .as_str()
            .unwrap()
            .contains("docker compose pull")
            || v["install"]["command"]
                .as_str()
                .unwrap()
                .contains("install.sh")
    );
    for _ in 0..3 {
        t.get("/admin/update").await;
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "one request, however often the dashboard asks"
    );

    // turned off: no answer from GitHub is shown and none is fetched
    let (s, _) = t
        .call(
            "PUT",
            "/admin/settings",
            Some(json!({"update_check_enabled": false})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let v = t.get("/admin/update").await;
    assert_eq!(
        (v["enabled"].as_bool(), v["updateAvailable"].as_bool()),
        (Some(false), Some(false))
    );
    assert!(v["latest"].is_null());
    t.finish().await;
}

#[tokio::test]
async fn update_check_can_be_disabled_in_the_config() {
    let (url, hits) =
        release_server(r#"{"tag_name":"v99.0.0","html_url":"x","draft":false,"prerelease":false}"#)
            .await;
    let mut t = t!(Opts {
        update_url: Some(url),
        remote: RemoteConfig {
            update_check: false,
            ..RemoteConfig::default()
        },
        ..Opts::default()
    });
    t.setup_admin().await;
    let v = t.get("/admin/update").await;
    assert_eq!(v["enabled"], false);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    t.finish().await;
}

// ---- per-source settings ------------------------------------------------------------------

fn source<'a>(list: &'a Value, name: &str) -> &'a Value {
    list["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == name)
        .unwrap_or_else(|| panic!("no source {name} in {list}"))
}

#[tokio::test]
async fn source_settings_override_the_config_file_and_apply_live() {
    let mut t = t!();
    t.setup_admin().await;
    t.cat
        .upsert_source(
            "filesrc",
            SourceKind::Http,
            &json!({"base_url": "https://files.example/dav"}),
        )
        .await
        .unwrap();
    // Before any edit: the config file's budget, not overridden.
    let list = t.get("/admin/sources").await;
    let r = &source(&list, "filesrc")["tuning"]["requestsPerMinute"];
    assert_eq!(
        (
            r["value"].clone(),
            r["default"].clone(),
            r["overridden"].clone()
        ),
        (json!(120), json!(120), json!(false))
    );

    let (s, v) = t
        .call(
            "PUT",
            "/admin/sources/filesrc/settings",
            Some(json!({"requestsPerMinute": 60, "startChunkSeconds": 12.5, "maxConnections": 4})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["appliedNow"], true);
    assert_eq!(
        v["restartRequired"],
        json!(["maxConnections"]),
        "only the connection limit waits for a restart"
    );
    let tuned = t.tuned.lock().unwrap().clone();
    let (name, now) = tuned.last().unwrap();
    assert_eq!(
        (
            name.as_str(),
            now.requests_per_minute,
            now.start_chunk_seconds
        ),
        ("filesrc", Some(60), Some(12.5))
    );
    let stored: Value =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'source_overrides'")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(stored["filesrc"]["requests_per_minute"], 60);

    let list = t.get("/admin/sources").await;
    let tuning = &source(&list, "filesrc")["tuning"];
    assert_eq!(
        tuning["requestsPerMinute"],
        json!({"value": 60, "default": 120, "overridden": true})
    );
    assert_eq!(tuning["maxConnections"]["value"], 4);
    assert_eq!(
        source(&list, "filesrc")["restartPending"],
        true,
        "4 connections saved, 16 open on the running source"
    );

    // null goes back to the config file's value; the others stay.
    let (s, _) = t
        .call(
            "PUT",
            "/admin/sources/filesrc/settings",
            Some(json!({"requestsPerMinute": null})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let list = t.get("/admin/sources").await;
    let tuning = &source(&list, "filesrc")["tuning"];
    assert_eq!(
        tuning["requestsPerMinute"],
        json!({"value": 120, "default": 120, "overridden": false})
    );
    assert_eq!(tuning["startChunkSeconds"]["value"], 12.5);
    assert_eq!(
        t.tuned
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .requests_per_minute,
        Some(120)
    );

    // Bad input and unknown things are refused; nothing is saved.
    for bad in [
        json!({"requestsPerMinute": 0}),
        json!({"slowMs": 5}),
        json!({"maxConnections": 1000}),
        json!({"startChunkSeconds": -1}),
        json!({"linkCacheSecs": 1.5}),
        json!({"nonsense": 1}),
    ] {
        let (s, v) = t
            .call("PUT", "/admin/sources/filesrc/settings", Some(bad.clone()))
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    let (s, _) = t
        .call(
            "PUT",
            "/admin/sources/nope/settings",
            Some(json!({"slowMs": 500})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // The address of a config-file source is edited in the file.
    let (s, v) = t
        .call(
            "PUT",
            "/admin/sources/filesrc/settings",
            Some(json!({"baseUrl": "https://elsewhere.example"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert!(v.to_string().contains("tachyon.toml"));
    // Admin only.
    let (s, _, _) = t
        .send(
            "PUT",
            "/admin/sources/filesrc/settings",
            Some(json!({"slowMs": 500})),
            None,
            "127.0.0.1",
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    t.finish().await;
}

#[tokio::test]
async fn web_sources_edit_address_and_credentials_but_never_return_the_password() {
    let mut t = t!();
    t.setup_admin().await;
    let (s, v) = t.call("POST", "/admin/sources", Some(json!({"name": "dav", "kind": "http", "baseUrl": "https://good.example/dav", "user": "u", "password": "hunter2", "maxConnections": 8}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let list = t.get("/admin/sources").await;
    let dav = source(&list, "dav");
    assert_eq!(
        (
            dav["webAdded"].clone(),
            dav["user"].clone(),
            dav["hasAuth"].clone()
        ),
        (json!(true), json!("u"), json!(true))
    );
    assert_eq!(
        dav["tuning"]["maxConnections"]["default"], 8,
        "a web source's default is what it was added with"
    );

    let (s, v) = t.call("PUT", "/admin/sources/dav/settings", Some(json!({"baseUrl": "https://other.example/dav", "user": "me", "password": "n3w-secret", "linkCacheSecs": 0}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let restart = v["restartRequired"].to_string();
    assert!(
        restart.contains("baseUrl") && restart.contains("password"),
        "{restart}"
    );
    let stored: Value =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'extra_sources'")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(
        (
            stored[0]["base_url"].clone(),
            stored[0]["user"].clone(),
            stored[0]["password"].clone()
        ),
        (
            json!("https://other.example/dav"),
            json!("me"),
            json!("n3w-secret")
        )
    );

    // Nothing the admin API sends back carries either password.
    for path in ["/admin/sources", "/admin/settings", "/admin/setup"] {
        let body = t.get(path).await.to_string();
        assert!(
            !body.contains("n3w-secret") && !body.contains("hunter2"),
            "{path} leaked a password"
        );
    }
    let (_, v) = t
        .call(
            "PUT",
            "/admin/sources/dav/settings",
            Some(json!({"slowMs": 4000})),
        )
        .await;
    assert!(!v.to_string().contains("n3w-secret"));
    // An empty password is refused; null removes it.
    let (s, _) = t
        .call(
            "PUT",
            "/admin/sources/dav/settings",
            Some(json!({"password": ""})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .call(
            "PUT",
            "/admin/sources/dav/settings",
            Some(json!({"password": null, "baseUrl": "ftp://x"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a bad address saves nothing");
    let (s, _) = t
        .call(
            "PUT",
            "/admin/sources/dav/settings",
            Some(json!({"password": null})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let stored: Value =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'extra_sources'")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert!(stored[0].get("password").is_none());
    t.finish().await;
}

#[tokio::test]
async fn saved_overrides_are_applied_over_a_source_config() {
    let mut cfg: SourceConfig = serde_json::from_value(json!({"name": "a", "kind": "http", "base_url": "https://x.example", "max_connections": 16, "requests_per_minute": 100})).unwrap();
    let overrides = json!({"a": {"max_connections": 4, "requests_per_minute": 30, "slow_ms": 2000}, "b": {"max_connections": 99}});
    tachyon_api::ops::apply_source_overrides(&mut cfg, &overrides);
    assert_eq!(
        (
            cfg.max_connections,
            cfg.requests_per_minute,
            cfg.slow_ms,
            cfg.link_cache_secs
        ),
        (4, Some(30), Some(2000), None)
    );
}
