//! Copy to local storage: settings, queueing a movie / season / show, the job controls, and what a
//! finished copy does to the version list (the remote copy is hidden behind the local one, shown
//! again when the local file goes missing, never reported as a duplicate), against a real
//! Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, copy, router, ApiState, MediaHooks};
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
            "tachyon_copy_{}_{}",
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
}

struct Seed {
    movie: TitleId,
    movie_remote: FileId,
    show: TitleId,
    season: TitleId,
    episodes: Vec<TitleId>,
}

/// A movie and a two-episode show, each only on the remote `dav` source, plus the local `disk`.
async fn seed(t: &T) -> Seed {
    let c = &t.cat;
    c.upsert_source(
        "disk",
        SourceKind::Local,
        &json!({"root": "/tmp/tachyon-copy-test"}),
    )
    .await
    .unwrap();
    let dav = c
        .upsert_source("dav", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let movies = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let shows = c
        .upsert_library("Shows", LibraryKind::Shows, &json!({}))
        .await
        .unwrap();
    let movie = c
        .upsert_movie(&NewTitle {
            library_id: Some(movies),
            year: Some(1995),
            ..NewTitle::new("Heat")
        })
        .await
        .unwrap();
    let rel = json!({"source": "WebDl", "resolution": 1080, "video_codec": "H264"});
    let f = c
        .upsert_file(
            dav,
            "m/Heat.1995.1080p.WEB-DL.mkv",
            4_000_000_000,
            None,
            None,
            &rel,
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, movie).await.unwrap();
    let show = c
        .upsert_show(&NewTitle {
            library_id: Some(shows),
            year: Some(2004),
            ..NewTitle::new("Lost")
        })
        .await
        .unwrap();
    let season = c
        .upsert_season(
            show,
            1,
            &NewTitle {
                library_id: Some(shows),
                ..NewTitle::new("")
            },
        )
        .await
        .unwrap();
    let mut episodes = Vec::new();
    for n in 1..=2 {
        let e = c
            .upsert_episode(
                season,
                n,
                &NewTitle {
                    library_id: Some(shows),
                    ..NewTitle::new(format!("Chapter {n}"))
                },
            )
            .await
            .unwrap();
        let f = c
            .upsert_file(
                dav,
                &format!("s/Lost.S01E0{n}.1080p.WEB-DL.mkv"),
                1_000_000_000,
                None,
                None,
                &rel,
            )
            .await
            .unwrap();
        c.attach_file_to_title(f, e).await.unwrap();
        episodes.push(e);
    }
    Seed {
        movie,
        movie_remote: f_of(c, "m/Heat.1995.1080p.WEB-DL.mkv").await,
        show,
        season,
        episodes,
    }
}

async fn f_of(c: &Catalog, path: &str) -> FileId {
    FileId(
        sqlx::query_scalar("SELECT id FROM files WHERE path = $1")
            .bind(path)
            .fetch_one(c.pool())
            .await
            .unwrap(),
    )
}

async fn set_destination(t: &T) {
    let (st, _) = t
        .call(
            "PUT",
            "/admin/copy/settings",
            Some(json!({"destination": "disk"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
}

fn ids(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x["fileId"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn settings_validate_the_destination_and_layout() {
    let Some(t) = T::new().await else { return };
    seed(&t).await;
    let (st, v) = t.call("GET", "/admin/copy", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        v["settings"]["concurrency"], 1,
        "one file at a time per source by default"
    );
    assert!(
        v["settings"]["bandwidthMbps"].is_null(),
        "no cap by default"
    );
    assert_eq!(v["localSources"][0]["name"], "disk");
    // nothing is set up: queueing is refused with a pointer to the setting
    let (st, e) = t
        .call("POST", "/admin/copy/jobs", Some(json!({"titleIds": ["1"]})))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{e}");
    // a remote source is not a destination
    let (st, _) = t
        .call(
            "PUT",
            "/admin/copy/settings",
            Some(json!({"destination": "dav"})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = t
        .call(
            "PUT",
            "/admin/copy/settings",
            Some(json!({"destination": "nope"})),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, v) = t.call("PUT", "/admin/copy/settings", Some(json!({"destination": "disk", "moviesFolder": "Films", "concurrency": 2, "bandwidthMbps": 5.5, "libraryFolders": {"9": "Kids/TV"}}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["settings"]["destination"], "disk");
    assert_eq!(v["settings"]["moviesFolder"], "Films");
    assert_eq!(v["settings"]["bandwidthMbps"], 5.5);
    let (st, _) = t
        .call(
            "PUT",
            "/admin/copy/settings",
            Some(json!({"moviesFolder": "../outside"})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = t
        .call(
            "PUT",
            "/admin/copy/settings",
            Some(json!({"concurrency": 0})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // the cap can be removed again
    let (_, v) = t
        .call(
            "PUT",
            "/admin/copy/settings",
            Some(json!({"bandwidthMbps": null})),
        )
        .await;
    assert!(v["settings"]["bandwidthMbps"].is_null());
    // a new local folder becomes a source and the destination
    let (st, v) = t
        .call(
            "PUT",
            "/admin/copy/settings",
            Some(json!({"newRoot": "/mnt/local-media", "newName": "local-media"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["settings"]["destination"], "local-media");
    assert_eq!(v["restartRequired"], true);
    // only admins
    let (_, me) = t.call("GET", "/auth/me", None).await;
    assert!(me["admin"].as_bool().unwrap_or(true));
    let (st, _) = t.call_as("", "GET", "/admin/copy", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    t.finish().await;
}

#[tokio::test]
async fn queues_movies_seasons_and_shows_in_plex_layout_once() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    set_destination(&t).await;
    let (st, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [s.movie.0.to_string()]})),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{q}");
    assert_eq!(q["created"], 1);
    let (_, j) = t.call("GET", "/admin/copy/jobs", None).await;
    let job = &j["jobs"][0];
    assert_eq!(job["status"], "queued");
    assert_eq!(job["source"], "dav");
    assert_eq!(job["destination"], "disk");
    assert_eq!(job["destPath"], "Movies/Heat (1995)/Heat (1995).mkv");
    assert_eq!(job["bytesTotal"], 4_000_000_000i64);
    // again: nothing new, and it says why
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [s.movie.0.to_string()]})),
        )
        .await;
    assert_eq!(q["created"], 0);
    assert_eq!(q["skipped"][0]["reason"], "already queued");
    // a whole show expands to its episodes
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [s.show.0.to_string()]})),
        )
        .await;
    assert_eq!(q["created"], 2, "{q}");
    let (_, j) = t.call("GET", "/admin/copy/jobs?status=queued", None).await;
    let paths: Vec<&str> = j["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["destPath"].as_str().unwrap())
        .collect();
    assert!(
        paths.contains(&"TV/Lost (2004)/Season 01/Lost (2004) - S01E01 - Chapter 1.mkv"),
        "{paths:?}"
    );
    assert!(
        paths.contains(&"TV/Lost (2004)/Season 01/Lost (2004) - S01E02 - Chapter 2.mkv"),
        "{paths:?}"
    );
    // a season, and an episode list, are just titles too: already queued
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [s.season.0.to_string()]})),
        )
        .await;
    assert_eq!(q["created"], 0);
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(
                json!({"titleIds": s.episodes.iter().map(|e| e.0.to_string()).collect::<Vec<_>>()}),
            ),
        )
        .await;
    assert_eq!(q["created"], 0);
    // a version that is not this title's
    let (st, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [s.movie.0.to_string()], "fileId": "999999"})),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(
        q["skipped"][0]["reason"],
        "that version does not belong to this title"
    );
    t.finish().await;
}

#[tokio::test]
async fn jobs_pause_resume_cancel_and_retry() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    set_destination(&t).await;
    t.call(
        "POST",
        "/admin/copy/jobs",
        Some(json!({"titleIds": [s.movie.0.to_string()]})),
    )
    .await;
    let (_, j) = t.call("GET", "/admin/copy/jobs", None).await;
    let id = j["jobs"][0]["id"].as_str().unwrap().to_owned();
    let act = |a: &'static str| {
        let path = format!("/admin/copy/jobs/{id}/{a}");
        let t = &t;
        async move { t.call("POST", &path, None).await }
    };
    let (st, v) = act("pause").await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("paused")));
    assert_eq!(act("pause").await.0, StatusCode::CONFLICT, "already paused");
    assert_eq!(
        act("retry").await.0,
        StatusCode::CONFLICT,
        "only failed or cancelled jobs retry"
    );
    // the worker only picks up queued jobs
    assert!(copy::queued_jobs(t.cat.pool()).await.unwrap().is_empty());
    assert_eq!(act("resume").await.1["status"], "queued");
    assert_eq!(copy::queued_jobs(t.cat.pool()).await.unwrap().len(), 1);
    // running: progress is reported and a pause is seen by the worker through the status it gets back
    let job_id: i64 = id.parse().unwrap();
    assert!(copy::start_job(t.cat.pool(), job_id).await.unwrap());
    assert!(
        !copy::start_job(t.cat.pool(), job_id).await.unwrap(),
        "claimed once"
    );
    assert_eq!(
        copy::report_progress(t.cat.pool(), job_id, 1_000_000, Some(4_000_000_000))
            .await
            .unwrap()
            .as_deref(),
        Some("running")
    );
    let (_, j) = t.call("GET", "/admin/copy/jobs?status=running", None).await;
    assert_eq!(j["jobs"][0]["bytesDone"], 1_000_000);
    assert!(j["jobs"][0]["progress"].as_f64().unwrap() > 0.0);
    assert_eq!(act("pause").await.1["status"], "paused");
    assert_eq!(
        copy::report_progress(t.cat.pool(), job_id, 2_000_000, None)
            .await
            .unwrap()
            .as_deref(),
        Some("paused")
    );
    assert_eq!(act("cancel").await.1["status"], "cancelled");
    // a cancelled copy can be queued again from scratch, and a failed one retried
    let (_, v) = act("retry").await;
    assert_eq!(
        (v["status"].as_str(), v["attempts"].as_i64()),
        (Some("queued"), Some(0))
    );
    assert!(copy::start_job(t.cat.pool(), job_id).await.unwrap());
    copy::fail_job(t.cat.pool(), job_id, "the source answered 503")
        .await
        .unwrap();
    let (_, j) = t.call("GET", "/admin/copy/jobs?status=failed", None).await;
    assert_eq!(j["jobs"][0]["error"], "the source answered 503");
    assert_eq!(act("retry").await.1["status"], "queued");
    let (st, _) = t
        .call("POST", &format!("/admin/copy/jobs/{id}/explode"), None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // finished jobs can be cleared
    act("cancel").await;
    let (_, v) = t.call("DELETE", "/admin/copy/jobs/finished", None).await;
    assert_eq!(v["removed"], 1);
    t.finish().await;
}

#[tokio::test]
async fn a_finished_copy_hides_the_remote_version_until_the_local_file_goes_missing() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    set_destination(&t).await;
    let title = s.movie.0;
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [title.to_string()]})),
        )
        .await;
    assert_eq!(q["created"], 1);
    // before: one version, nothing hidden
    let (_, d) = t.call("GET", &format!("/titles/{title}"), None).await;
    assert_eq!(ids(&d["versions"]), vec![s.movie_remote.0.to_string()]);
    assert!(
        d.get("moreVersions").is_none(),
        "left out when empty: older clients see no change"
    );
    assert!(d["versions"][0].get("hidden").is_none());

    // the worker finishes the file
    let job = copy::queued_jobs(t.cat.pool()).await.unwrap().remove(0);
    assert!(copy::start_job(t.cat.pool(), job.id).await.unwrap());
    let local = copy::finish_copy(t.cat.pool(), &job, 4_000_000_000)
        .await
        .unwrap();

    // the local file is a version of the same title, and the default
    let (_, d) = t.call("GET", &format!("/titles/{title}"), None).await;
    assert_eq!(
        ids(&d["versions"]),
        vec![local.to_string()],
        "the remote copy is not listed"
    );
    assert_eq!(d["versions"][0]["storage"], "disk");
    assert_eq!(d["versions"][0]["copiedLocally"], true);
    assert_eq!(d["versions"][0]["preferred"], true);
    // ...and still offered under "More ways to watch", flagged
    assert_eq!(ids(&d["moreVersions"]), vec![s.movie_remote.0.to_string()]);
    assert_eq!(d["moreVersions"][0]["hidden"], true);
    assert_eq!(d["moreVersions"][0]["reason"], "copied-locally");
    assert_eq!(d["moreVersions"][0]["storage"], "dav");
    // the job is done and says where the file went
    let (_, j) = t.call("GET", "/admin/copy/jobs?status=done", None).await;
    assert_eq!(j["jobs"][0]["progress"], 1.0);

    // Play picks the local copy; a hidden one can still be played by id
    let (st, p) = t
        .call("POST", &format!("/titles/{title}/play"), Some(json!({})))
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["fileId"], local.to_string());
    let (st, p) = t
        .call(
            "POST",
            &format!("/titles/{title}/play"),
            Some(json!({"fileId": s.movie_remote.0})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["fileId"], s.movie_remote.0.to_string());

    // not a duplicate pair, although the two are the same release
    let (_, dup) = t.call("GET", "/admin/duplicates", None).await;
    assert_eq!(dup["titles"], 0, "{dup}");
    // nothing more to copy
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [title.to_string()]})),
        )
        .await;
    assert_eq!(q["skipped"][0]["reason"], "already on local storage");
    // the Jellyfin-facing lookups use the same list
    let listed = tachyon_catalog::versions(t.cat.pool(), &[title])
        .await
        .unwrap();
    assert_eq!(listed[&title].len(), 1);

    // the local file goes missing: the remote copy is back, with no bookkeeping
    sqlx::query("UPDATE files SET state = 'missing' WHERE id = $1")
        .bind(local)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (_, d) = t.call("GET", &format!("/titles/{title}"), None).await;
    assert_eq!(ids(&d["versions"]), vec![s.movie_remote.0.to_string()]);
    assert!(d.get("moreVersions").is_none());
    let (_, p) = t
        .call("POST", &format!("/titles/{title}/play"), Some(json!({})))
        .await;
    assert_eq!(p["fileId"], s.movie_remote.0.to_string());
    // and it can be copied again (the remote file is the only one)
    sqlx::query("DELETE FROM copy_jobs")
        .execute(t.cat.pool())
        .await
        .unwrap();
    // the file comes back: hidden again
    sqlx::query("UPDATE files SET state = 'available' WHERE id = $1")
        .bind(local)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (_, d) = t.call("GET", &format!("/titles/{title}"), None).await;
    assert_eq!(ids(&d["versions"]), vec![local.to_string()]);
    // deleted from the catalog: the shadow is gone with it
    t.cat.delete_file(FileId(local)).await.unwrap();
    let (_, d) = t.call("GET", &format!("/titles/{title}"), None).await;
    assert_eq!(ids(&d["versions"]), vec![s.movie_remote.0.to_string()]);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM file_shadows")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(n, 0);
    t.finish().await;
}

#[tokio::test]
async fn episodes_get_the_same_treatment() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    set_destination(&t).await;
    let ep = s.episodes[0].0;
    t.call(
        "POST",
        "/admin/copy/jobs",
        Some(json!({"titleIds": [ep.to_string()]})),
    )
    .await;
    let job = copy::queued_jobs(t.cat.pool()).await.unwrap().remove(0);
    copy::start_job(t.cat.pool(), job.id).await.unwrap();
    let local = copy::finish_copy(t.cat.pool(), &job, 1_000_000_000)
        .await
        .unwrap();
    let (_, d) = t.call("GET", &format!("/titles/{ep}"), None).await;
    assert_eq!(ids(&d["versions"]), vec![local.to_string()]);
    assert_eq!(d["moreVersions"][0]["hidden"], true);
    // the other episode is untouched
    let (_, d) = t
        .call("GET", &format!("/titles/{}", s.episodes[1].0), None)
        .await;
    assert_eq!(d["versions"].as_array().unwrap().len(), 1);
    assert!(d.get("moreVersions").is_none());
    t.finish().await;
}

/// Runs a queued job to the end, as the worker does, and returns the local file's id.
async fn finish_next(t: &T, size: u64) -> i64 {
    let job = copy::queued_jobs(t.cat.pool()).await.unwrap().remove(0);
    assert!(copy::start_job(t.cat.pool(), job.id).await.unwrap());
    copy::finish_copy(t.cat.pool(), &job, size).await.unwrap()
}

#[tokio::test]
async fn copies_are_kept_or_cached_and_say_why() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    set_destination(&t).await;
    let settings = copy::load_settings(t.cat.pool()).await;

    // by hand: kept, "Kept by joe"
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [s.movie.0.to_string()]})),
        )
        .await;
    assert_eq!(q["created"], 1);
    let (_, j) = t.call("GET", "/admin/copy/jobs", None).await;
    assert_eq!(j["jobs"][0]["kind"], "kept");
    let kept_file = finish_next(&t, 4_000_000_000).await;

    // by the cache: cached, with its reason and score
    let q = copy::queue_titles_as(
        t.cat.pool(),
        &settings,
        &[s.episodes[0].0],
        None,
        &copy::Origin::Cached {
            reason: "Next up for Joe".into(),
            score: 90.0,
        },
    )
    .await
    .unwrap();
    assert_eq!(q.created, 1);
    let cached_file = finish_next(&t, 1_000_000_000).await;

    let (st, v) = t.call("GET", "/admin/copy/files", None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let files = v["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "{v}");
    let by_id = |id: i64| {
        files
            .iter()
            .find(|f| f["fileId"].as_str() == Some(id.to_string().as_str()))
            .unwrap()
            .clone()
    };
    let k = by_id(kept_file);
    assert_eq!(k["kind"], "kept");
    assert_eq!(k["reason"], "Kept by joe");
    assert_eq!(k["label"], "Heat (1995)");
    assert_eq!(k["bytes"], 4_000_000_000i64);
    assert_eq!(k["source"], "dav");
    let c = by_id(cached_file);
    assert_eq!(c["kind"], "cached");
    assert_eq!(c["reason"], "Next up for Joe");
    assert_eq!(c["label"], "Lost S01E01");
    let (_, only) = t.call("GET", "/admin/copy/files?kind=cached", None).await;
    assert_eq!(only["files"].as_array().unwrap().len(), 1);
    assert_eq!(
        t.call("GET", "/admin/copy/files?kind=nope", None).await.0,
        StatusCode::BAD_REQUEST
    );
    let (_, o) = t.call("GET", "/admin/copy", None).await;
    assert_eq!(o["localCopies"]["kept"]["files"], 1);
    assert_eq!(o["localCopies"]["cached"]["bytes"], 1_000_000_000i64);

    // asking for the cached episode by hand keeps it
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [s.episodes[0].0.to_string()]})),
        )
        .await;
    assert_eq!(q["skipped"][0]["reason"], "already on local storage");
    let (_, v) = t.call("GET", "/admin/copy/files?kind=kept", None).await;
    assert_eq!(v["files"].as_array().unwrap().len(), 2, "{v}");

    // un-keep: a cached copy that nothing wants yet; keep again
    let (st, v) = t
        .call(
            "PUT",
            &format!("/admin/copy/files/{kept_file}/keep"),
            Some(json!({"kept": false})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["kind"], "cached");
    assert_eq!(v["reason"], "No longer kept");
    let (_, v) = t
        .call(
            "PUT",
            &format!("/admin/copy/files/{kept_file}/keep"),
            Some(json!({"kept": true})),
        )
        .await;
    assert_eq!(v["kind"], "kept");
    assert_eq!(v["reason"], "Kept by joe");
    let (st, _) = t
        .call(
            "PUT",
            "/admin/copy/files/999999/keep",
            Some(json!({"kept": true})),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // a copy whose local file is gone is not listed
    t.cat.delete_file(FileId(cached_file)).await.unwrap();
    let (_, v) = t.call("GET", "/admin/copy/files", None).await;
    assert_eq!(v["files"].as_array().unwrap().len(), 1);
    t.finish().await;
}

#[tokio::test]
async fn asking_for_what_the_cache_queued_keeps_it() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    set_destination(&t).await;
    let settings = copy::load_settings(t.cat.pool()).await;
    copy::queue_titles_as(
        t.cat.pool(),
        &settings,
        &[s.movie.0],
        None,
        &copy::Origin::Cached {
            reason: "On 2 watchlists".into(),
            score: 55.0,
        },
    )
    .await
    .unwrap();
    // the same title by hand: still one job, now a kept one
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [s.movie.0.to_string()]})),
        )
        .await;
    assert_eq!(q["created"], 0);
    assert_eq!(q["skipped"][0]["reason"], "already queued");
    let (_, j) = t.call("GET", "/admin/copy/jobs", None).await;
    assert_eq!(j["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(j["jobs"][0]["kind"], "kept");
    assert_eq!(j["jobs"][0]["reason"], "");
    finish_next(&t, 4_000_000_000).await;
    let (_, v) = t.call("GET", "/admin/copy/files", None).await;
    assert_eq!(v["files"][0]["kind"], "kept");
    t.finish().await;
}

#[tokio::test]
async fn copies_made_before_kinds_existed_are_kept() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    set_destination(&t).await;
    t.call(
        "POST",
        "/admin/copy/jobs",
        Some(json!({"titleIds": [s.movie.0.to_string()]})),
    )
    .await;
    let local = finish_next(&t, 4_000_000_000).await;
    // what a server upgraded from before migration 1670 looks like: the shadow, no local_copies row
    sqlx::query("DELETE FROM local_copies")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (_, v) = t.call("GET", "/admin/copy/files", None).await;
    assert!(v["files"].as_array().unwrap().is_empty());
    // the migration's own statement files them
    let sql = include_str!("../../catalog/migrations/1670_local_copies.sql");
    let backfill = &sql[sql.find("INSERT INTO local_copies").unwrap()..];
    sqlx::query(backfill).execute(t.cat.pool()).await.unwrap();
    let (_, v) = t.call("GET", "/admin/copy/files", None).await;
    assert_eq!(v["files"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["files"][0]["fileId"], local.to_string());
    assert_eq!(v["files"][0]["kind"], "kept");
    assert_eq!(v["files"][0]["reason"], "Kept by joe");
    assert_eq!(v["files"][0]["bytes"], 4_000_000_000i64);
    t.finish().await;
}
