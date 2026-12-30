//! Versions, play by fileId, capability-aware picking and the duplicate report, against a real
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
            "tachyon_versions_{}_{}",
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

fn stream(idx: i32, kind: StreamKind, codec: &str) -> StreamInfo {
    StreamInfo {
        idx,
        kind,
        codec: Some(codec.into()),
        language: None,
        channels: None,
        bitrate: None,
        width: None,
        height: None,
        hdr: None,
        is_default: idx <= 1,
        pix_fmt: None,
    }
}

struct Seed {
    movie: TitleId,
    remux: FileId,
    web: FileId,
    cut: FileId,
    low: FileId,
    far: FileId,
}

/// A movie with a 4K remux (hevc, mkv), a 1080p WEB-DL (h264, mp4), a Director's Cut, a 720p
/// WEBRip and a second 1080p WEB-DL copy on another source.
async fn seed(t: &T) -> Seed {
    let c = &t.cat;
    let near = c
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let far_src = c
        .upsert_source("far", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let lib = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let movie = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            year: Some(2010),
            ..NewTitle::new("Heat")
        })
        .await
        .unwrap();
    let add = |src: SourceId, path: &'static str, size: i64, release: Value| {
        let c = c.clone();
        async move {
            let f = c
                .upsert_file(src, path, size, None, None, &release)
                .await
                .unwrap();
            c.attach_file_to_title(f, movie).await.unwrap();
            sqlx::query("UPDATE files SET duration_ms = 7200000 WHERE id = $1")
                .bind(f.0)
                .execute(c.pool())
                .await
                .unwrap();
            f
        }
    };
    let remux = add(near, "m/Heat.2010.2160p.Remux.mkv", 60_000_000_000, json!({"source": "Remux", "resolution": 2160, "hdr": ["Hdr10"], "video_codec": "H265", "audio": {"codec": "TrueHd", "channels": "7.1", "atmos": true}})).await;
    let web = add(near, "m/Heat.2010.1080p.WEB-DL.mp4", 4_000_000_000, json!({"source": "WebDl", "resolution": 1080, "video_codec": "H264", "audio": {"codec": "Aac", "channels": "2.0", "atmos": false}})).await;
    let cut = add(
        near,
        "m/Heat.2010.Directors.Cut.1080p.WEB-DL.mkv",
        4_000_000_000,
        json!({"source": "WebDl", "resolution": 1080, "edition": "Director's Cut"}),
    )
    .await;
    let low = add(
        near,
        "m/Heat.2010.720p.WEBRip.mkv",
        1_000_000_000,
        json!({"source": "WebRip", "resolution": 720, "video_codec": "H264"}),
    )
    .await;
    let far = add(
        far_src,
        "m/Heat.2010.1080p.WEB-DL.alt.mkv",
        3_000_000_000,
        json!({"source": "WebDl", "resolution": 1080, "video_codec": "H264"}),
    )
    .await;
    // The remux is probed as 4K hevc (the browser below can't play it); the WEB-DL as h264 mp4
    let mut v = stream(0, StreamKind::Video, "hevc");
    v.width = Some(3840);
    v.height = Some(2160);
    v.hdr = Some("hdr10".into());
    c.record_probe(
        remux,
        7_200_000,
        "mkv",
        &[v, stream(1, StreamKind::Audio, "truehd")],
    )
    .await
    .unwrap();
    let mut v = stream(0, StreamKind::Video, "h264");
    v.width = Some(1920);
    v.height = Some(1080);
    c.record_probe(
        web,
        7_200_000,
        "mp4",
        &[v, stream(1, StreamKind::Audio, "aac")],
    )
    .await
    .unwrap();
    Seed {
        movie,
        remux,
        web,
        cut,
        low,
        far,
    }
}

fn ids(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x["fileId"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn title_detail_lists_versions_best_first_with_labels_and_editions() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    let (st, d) = t.call("GET", &format!("/titles/{}", s.movie.0), None).await;
    assert_eq!(st, StatusCode::OK, "{d}");
    let order = ids(&d["versions"]);
    let id = |f: FileId| f.0.to_string();
    assert_eq!(order[0], id(s.remux), "{d}");
    assert_eq!(
        order[1],
        id(s.web),
        "WEB-DL scores above the director's cut by size order: {d}"
    );
    assert_eq!(order.len(), 5);
    assert_eq!(*order.last().unwrap(), id(s.low));
    let v = &d["versions"];
    assert_eq!(v[0]["label"], "4K HDR10 · Remux · Atmos");
    assert_eq!(v[0]["preferred"], true);
    assert_eq!(
        (
            v[0]["source"].as_str(),
            v[0]["resolution"].as_i64(),
            v[0]["atmos"].as_bool()
        ),
        (Some("remux"), Some(2160), Some(true))
    );
    assert_eq!(v[0]["storage"], "near");
    assert!(v[1]["preferred"] == false && v[0]["score"].as_i64() > v[1]["score"].as_i64());
    let cut = v
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["fileId"] == id(s.cut))
        .unwrap();
    assert_eq!(cut["edition"], "Director's Cut");
    assert!(
        cut["label"]
            .as_str()
            .unwrap()
            .starts_with("Director's Cut · "),
        "{cut}"
    );
    // a show has no versions of its own
    t.finish().await;
}

#[tokio::test]
async fn play_picks_by_health_then_capability_then_score_and_honours_file_id() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    let path = format!("/titles/{}/play", s.movie.0);
    let (st, p) = t.call("POST", &path, None).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["fileId"], s.remux.0.to_string());
    assert_eq!(p["versions"].as_array().unwrap().len(), 5);
    // a client that can't direct-play the 4K hevc remux gets the 1080p copy that it can
    let browser = json!({"containers": ["mp4", "webm"], "videoCodecs": ["h264"], "audioCodecs": ["aac", "opus"], "maxHeight": 1080, "hdr": false, "subtitles": ["vtt"], "hls": true});
    let (_, p) = t
        .call("POST", &path, Some(json!({"profile": browser})))
        .await;
    assert_eq!(p["fileId"], s.web.0.to_string(), "{p}");
    // ...but a client that plays everything still gets the best one
    let (_, p) = t.call("POST", &path, Some(json!({"profile": {"containers": ["mkv", "mp4"], "videoCodecs": ["h264", "hevc"], "audioCodecs": ["aac", "truehd"], "hdr": true}}))).await;
    assert_eq!(p["fileId"], s.remux.0.to_string(), "{p}");
    // nothing plays as it is, but the best copy only needs its sound converted: it plays, not a
    // worse copy that nobody has looked at yet
    let (_, p) = t.call("POST", &path, Some(json!({"profile": {"containers": ["mkv", "mp4"], "videoCodecs": ["h264", "hevc"], "audioCodecs": ["ac3"], "hdr": true, "hls": true}}))).await;
    assert_eq!(p["fileId"], s.remux.0.to_string(), "{p}");
    // a lower copy that plays as it is (the 1080p WEB-DL: mp4, h264, aac) does not replace the best
    // copy just because it only needs its TrueHD sound converted: the pick must not change when
    // the other copy gets probed (it was probed here before, which is what flipped real plays)
    let (_, p) = t.call("POST", &path, Some(json!({"profile": {"containers": ["mkv", "mp4"], "videoCodecs": ["h264", "hevc"], "audioCodecs": ["aac"], "hdr": true, "hls": true}}))).await;
    assert_eq!(p["fileId"], s.remux.0.to_string(), "{p}");
    // an explicit fileId wins over everything, as a string or a number
    let (st, p) = t
        .call("POST", &path, Some(json!({"fileId": s.low.0.to_string()})))
        .await;
    assert_eq!(
        (st, p["fileId"].as_str()),
        (StatusCode::OK, Some(s.low.0.to_string().as_str())),
        "{p}"
    );
    assert!(p["url"].as_str().unwrap().contains("720p"), "{p}");
    let (_, p) = t
        .call("POST", &path, Some(json!({"fileId": s.cut.0})))
        .await;
    assert_eq!(p["fileId"], s.cut.0.to_string());
    // a file of another title, or nothing, is a 404
    let (st, _) = t
        .call("POST", &path, Some(json!({"fileId": 999_999})))
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = t.call("POST", &path, Some(json!({"fileId": "abc"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // the source holding the best copies goes down: the copy on the healthy source plays
    sqlx::query("UPDATE sources SET health = 'down' WHERE name = 'near'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (_, p) = t.call("POST", &path, None).await;
    assert_eq!(p["fileId"], s.far.0.to_string(), "{p}");
    t.finish().await;
}

#[tokio::test]
async fn a_client_limit_steers_the_pick_but_an_explicit_file_id_wins() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    let path = format!("/titles/{}/play", s.movie.0);
    let all = json!({"containers": ["mkv", "mp4"], "videoCodecs": ["h264", "hevc"], "audioCodecs": ["aac", "truehd"], "hdr": true, "hls": true});
    // no limit: the 66 Mbit/s 4K remux, exactly as before (older apps send none)
    let (_, p) = t
        .call("POST", &path, Some(json!({"profile": all.clone()})))
        .await;
    assert_eq!(p["fileId"], s.remux.0.to_string(), "{p}");
    // a bitrate limit: the remux (60 GB over 2 hours) is passed over for a copy within it
    let mut capped = all.clone();
    capped["maxBitrateKbps"] = json!(20_000);
    let (_, p) = t
        .call("POST", &path, Some(json!({"profile": capped})))
        .await;
    assert_eq!(p["fileId"], s.web.0.to_string(), "{p}");
    // a height limit does the same
    let mut tall = all.clone();
    tall["maxHeight"] = json!(1080);
    let (_, p) = t.call("POST", &path, Some(json!({"profile": tall}))).await;
    assert_eq!(p["fileId"], s.web.0.to_string(), "{p}");
    // a limit nothing fits: the best copy as before
    let mut none = all.clone();
    none["maxBitrateKbps"] = json!(100);
    let (_, p) = t.call("POST", &path, Some(json!({"profile": none}))).await;
    assert_eq!(p["fileId"], s.remux.0.to_string(), "{p}");
    // the app asking for the heavy version by id gets it, limit or not
    let mut capped = all;
    capped["maxBitrateKbps"] = json!(20_000);
    let (_, p) = t
        .call(
            "POST",
            &path,
            Some(json!({"profile": capped, "fileId": s.remux.0.to_string()})),
        )
        .await;
    assert_eq!(p["fileId"], s.remux.0.to_string(), "{p}");
    t.finish().await;
}

#[tokio::test]
async fn duplicate_report_lists_redundant_copies_per_edition_and_is_admin_only() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    // a title with a single copy is never listed
    let c = &t.cat;
    let src = c
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let lone = c.upsert_movie(&NewTitle::new("Lonely")).await.unwrap();
    let f = c
        .upsert_file(src, "m/Lonely.mkv", 1_000, None, None, &json!({}))
        .await
        .unwrap();
    c.attach_file_to_title(f, lone).await.unwrap();

    let (st, r) = t.call("GET", "/admin/duplicates", None).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        (r["titles"].as_u64(), r["redundantFiles"].as_u64()),
        (Some(1), Some(3)),
        "{r}"
    );
    // both 1080p WEB-DLs and the 720p WEBRip are redundant next to the remux; the director's cut is
    // the only copy of its edition, so it stays
    assert_eq!(
        r["reclaimableBytes"].as_i64(),
        Some(4_000_000_000 + 3_000_000_000 + 1_000_000_000),
        "{r}"
    );
    let item = &r["items"][0];
    assert_eq!(
        (item["title"].as_str(), item["kind"].as_str()),
        (Some("Heat"), Some("movie"))
    );
    let red: Vec<(String, bool)> = item["copies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["fileId"].as_str().unwrap().to_owned(),
                c["redundant"].as_bool().unwrap(),
            )
        })
        .collect();
    let flag = |f: FileId| red.iter().find(|x| x.0 == f.0.to_string()).unwrap().1;
    assert!(
        !flag(s.remux) && !flag(s.cut) && flag(s.web) && flag(s.far) && flag(s.low),
        "{red:?}"
    );
    let low_id = s.low.0.to_string();
    let low = item["copies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["fileId"] == low_id.as_str())
        .unwrap();
    assert!(
        low["keptBy"].is_string() && low["path"].as_str().unwrap().ends_with("720p.WEBRip.mkv")
    );
    // nothing was deleted
    assert_eq!(c.files_for_title(s.movie).await.unwrap().len(), 5);
    // pagination
    let (_, r) = t
        .call("GET", "/admin/duplicates?limit=1&offset=1", None)
        .await;
    assert_eq!(
        (r["items"].as_array().unwrap().len(), r["titles"].as_u64()),
        (0, Some(1))
    );
    // a user without admin rights is refused
    let (st, _) = t
        .call(
            "POST",
            "/admin/users",
            Some(json!({"name": "kid", "password": "kid password 1", "admin": false})),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let (_, login) = t
        .call(
            "POST",
            "/auth/login",
            Some(json!({"username": "kid", "password": "kid password 1"})),
        )
        .await;
    let kid = T {
        token: login["token"].as_str().unwrap().to_owned(),
        app: t.app.clone(),
        cat: t.cat.clone(),
        admin: t.admin.clone(),
        name: "unused".into(),
    };
    let (st, _) = kid.call("GET", "/admin/duplicates", None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    t.finish().await;
}

#[tokio::test]
async fn a_chosen_edition_is_remembered_per_profile() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    let path = format!("/titles/{}/play", s.movie.0);
    // Picking the Director's Cut once makes it the default for this title...
    let (_, p) = t
        .call("POST", &path, Some(json!({"fileId": s.cut.0})))
        .await;
    assert_eq!(p["fileId"], s.cut.0.to_string());
    let (_, p) = t.call("POST", &path, None).await;
    assert_eq!(p["fileId"], s.cut.0.to_string(), "remembered: {p}");
    // ...until a standard-cut version is picked, which brings back the best standard copy.
    let (_, _) = t
        .call("POST", &path, Some(json!({"fileId": s.low.0})))
        .await;
    let (_, p) = t.call("POST", &path, None).await;
    assert_eq!(p["fileId"], s.remux.0.to_string(), "{p}");
    // A remembered edition whose only copy is on a down source doesn't block playback.
    t.call("POST", &path, Some(json!({"fileId": s.cut.0})))
        .await;
    sqlx::query("UPDATE sources SET health = 'down' WHERE name = 'near'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (_, p) = t.call("POST", &path, None).await;
    assert_eq!(p["fileId"], s.far.0.to_string(), "{p}");
    t.finish().await;
}

#[tokio::test]
async fn chapters_are_listed_and_name_the_skip_markers() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    t.cat
        .record_chapters(
            s.remux,
            &[
                (0, 90_000, Some("Opening".into())),
                (90_000, 6_900_000, Some("Story".into())),
                (6_900_000, 7_200_000, Some("End Credits".into())),
            ],
        )
        .await
        .unwrap();
    let (st, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", s.movie.0),
            Some(json!({"fileId": s.remux.0})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["chapters"].as_array().unwrap().len(), 3);
    assert_eq!(
        p["chapters"][1],
        json!({"startMs": 90_000, "endMs": 6_900_000, "title": "Story"})
    );
    assert_eq!(
        p["markers"],
        json!({"introStartMs": 0, "introEndMs": 90_000, "creditsStartMs": 6_900_000})
    );
    // a measured file carries its loudness and the levelling gain
    sqlx::query("INSERT INTO file_loudness (file_id, integrated_lufs, true_peak_db) VALUES ($1, -14.0, -0.5)").bind(s.remux.0).execute(t.cat.pool()).await.unwrap();
    let (_, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", s.movie.0),
            Some(json!({"fileId": s.remux.0})),
        )
        .await;
    assert_eq!(
        p["loudness"],
        json!({"integratedLufs": -14.0, "truePeakDb": -0.5, "gainDb": -6.0})
    );
    // another version without chapters has none
    let (_, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", s.movie.0),
            Some(json!({"fileId": s.web.0})),
        )
        .await;
    assert!(
        p.get("chapters").is_none() && p.get("markers").is_none() && p.get("loudness").is_none(),
        "{p}"
    );
    t.finish().await;
}

/// A copy that is far smaller than the others (an interrupted copy) is listed last, flagged, and
/// never the default; once it has its bytes it is a normal version again. Runs the version query
/// with rows, including the title's runtime from its metadata.
#[tokio::test]
async fn a_truncated_copy_is_flagged_and_last_until_it_is_complete() {
    let Some(t) = T::new().await else { return };
    let c = &t.cat;
    let src = c
        .upsert_source("dav", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let lib = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let title = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            year: Some(2025),
            ..NewTitle::new("Cut Short")
        })
        .await
        .unwrap();
    sqlx::query("UPDATE titles SET metadata = coalesce(metadata, '{}'::jsonb) || '{\"runtimeMs\": 1338048}'::jsonb WHERE id = $1")
        .bind(title.0)
        .execute(c.pool())
        .await
        .unwrap();
    // (path, size, height, codec, release)
    let mut ids = Vec::new();
    for (path, size, w, h, codec, rel) in [
        (
            "m/Cut.Short.1080p.WEB-DL.h264.mkv",
            110_133_248_i64,
            1920,
            1080,
            "h264",
            json!({"source": "WebDl", "resolution": 1080}),
        ),
        (
            "m/Cut.Short.1080p.hevc.mkv",
            288_748_425,
            1920,
            1080,
            "hevc",
            json!({"resolution": 1080}),
        ),
        (
            "m/Cut.Short.720p.WEB-DL.mkv",
            426_032_244,
            1280,
            720,
            "h264",
            json!({"source": "WebDl", "resolution": 720}),
        ),
    ] {
        let f = c
            .upsert_file(src, path, size, None, None, &rel)
            .await
            .unwrap();
        c.attach_file_to_title(f, title).await.unwrap();
        let mut v = stream(0, StreamKind::Video, codec);
        v.width = Some(w);
        v.height = Some(h);
        c.record_probe(
            f,
            1_338_048,
            "mkv",
            &[v, stream(1, StreamKind::Audio, "eac3")],
        )
        .await
        .unwrap();
        ids.push(f);
    }
    let (st, d) = t.call("GET", &format!("/titles/{}", title.0), None).await;
    assert_eq!(st, StatusCode::OK, "{d}");
    let v = d["versions"].as_array().unwrap();
    assert_eq!(v.len(), 3, "{d}");
    // the short copy would score highest (1080p, WEB-DL) but is last and flagged
    assert_eq!(v[2]["fileId"], ids[0].0.to_string(), "{d}");
    assert_eq!(v[2]["suspect"], true, "{d}");
    assert_eq!(v[0]["preferred"], true, "{d}");
    assert_ne!(v[0]["fileId"], ids[0].0.to_string(), "{d}");
    assert!(
        v[0].get("suspect").is_none() && v[1].get("suspect").is_none(),
        "{d}"
    );
    let list = tachyon_catalog::versions(c.pool(), &[title.0])
        .await
        .unwrap();
    let list = &list[&title.0];
    assert_eq!(pick(list, |_| true).unwrap().file_id, ids[1].0);
    // the copy finishes: the flag goes by itself
    sqlx::query("UPDATE files SET size = 290000000 WHERE id = $1")
        .bind(ids[0].0)
        .execute(c.pool())
        .await
        .unwrap();
    let (_, d) = t.call("GET", &format!("/titles/{}", title.0), None).await;
    assert_eq!(d["versions"][0]["fileId"], ids[0].0.to_string(), "{d}");
    assert!(d["versions"][0].get("suspect").is_none(), "{d}");
    // the duplicate report runs the same query
    let multi = tachyon_catalog::multi_version(c.pool()).await.unwrap();
    assert_eq!(multi.len(), 3);
    t.finish().await;
}
