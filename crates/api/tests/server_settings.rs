//! Admin > Server settings, against a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a
//! note when unset or unreachable): settings from every group round-trip and are written into a
//! real `tachyon.toml` (comments kept), secrets never come back, the first-start copy matches the
//! file and runs once, bad values are refused, history and undo, backups and restore.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::admin::{AdminHooks, ConfigEntry};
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

struct Admin {
    path: PathBuf,
    boot: BTreeMap<String, Value>,
}

#[async_trait::async_trait]
impl AdminHooks for Admin {
    fn config_path(&self) -> Option<PathBuf> {
        Some(self.path.clone())
    }
    fn boot_settings(&self) -> Option<BTreeMap<String, Value>> {
        Some(self.boot.clone())
    }
    fn config_info(&self) -> Vec<ConfigEntry> {
        // what the file said when the server started
        vec![ConfigEntry {
            key: "segment_mb".into(),
            value: json!(8),
            note: String::new(),
        }]
    }
}

const FILE: &str = r#"# Tachyon config, written by hand
listen = "0.0.0.0:8790"           # the port
cache_dir = "/var/lib/tachyon"
database_url = "postgres://tachyon:dbpassword-xyz@127.0.0.1/tachyon"
token_key = "token-key-secret-123"

# streaming
segment_mb = 8   # keep this comment
fanart_api_key = "fanart-key-from-file"

[media]
# tagging
enabled = true

[[sources]]
name = "dav"
kind = "http"
base_url = "https://dav.example.com/dav"
user = "me"
password = "source-password-999"
"#;

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    dir: tempfile::TempDir,
    file: PathBuf,
}

impl T {
    async fn new() -> Option<Self> {
        Self::with_file(Some(FILE)).await
    }

    async fn with_file(text: Option<&str>) -> Option<Self> {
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
            "tachyon_srvset_{}_{}",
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
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tachyon.toml");
        if let Some(t) = text {
            std::fs::write(&file, t).unwrap();
        }
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_admin(Arc::new(Admin {
            path: file.clone(),
            boot: BTreeMap::new(),
        }));
        let app = Router::new().nest("/api/v1", router(state));
        let mut t = Self {
            app,
            cat,
            admin,
            name,
            token: String::new(),
            dir,
            file,
        };
        let (s, v) = t
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "root", "password": "correct horse"})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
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

    async fn raw(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Vec<u8>) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header("authorization", format!("Bearer {}", self.token));
        let req = match body {
            Some(b) => {
                req = req.header("content-type", "application/json");
                req.body(Body::from(b.to_string())).unwrap()
            }
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, bytes.to_vec())
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (s, b) = self.raw(method, path, body).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.call("GET", path, None).await;
        assert_eq!(s, StatusCode::OK, "GET {path}: {v}");
        v
    }

    async fn put(&self, body: Value) -> Value {
        let (s, v) = self.call("PUT", "/admin/settings", Some(body)).await;
        assert_eq!(s, StatusCode::OK, "PUT: {v}");
        v
    }

    async fn setting(&self, key: &str) -> Value {
        self.get("/admin/settings").await["settings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == key)
            .cloned()
            .unwrap_or_else(|| panic!("no setting {key}"))
    }

    fn file_text(&self) -> String {
        std::fs::read_to_string(&self.file).unwrap()
    }

    fn file_toml(&self) -> toml::Value {
        self.file_text().parse().unwrap()
    }

    async fn set_row(&self, key: &str, v: Value) {
        sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value")
            .bind(key)
            .bind(v)
            .execute(self.cat.pool())
            .await
            .unwrap();
    }

    async fn row(&self, key: &str) -> Option<Value> {
        sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
            .bind(key)
            .fetch_optional(self.cat.pool())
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
async fn one_setting_from_each_group_round_trips_into_the_file() {
    let t = t!();
    let r = t
        .put(json!({
            "transcode_max_sessions": 3,   // playback, database only
            "segment_mb": 16,              // sources and read-ahead
            "posters_per_hour": 10,        // background jobs
            "media_tag_workers": 5,        // background jobs, in the [media] table
            "dvr_pad_after_secs": 200,     // live TV
            "email_signin_enabled": true,  // email
            "token_days": 30,              // security
            "trusted_proxies": ["10.0.0.0/8"], // security, a list
            "metadata_country": "US",      // library
            "server_name": "Joe's Tachyon" // general
        }))
        .await;
    assert_eq!(r["file"]["written"], true, "{r}");
    assert!(r["file"]["error"].is_null());
    for (k, v) in [
        ("transcode_max_sessions", json!(3)),
        ("segment_mb", json!(16)),
        ("posters_per_hour", json!(10)),
        ("media_tag_workers", json!(5)),
        ("dvr_pad_after_secs", json!(200)),
        ("email_signin_enabled", json!(true)),
        ("token_days", json!(30)),
        ("trusted_proxies", json!(["10.0.0.0/8"])),
        ("metadata_country", json!("US")),
        ("server_name", json!("Joe's Tachyon")),
    ] {
        assert_eq!(t.setting(k).await["value"], v, "{k}");
        assert_eq!(t.row(k).await, Some(v), "{k} in the table");
    }
    // the sections the page groups by
    for (k, section) in [
        ("segment_mb", "sources"),
        ("posters_per_hour", "jobs"),
        ("dvr_pad_after_secs", "livetv"),
        ("email_signin_enabled", "email"),
        ("token_days", "security"),
        ("transcode_max_sessions", "playback"),
        ("metadata_country", "library"),
    ] {
        assert_eq!(t.setting(k).await["section"], section, "{k}");
    }
    // the file shows what the server runs with
    let f = t.file_toml();
    assert_eq!(f["segment_mb"].as_integer(), Some(16));
    assert_eq!(f["posters_per_hour"].as_integer(), Some(10));
    assert_eq!(f["media"]["tag_workers"].as_integer(), Some(5));
    assert_eq!(f["dvr_pad_after_secs"].as_integer(), Some(200));
    assert_eq!(f["token_days"].as_integer(), Some(30));
    assert_eq!(f["metadata_country"].as_str(), Some("US"));
    assert_eq!(f["trusted_proxies"][0].as_str(), Some("10.0.0.0/8"));
    // settings only the database holds are not added to the file
    assert!(f.get("transcode_max_sessions").is_none());
    assert!(f.get("email_signin_enabled").is_none());
    t.finish().await;
}

#[tokio::test]
async fn saving_keeps_the_files_comments_and_every_other_key() {
    let t = t!();
    t.put(json!({"segment_mb": 32, "media_enabled": false}))
        .await;
    let text = t.file_text();
    for kept in [
        "# Tachyon config, written by hand",
        "listen = \"0.0.0.0:8790\"           # the port",
        "database_url = \"postgres://tachyon:dbpassword-xyz@127.0.0.1/tachyon\"",
        "token_key = \"token-key-secret-123\"",
        "segment_mb = 32   # keep this comment",
        "# tagging",
        "[[sources]]",
        "password = \"source-password-999\"",
        "fanart_api_key = \"fanart-key-from-file\"",
    ] {
        assert!(text.contains(kept), "lost {kept:?} in:\n{text}");
    }
    assert!(text.contains("enabled = false"), "{text}");
    t.finish().await;
}

#[tokio::test]
async fn a_file_that_cannot_be_written_does_not_fail_the_save() {
    // no file at all: the save works in the database and says why the file was not touched
    let t = match T::with_file(None).await {
        Some(t) => t,
        None => return,
    };
    let r = t
        .put(json!({"segment_mb": 24, "fanart_api_key": "secret-fanart-abc123"}))
        .await;
    assert_eq!(r["file"]["written"], false);
    let why = r["file"]["error"].as_str().unwrap();
    assert!(why.starts_with("could not write tachyon.toml: "), "{why}");
    assert!(!why.contains("secret-fanart-abc123"));
    assert_eq!(t.row("segment_mb").await, Some(json!(24)));
    assert_eq!(t.setting("segment_mb").await["value"], 24);

    // a folder nobody can write to (skipped when running as root, which can write anywhere)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } != 0 {
            let t2 = match T::new().await {
                Some(t) => t,
                None => {
                    t.finish().await;
                    return;
                }
            };
            std::fs::set_permissions(t2.dir.path(), std::fs::Permissions::from_mode(0o555))
                .unwrap();
            let r = t2.put(json!({"segment_mb": 24})).await;
            assert_eq!(r["file"]["written"], false, "{r}");
            assert!(r["file"]["error"]
                .as_str()
                .unwrap()
                .contains("could not write tachyon.toml"));
            assert_eq!(t2.row("segment_mb").await, Some(json!(24)));
            let g = t2.get("/admin/settings").await;
            assert_eq!(
                g["configFile"]["writable"], true,
                "the file itself is writable"
            );
            std::fs::set_permissions(t2.dir.path(), std::fs::Permissions::from_mode(0o755))
                .unwrap();
            t2.finish().await;
        }
    }
    t.finish().await;
}

#[tokio::test]
async fn a_secret_never_comes_back() {
    let t = t!();
    let secrets = [
        "worker-key-SECRET-aaaa1111",
        "ingest-key-SECRET-bbbb2222",
        "fanart-key-SECRET-cccc3333",
    ];
    t.put(
        json!({"worker_key": secrets[0], "ingest_key": secrets[1], "fanart_api_key": secrets[2]}),
    )
    .await;
    // a failed save with a secret in it does not echo it
    let (s, e) = t
        .call(
            "PUT",
            "/admin/settings",
            Some(json!({"ingest_key": "has a space SECRET-zzzz", "segment_mb": 0})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(!e.to_string().contains("SECRET-zzzz"), "{e}");
    // another change, so the history and the backup list have entries
    t.put(json!({"segment_mb": 12})).await;
    let mut everything = vec![
        t.get("/admin/settings").await.to_string(),
        t.get("/admin/settings/history").await.to_string(),
        t.get("/admin/settings/history?key=worker_key")
            .await
            .to_string(),
        t.get("/admin/settings/backups").await.to_string(),
    ];
    let r = t.put(json!({"worker_key": ""})).await;
    everything.push(r.to_string());
    let (_, reset) = t
        .call("DELETE", "/admin/settings/fanart_api_key", None)
        .await;
    everything.push(reset.to_string());
    for text in &everything {
        for s in secrets {
            assert!(!text.contains(s), "{s} came back in {text}");
        }
        // nor a part of the file's own secrets
        for s in [
            "fanart-key-from-file",
            "token-key-secret-123",
            "dbpassword-xyz",
            "source-password-999",
        ] {
            assert!(!text.contains(s), "{s} came back in {text}");
        }
    }
    let w = t.setting("worker_key").await;
    assert_eq!(w["value"], "");
    assert!(w["hint"].is_null());
    // the history knows it changed, not to what
    let h = t.get("/admin/settings/history?key=ingest_key").await;
    let e = &h["history"][0];
    assert_eq!(e["secret"], true);
    assert!(e["old"].is_null() && e["new"].is_null());
    let stored: Option<Value> =
        sqlx::query_scalar("SELECT new_value FROM settings_history WHERE key = 'ingest_key'")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert!(stored.is_none(), "no secret value is stored in the history");
    // a downloaded backup hides the file's secrets too (the folder holds a copy by now)
    let backups = t.get("/admin/settings/backups").await;
    let name = backups["backups"][0]["name"].as_str().unwrap().to_owned();
    let (s, body) = t
        .raw("GET", &format!("/admin/settings/backups/{name}"), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    let body = String::from_utf8(body).unwrap();
    for s in [
        "token-key-secret-123",
        "dbpassword-xyz",
        "source-password-999",
        "fanart-key-from-file",
    ] {
        assert!(!body.contains(s), "{s} in the download:\n{body}");
    }
    assert!(body.contains("segment_mb"), "the rest is kept:\n{body}");
    // undoing a secret is refused, plainly
    let id = e["id"].as_i64().unwrap();
    let (s, v) = t
        .call("POST", &format!("/admin/settings/history/{id}/undo"), None)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v.to_string().contains("never stored"), "{v}");
    t.finish().await;
}

#[tokio::test]
async fn the_first_start_copies_the_file_into_the_database_once() {
    let t = match T::with_file(Some(&format!("token_days = 45\nposters_per_hour = 12\nrecording_container = \"ts\"\nupdate_check = false\ntrusted_proxies = [\"192.168.0.0/16\"]\nreconcile_hours = 6.5\nparallel_per_stream = 9999\n{FILE}"))).await {
        Some(t) => t,
        None => return,
    };
    // a value somebody already saved wins over the file
    t.set_row("token_days", json!(60)).await;
    let text = t.file_text();
    let copied = tachyon_api::serversettings::import_file_once(&t.cat, &text)
        .await
        .unwrap();
    assert!(copied >= 7, "copied {copied}");
    let (from_file, skipped) = tachyon_api::serversettings::file_values(&text.parse().unwrap());
    // what the file says is what the table holds now (apart from the one that was already saved)
    for (k, v) in &from_file {
        if k == "token_days" {
            assert_eq!(t.row(k).await, Some(json!(60)), "saved value wins");
        } else {
            assert_eq!(t.row(k).await.as_ref(), Some(v), "{k}");
        }
    }
    assert_eq!(t.row("posters_per_hour").await, Some(json!(12)));
    assert_eq!(t.row("recording_container").await, Some(json!("ts")));
    assert_eq!(t.row("update_check_enabled").await, Some(json!(false)));
    assert_eq!(
        t.row("trusted_proxies").await,
        Some(json!(["192.168.0.0/16"]))
    );
    assert_eq!(t.row("reconcile_hours").await, Some(json!(6.5)));
    assert_eq!(t.row("media_enabled").await, Some(json!(true)));
    assert_eq!(
        t.row("fanart_api_key").await,
        Some(json!("fanart-key-from-file"))
    );
    // a value the panel would refuse stays in the file, which keeps working for it
    assert!(skipped.contains(&"parallel_per_stream".to_owned()));
    assert_eq!(t.row("parallel_per_stream").await, None);
    // the file is not touched by the copy
    assert_eq!(t.file_text(), text);
    // it runs once: a later edit of the file is not copied over what the panel holds
    t.set_row("posters_per_hour", json!(3)).await;
    let again = tachyon_api::serversettings::import_file_once(&t.cat, &text)
        .await
        .unwrap();
    assert_eq!(again, 0);
    assert_eq!(t.row("posters_per_hour").await, Some(json!(3)));
    t.finish().await;
}

#[tokio::test]
async fn a_bad_value_is_refused_with_a_plain_message() {
    let t = t!();
    for (body, said) in [
        (json!({"segment_mb": 0}), "must be between 1 and 512"),
        (json!({"segment_mb": 9999}), "must be between"),
        (json!({"segment_mb": "lots"}), "must be a number"),
        (json!({"token_days": 1.5}), "must be a whole number"),
        (json!({"hwaccel": "magic"}), "must be one of"),
        (
            json!({"trusted_proxies": ["not an address"]}),
            "not an address or range",
        ),
        (json!({"public_url": "ftp://x"}), "must start with http"),
        (json!({"not_a_setting": 1}), "not a setting"),
    ] {
        let (s, v) = t.call("PUT", "/admin/settings", Some(body.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{body}");
        assert!(v.to_string().contains(said), "{body}: {v}");
    }
    // one bad value in a save saves none of it
    let (s, _) = t
        .call(
            "PUT",
            "/admin/settings",
            Some(json!({"posters_per_hour": 7, "segment_mb": 0})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(t.row("posters_per_hour").await, None);
    assert!(t.file_text().contains("segment_mb = 8"));
    t.finish().await;
}

#[tokio::test]
async fn history_records_changes_and_undo_goes_back() {
    let t = t!();
    t.put(json!({"server_name": "One"})).await;
    t.put(json!({"server_name": "Two"})).await;
    t.put(json!({"server_name": "Two"})).await; // no change: nothing recorded
    let h = t.get("/admin/settings/history?key=server_name").await;
    let list = h["history"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{h}");
    assert_eq!(list[0]["old"], "One");
    assert_eq!(list[0]["new"], "Two");
    assert_eq!(list[0]["by"], "root");
    assert_eq!(list[1]["old"], "Tachyon");
    assert_eq!(list[1]["action"], "change");
    assert!(list[0]["at"].is_string());
    // undo the older change: back to the default it had
    let id = list[1]["id"].as_i64().unwrap();
    let (s, v) = t
        .call("POST", &format!("/admin/settings/history/{id}/undo"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(t.setting("server_name").await["value"], "Tachyon");
    assert!(t.file_text().contains("server_name = \"Tachyon\""));
    // the undo is an entry of its own
    let h = t.get("/admin/settings/history?key=server_name").await;
    assert_eq!(h["history"][0]["action"], "undo");
    assert_eq!(h["history"][0]["old"], "Two");
    let (s, _) = t
        .call("POST", "/admin/settings/history/999999/undo", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    t.finish().await;
}

#[tokio::test]
async fn reset_goes_back_to_the_default_in_the_database_and_the_file() {
    let t = t!();
    t.put(json!({"segment_mb": 64, "transcode_threads": 4}))
        .await;
    assert_eq!(t.setting("segment_mb").await["saved"], true);
    let (s, v) = t.call("DELETE", "/admin/settings/segment_mb", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["value"], 8);
    let item = t.setting("segment_mb").await;
    assert_eq!(item["value"], 8);
    assert_eq!(item["default"], 8);
    assert_eq!(item["saved"], false);
    assert!(
        t.file_toml().get("segment_mb").is_none(),
        "the default is no line in the file"
    );
    // a setting only the database has: its row goes
    let (s, _) = t
        .call("DELETE", "/admin/settings/transcode_threads", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t.row("transcode_threads").await, None);
    let (s, _) = t.call("DELETE", "/admin/settings/nope", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let h = t.get("/admin/settings/history?key=segment_mb").await;
    assert_eq!(h["history"][0]["action"], "reset");
    t.finish().await;
}

#[tokio::test]
async fn backups_follow_the_cadence_and_a_restore_goes_back() {
    let t = t!();
    // daily by default: the first change backs the file up, the second the same day does not
    let r = t.put(json!({"segment_mb": 16})).await;
    let first = r["file"]["backup"]
        .as_str()
        .expect("a backup was made")
        .to_owned();
    assert!(first.starts_with("tachyon.toml.bak-"), "{first}");
    let r = t.put(json!({"segment_mb": 24})).await;
    assert!(r["file"]["backup"].is_null(), "{r}");
    let b = t.get("/admin/settings/backups").await;
    assert_eq!(b["backups"].as_array().unwrap().len(), 1);
    assert_eq!(b["backups"][0]["name"], first);
    assert!(b["backups"][0]["bytes"].as_u64().unwrap() > 100);
    // every change: a backup each time (at most one per second, the name has the second in it)
    t.put(json!({"config_backup_cadence": "change"})).await;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let r = t.put(json!({"segment_mb": 32})).await;
    assert!(r["file"]["backup"].is_string(), "{r}");
    // the folder is as private as the file
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let m = std::fs::metadata(t.dir.path().join("tachyon-config-backups").join(&first))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let orig = std::fs::metadata(&t.file).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            m & !orig,
            0,
            "backup mode {m:o} is more open than the file's {orig:o}"
        );
    }
    // restore the first backup: the file as it was before any change
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let (s, v) = t
        .call(
            "POST",
            &format!("/admin/settings/backups/{first}/restore"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["startupChanged"], false);
    assert_eq!(t.setting("segment_mb").await["value"], 8);
    assert_eq!(t.file_text(), FILE, "the file is the backup, byte for byte");
    assert_eq!(t.setting("fanart_api_key").await["isSet"], true);
    let h = t.get("/admin/settings/history?key=segment_mb").await;
    assert_eq!(h["history"][0]["action"], "restore");
    // restoring made a backup of what was there
    assert!(
        t.get("/admin/settings/backups").await["backups"]
            .as_array()
            .unwrap()
            .len()
            >= 3
    );
    // names are checked
    for bad in [
        "../tachyon.toml",
        "tachyon.toml",
        "tachyon.toml.bak-nope",
        "tachyon.toml.bak-20200101T000000Z",
    ] {
        let (s, _) = t
            .call(
                "POST",
                &format!("/admin/settings/backups/{bad}/restore"),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{bad}");
    }
    // back up now
    let (s, v) = t.call("POST", "/admin/settings/backups", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    t.finish().await;
}

#[tokio::test]
async fn a_backup_with_a_bad_value_is_refused_before_anything_changes() {
    let t = t!();
    t.put(json!({"segment_mb": 16})).await;
    let name = t.get("/admin/settings/backups").await["backups"][0]["name"]
        .as_str()
        .unwrap()
        .to_owned();
    let bad = FILE.replace("segment_mb = 8", "segment_mb = 99999");
    std::fs::write(t.dir.path().join("tachyon-config-backups").join(&name), bad).unwrap();
    let (s, v) = t
        .call(
            "POST",
            &format!("/admin/settings/backups/{name}/restore"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v.to_string().contains("cannot be restored"), "{v}");
    assert_eq!(t.setting("segment_mb").await["value"], 16);
    t.finish().await;
}

#[tokio::test]
async fn restart_notices_follow_what_the_running_server_started_with() {
    let t = t!();
    // segment_mb is read at start: the save says so, and the page keeps saying so
    let r = t
        .put(json!({"segment_mb": 16, "posters_per_hour": 5, "transcode_threads": 2}))
        .await;
    let need: Vec<&str> = r["restartRequired"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        need.contains(&"segment_mb") && need.contains(&"posters_per_hour"),
        "{r}"
    );
    assert!(!need.contains(&"transcode_threads"), "applies at once: {r}");
    assert_eq!(r["canRestart"], false);
    let g = t.get("/admin/settings").await;
    let pending: Vec<&str> = g["restartPending"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(pending.contains(&"segment_mb"), "{g}");
    assert_eq!(t.setting("segment_mb").await["restartPending"], true);
    assert_eq!(
        t.setting("transcode_threads").await["restartPending"],
        false
    );
    // set back to what the server runs with: nothing waits any more
    t.put(json!({"segment_mb": 8})).await;
    assert_eq!(t.setting("segment_mb").await["restartPending"], false);
    // no supervisor in the test: restarting says so instead of pretending
    let (s, v) = t.call("POST", "/admin/settings/restart", None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(v.to_string().contains("Restart it yourself"), "{v}");
    t.finish().await;
}

#[tokio::test]
async fn settings_are_admin_only() {
    let t = t!();
    let (s, _) = t
        .call(
            "POST",
            "/admin/users",
            Some(json!({"name": "kid", "password": "kid password 1"})),
        )
        .await;
    assert!(s.is_success());
    let (_, v) = t
        .call(
            "POST",
            "/auth/login",
            Some(json!({"username": "kid", "password": "kid password 1"})),
        )
        .await;
    let kid = v["token"].as_str().unwrap().to_owned();
    let mut ok = true;
    for (m, p) in [
        ("GET", "/admin/settings"),
        ("GET", "/admin/settings/history"),
        ("GET", "/admin/settings/backups"),
        ("POST", "/admin/settings/restart"),
        ("DELETE", "/admin/settings/segment_mb"),
    ] {
        let res = t
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .method(m)
                    .uri(format!("/api/v1{p}"))
                    .header("authorization", format!("Bearer {kid}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        ok &= res.status() == StatusCode::FORBIDDEN;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{m} {p}");
    }
    assert!(ok);
    t.finish().await;
}
