//! Library suggestions for files that are in no library, against a real Postgres
//! (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::admin::AdminHooks;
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

struct Admin;

#[async_trait::async_trait]
impl AdminHooks for Admin {}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: Option<String>,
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
            "tachyon_libsug_{}_{}",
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
        )
        .with_admin(Arc::new(Admin));
        let app = Router::new().nest("/api/v1", router(state.clone()));
        Some(Self {
            app,

            cat,
            admin,
            name,
            token: None,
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

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        token: Option<&str>,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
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
        self.send(method, path, body, self.token.as_deref(), &[])
            .await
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

    /// First run: the admin account. Returns its token.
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

    async fn put(
        &self,
        source: SourceId,
        path: &str,
        size: i64,
        kind: &str,
        lib: Option<LibraryId>,
    ) {
        self.put_release(source, path, size, json!({ "kind": kind }), lib)
            .await;
    }

    async fn put_release(
        &self,
        source: SourceId,
        path: &str,
        size: i64,
        release: Value,
        lib: Option<LibraryId>,
    ) {
        let f = self
            .cat
            .upsert_file(source, path, size, None, None, &release)
            .await
            .unwrap();
        if let Some(lib) = lib {
            let name = path.rsplit('/').next().unwrap().to_owned();
            let t = self
                .cat
                .upsert_movie(&NewTitle {
                    library_id: Some(lib),
                    year: Some(2000),
                    ..NewTitle::new(format!("{name}-{size}-{source:?}"))
                })
                .await
                .unwrap();
            self.cat.attach_file_to_title(f, t).await.unwrap();
        }
    }
}

fn group<'a>(v: &'a Value, source: &str, prefix: &str) -> &'a Value {
    v["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["source"] == source && g["pathPrefix"] == prefix)
        .unwrap_or_else(|| panic!("no group {source}/{prefix} in {v}"))
}

async fn setup() -> Option<(T, SourceId, LibraryId, LibraryId)> {
    let mut t = T::new().await?;
    t.setup_admin().await;
    let dav = t
        .cat
        .upsert_source("dav", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let movies = t
        .cat
        .upsert_library(
            "Movies",
            LibraryKind::Movies,
            &json!({"rules": [{"sources": ["dav"], "path_prefixes": ["movies"]}]}),
        )
        .await
        .unwrap();
    let shows = t
        .cat
        .upsert_library(
            "Shows",
            LibraryKind::Shows,
            &json!({"rules": [{"sources": ["dav"], "path_prefixes": ["shows"]}]}),
        )
        .await
        .unwrap();
    // In a library already.
    t.put(
        dav,
        "movies/Heat (1995)/heat.mkv",
        5_000,
        "Movie",
        Some(movies),
    )
    .await;
    // Not in any library: a drama folder, a folder of shows with a films folder inside, music.
    for i in 0..30 {
        t.put(
            dav,
            &format!("kdrama/Show A/E{i:02}.mkv"),
            1_000 + i,
            "Episode",
            None,
        )
        .await;
        t.put(
            dav,
            &format!("asiandrama/Show X/E{i:02}.mkv"),
            2_000 + i,
            "Episode",
            None,
        )
        .await;
    }
    for i in 0..25 {
        t.put(
            dav,
            &format!("asiandrama/movies/Film {i}.mkv"),
            9_000 + i,
            "Movie",
            None,
        )
        .await;
    }
    for i in 0..3 {
        t.put(
            dav,
            &format!("Music/Artist/{i}.flac"),
            40 + i,
            "Unknown",
            None,
        )
        .await;
    }
    Some((t, dav, movies, shows))
}

#[tokio::test]
async fn unassigned_files_are_grouped_by_folder_with_a_guess() {
    let Some((t, _, movies, shows)) = setup().await else {
        return;
    };
    let v = t.get("/admin/libraries/unassigned").await;
    let k = group(&v, "dav", "kdrama");
    assert_eq!(k["files"], 30);
    assert_eq!(k["guess"], "shows");
    assert_eq!(k["libraries"][0]["id"], shows.0.to_string());
    let a = group(&v, "dav", "asiandrama");
    assert_eq!(
        (a["files"].as_i64(), a["guess"].clone()),
        (Some(30), json!("shows"))
    );
    assert_eq!(a["excludePrefixes"], json!(["asiandrama/movies"]));
    let m = group(&v, "dav", "asiandrama/movies");
    assert_eq!(
        (m["files"].as_i64(), m["guess"].clone()),
        (Some(25), json!("movies"))
    );
    assert_eq!(m["libraries"][0]["id"], movies.0.to_string());
    let music = group(&v, "dav", "Music");
    assert_eq!(music["guess"], "music");
    assert_eq!(music["libraries"], json!([]), "no music library yet");
    assert_eq!(music["newLibraryName"], "Music");
    assert_eq!(v["totals"]["files"], 30 + 30 + 25 + 3);
    assert_eq!(v["totals"]["needRule"]["files"], 88);
    // the file that is in Movies is nowhere in the groups
    assert!(v["groups"]
        .as_array()
        .unwrap()
        .iter()
        .all(|g| g["pathPrefix"] != "movies"));
    t.finish().await;
}

#[tokio::test]
async fn leaving_a_folder_out_is_remembered_and_can_be_undone() {
    let Some((t, ..)) = setup().await else { return };
    t.post_ok(
        "/admin/libraries/left-out",
        json!({"source": "dav", "pathPrefix": "Music"}),
    )
    .await;
    t.post_ok(
        "/admin/libraries/left-out",
        json!({"source": "dav", "pathPrefix": "Music"}),
    )
    .await;
    let v = t.get("/admin/libraries/unassigned").await;
    assert_eq!(group(&v, "dav", "Music")["leftOut"], true);
    assert_eq!(group(&v, "dav", "kdrama")["leftOut"], false);
    assert_eq!(v["totals"]["leftOut"]["files"], 3);
    assert_eq!(v["totals"]["needRule"]["files"], 85);
    let (s, _) = t
        .call(
            "DELETE",
            "/admin/libraries/left-out?source=dav&pathPrefix=Music",
            None,
        )
        .await;
    assert!(s.is_success());
    let v = t.get("/admin/libraries/unassigned").await;
    assert_eq!(group(&v, "dav", "Music")["leftOut"], false);
    assert_eq!(v["totals"]["needRule"]["files"], 88);
    t.finish().await;
}

#[tokio::test]
async fn adding_a_suggestion_writes_the_rule_and_the_group_stops_being_suggested() {
    let Some((t, _, movies, shows)) = setup().await else {
        return;
    };
    let body = json!({"source": "dav", "pathPrefix": "asiandrama", "excludePrefixes": ["asiandrama/movies"], "libraryId": shows.0.to_string()});
    t.post_ok("/admin/libraries/suggestions/add", body).await;
    t.post_ok("/admin/libraries/suggestions/add", json!({"source": "dav", "pathPrefix": "asiandrama/movies", "libraryId": movies.0.to_string()})).await;
    let libs = t.get("/admin/libraries").await;
    let rules = |name: &str| -> Value {
        libs["libraries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["name"] == name)
            .unwrap()["rules"]
            .clone()
    };
    assert_eq!(
        rules("Shows"),
        json!([
            {"sources": ["dav"], "pathPrefixes": ["shows"], "excludePrefixes": [], "all": false},
            {"sources": ["dav"], "pathPrefixes": ["asiandrama"], "excludePrefixes": ["asiandrama/movies"], "all": false},
        ])
    );
    assert_eq!(
        rules("Movies")[1]["pathPrefixes"],
        json!(["asiandrama/movies"])
    );
    // The test hooks do not file titles; the groups now count as waiting for that, not as unruled.
    let v = t.get("/admin/libraries/unassigned").await;
    assert!(v["groups"]
        .as_array()
        .unwrap()
        .iter()
        .all(|g| !g["pathPrefix"].as_str().unwrap().starts_with("asiandrama")));
    assert_eq!(v["totals"]["waitingForRefresh"]["files"], 55);
    assert_eq!(v["totals"]["needRule"]["files"], 33);
    // A new library from a suggestion.
    t.post_ok(
        "/admin/libraries/suggestions/add",
        json!({"source": "dav", "pathPrefix": "Music", "kind": "music", "name": "Music"}),
    )
    .await;
    let libs = t.get("/admin/libraries").await;
    assert!(libs["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["name"] == "Music" && l["kind"] == "music"));
    // Unknown library or source are refused.
    let (s, _) = t
        .call(
            "POST",
            "/admin/libraries/suggestions/add",
            Some(json!({"source": "dav", "pathPrefix": "x", "libraryId": "999"})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = t
        .call(
            "POST",
            "/admin/libraries/suggestions/add",
            Some(json!({"source": "nope", "pathPrefix": "x", "libraryId": shows.0.to_string()})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    t.finish().await;
}

const GB: i64 = 1_000_000_000;

fn episode(title: &str, season: u32, ep: u32) -> Value {
    json!({"kind": "Episode", "title": title, "season": season, "episodes": [ep]})
}

#[tokio::test]
async fn copies_of_files_a_library_has_are_counted_apart_not_suggested() {
    let Some((t, dav, _, shows)) = setup().await else {
        return;
    };
    let mounts = t
        .cat
        .upsert_source("mounts", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    // The library has these through `dav`.
    t.put_release(
        dav,
        "shows/Show/E01.mkv",
        GB,
        episode("Show", 1, 1),
        Some(shows),
    )
    .await;
    t.put_release(
        dav,
        "shows/Show/E02.mkv",
        GB + 1,
        episode("Show", 1, 2),
        Some(shows),
    )
    .await;
    t.put_release(
        dav,
        "shows/Show/E03.mkv",
        GB + 2,
        episode("Show", 1, 3),
        Some(shows),
    )
    .await;
    t.put_release(
        dav,
        "shows/Tiny/T01.mkv",
        5_000,
        episode("Tiny", 1, 1),
        Some(shows),
    )
    .await;
    // Copies: the same path under a mount of `dav` (name and size), and the same file under
    // another name, read as the same episode (SchroDrive's other views).
    t.put_release(
        mounts,
        "webdav/dav/shows/Show/E01.mkv",
        GB,
        episode("Show", 1, 1),
        None,
    )
    .await;
    t.put_release(
        mounts,
        "realdebrid/__all__/Show.S01E02.1080p.mkv",
        GB + 1,
        episode("Show", 1, 2),
        None,
    )
    .await;
    // Look-alikes that are not copies: the same name with another size, the same size under
    // another name that reads as another episode, a small file (under 1 MB) renamed, the same
    // name and size inside the same source, and a pair where neither is in a library.
    t.put_release(
        mounts,
        "webdav/dav/shows/Show/E03.mkv",
        GB + 99,
        episode("Show", 1, 3),
        None,
    )
    .await;
    t.put_release(
        mounts,
        "realdebrid/__all__/Other.S02E05.mkv",
        GB + 2,
        episode("Other", 2, 5),
        None,
    )
    .await;
    t.put_release(
        mounts,
        "realdebrid/__all__/Tiny.S01E01.mkv",
        5_000,
        episode("Tiny", 1, 1),
        None,
    )
    .await;
    t.put_release(dav, "backup/Show/E01.mkv", GB, episode("Show", 1, 1), None)
        .await;
    t.put_release(dav, "pair/A.mkv", 7 * GB, json!({"kind": "Movie"}), None)
        .await;
    t.put_release(mounts, "pair/A.mkv", 7 * GB, json!({"kind": "Movie"}), None)
        .await;

    let v = t.get("/admin/libraries/unassigned").await;
    assert_eq!(v["copies"]["files"], 2, "{v}");
    assert_eq!(v["copies"]["bytes"], 2 * GB + 1);
    let copies = v["copies"]["groups"].as_array().unwrap();
    let find = |p: &str| {
        copies
            .iter()
            .find(|c| c["source"] == "mounts" && c["pathPrefix"] == p)
            .unwrap_or_else(|| panic!("no copies in {p}: {v}"))
    };
    assert_eq!(
        (
            find("webdav")["files"].as_i64(),
            find("webdav")["via"].clone()
        ),
        (Some(1), json!(["dav"]))
    );
    assert_eq!(find("realdebrid")["files"], 1);
    assert_eq!(copies.len(), 2);
    // The look-alikes are still in no library; the copies are not counted among them.
    assert_eq!(
        group(&v, "mounts", "webdav")["files"],
        1,
        "only the other-size look-alike"
    );
    assert_eq!(group(&v, "mounts", "realdebrid")["files"], 2);
    assert_eq!(group(&v, "dav", "backup")["files"], 1);
    assert_eq!(group(&v, "mounts", "pair")["files"], 1);
    assert_eq!(v["totals"]["files"], 88 + 6);
    assert_eq!(v["totals"]["needRule"]["files"], 88 + 6);

    // The dashboard does not count copies as files in no library either.
    let raw = t.get("/admin/libraries").await["unassigned"]["files"]
        .as_i64()
        .unwrap();
    assert_eq!(raw, 88 + 6 + 2);
    let d = t.get("/admin/dashboard").await;
    assert_eq!(d["unassigned"]["files"], 88 + 6);

    // Leave out is remembered, only for the copies, and can be undone.
    t.post_ok(
        "/admin/libraries/left-out",
        json!({"source": "mounts", "pathPrefix": "webdav", "copiesOnly": true}),
    )
    .await;
    let v = t.get("/admin/libraries/unassigned").await;
    assert_eq!(v["copies"]["leftOut"]["files"], 1);
    let copies = v["copies"]["groups"].as_array().unwrap();
    assert_eq!(
        copies.iter().find(|c| c["pathPrefix"] == "webdav").unwrap()["leftOut"],
        true
    );
    assert_eq!(
        copies
            .iter()
            .find(|c| c["pathPrefix"] == "realdebrid")
            .unwrap()["leftOut"],
        false
    );
    assert_eq!(
        group(&v, "mounts", "webdav")["leftOut"],
        false,
        "the folder itself is not left out"
    );
    let (s, _) = t
        .call(
            "DELETE",
            "/admin/libraries/left-out?source=mounts&pathPrefix=webdav&copiesOnly=true",
            None,
        )
        .await;
    assert!(s.is_success());
    assert_eq!(
        t.get("/admin/libraries/unassigned").await["copies"]["leftOut"]["files"],
        0
    );
    t.finish().await;
}
