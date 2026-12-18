//! Music, photos and books end to end: files on a local source are ingested, tagged by the
//! background tagger and browsed through the API. Needs `TACHYON_TEST_DATABASE_URL` (skipped with
//! a note otherwise); the audio fixtures also need ffmpeg.

use axum::response::IntoResponse;
use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::path::Path;
use std::process::Command;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tachyon_ingest::Ingester;
use tachyon_metadata::media_tagger::{MediaTagger, TaggerConfig};
use tachyon_metadata::ArtStore;
use tachyon_source::{Source, SourceConfig, SourceKind as CfgKind};
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks(HashMap<String, Arc<Source>>);
impl MediaHooks for Hooks {
    fn is_ready(&self, _: &str, _: &str) -> bool {
        false
    }
    fn source(&self, name: &str) -> Option<Arc<Source>> {
        self.0.get(name).cloned()
    }
}

fn ffmpeg_ok() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn ff(dir: &Path, args: &[&str]) {
    let ok = Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .status()
        .unwrap()
        .success();
    assert!(ok, "ffmpeg {args:?}");
}

fn mp3(dir: &Path, out: &str, tags: &[(&str, &str)], with_cover: bool) {
    let path = dir.join(out);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut args: Vec<String> = ["-f", "lavfi", "-i", "sine=frequency=440:duration=1"]
        .map(String::from)
        .to_vec();
    if with_cover {
        args.extend(
            [
                "-i",
                "/tmp/tachyon-media-test-cover.jpg",
                "-map",
                "0:a",
                "-map",
                "1:v",
                "-c:v",
                "mjpeg",
                "-disposition:v",
                "attached_pic",
            ]
            .map(String::from),
        );
    }
    args.extend(["-c:a", "libmp3lame", "-id3v2_version", "3"].map(String::from));
    for (k, v) in tags {
        args.push("-metadata".into());
        args.push(format!("{k}={v}"));
    }
    args.push(path.to_string_lossy().into_owned());
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    ff(Path::new("/"), &refs);
}

fn png(w: u32, h: u32, shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb([shade, 100, 100]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// A JPEG of `w`x`h` with EXIF orientation and an original date spliced in after SOI.
fn jpeg_exif(w: u32, h: u32, orientation: u16, date: &str) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb([200, 50, 50]));
    let mut plain = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut plain)
        .encode_image(&img)
        .unwrap();
    let mut tiff = b"MM\0\x2a\0\0\0\x08".to_vec();
    // IFD0 at 8: Orientation, ExifIFD pointer (-> 38)
    tiff.extend([0, 2]);
    tiff.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1]);
    tiff.extend(orientation.to_be_bytes());
    tiff.extend([0, 0]);
    tiff.extend([0x87, 0x69, 0, 4, 0, 0, 0, 1, 0, 0, 0, 38]);
    tiff.extend([0, 0, 0, 0]);
    // ExifIFD at 38: DateTimeOriginal (-> 56)
    tiff.extend([0, 1]);
    tiff.extend([0x90, 0x03, 0, 2, 0, 0, 0, 20, 0, 0, 0, 56]);
    tiff.extend([0, 0, 0, 0]);
    tiff.extend(date.as_bytes());
    tiff.push(0);
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(tiff);
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend(((app1.len() + 2) as u16).to_be_bytes());
    out.extend(app1);
    out.extend(&plain[2..]);
    out
}

fn zip_of(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (n, d) in files {
        w.start_file(*n, o).unwrap();
        w.write_all(d).unwrap();
    }
    w.finish().unwrap().into_inner()
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    _art: tempfile::TempDir,
}

struct Raw {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl T {
    async fn call_raw(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        token: &str,
        extra: &[(&str, &str)],
    ) -> Raw {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header("authorization", format!("Bearer {token}"));
        for (k, v) in extra {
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
        let (status, headers) = (res.status(), res.headers().clone());
        Raw {
            status,
            headers,
            body: res.into_body().collect().await.unwrap().to_bytes().to_vec(),
        }
    }

    async fn get(&self, path: &str) -> Value {
        let r = self.call_raw("GET", path, None, &self.token, &[]).await;
        assert_eq!(
            r.status,
            StatusCode::OK,
            "GET {path}: {}",
            String::from_utf8_lossy(&r.body)
        );
        serde_json::from_slice(&r.body).unwrap()
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let r = self.call_raw(method, path, body, &self.token, &[]).await;
        (
            r.status,
            serde_json::from_slice(&r.body).unwrap_or(Value::Null),
        )
    }

    async fn status(&self, path: &str, token: &str) -> StatusCode {
        self.call_raw("GET", path, None, token, &[]).await.status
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
}

async fn setup(root: &Path) -> Option<(T, SourceConfig)> {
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
        "tachyon_media_{}_{}",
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
    let cfg = SourceConfig {
        name: "disk".into(),
        kind: CfgKind::Local,
        base_url: String::new(),
        root: Some(root.into()),
        user: None,
        password: None,
        max_connections: 4,
        start_chunk_seconds: None,
        slow_ms: None,
        link_cache_secs: None,
        requests_per_minute: None,
    };
    cat.upsert_source("disk", SourceKind::Local, &json!({"root": root}))
        .await
        .unwrap();
    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    let mut sources = HashMap::new();
    sources.insert(
        "disk".to_string(),
        Arc::new(Source::new(cfg.clone()).unwrap()),
    );
    let state = ApiState::new(
        cat.clone(),
        Tokens::new(b"k".to_vec(), 3600),
        Arc::new(Hooks(sources.clone())),
    )
    .with_art(art.clone());
    let app = Router::new().nest("/api/v1", router(state));
    let hash = tachyon_api::auth::hash_password("correct horse").unwrap();
    let uid = cat
        .create_user("joe", &hash, &json!({"admin": true}))
        .await
        .unwrap();
    let pid = cat.upsert_profile(uid, "joe").await.unwrap();
    let token =
        Tokens::new(b"k".to_vec(), 3600).issue(uid.0, pid.0, chrono::Utc::now().timestamp());
    // library access for a restricted user is tested with a second token
    let t = T {
        app,
        cat: cat.clone(),
        admin,
        name,
        token,
        _art: art_dir,
    };
    // run the tagger on everything queued, later by the caller
    let _ = (art, sources);
    Some((t, cfg))
}

#[tokio::test(flavor = "multi_thread")]
async fn music_photos_and_books_end_to_end() {
    let root = tempfile::tempdir().unwrap();
    let have_ffmpeg = ffmpeg_ok();
    if have_ffmpeg {
        let ok = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=64x64",
                "-frames:v",
                "1",
                "/tmp/tachyon-media-test-cover.jpg",
            ])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let r = root.path();
        mp3(
            r,
            "music/Artist One/Album One/01 First.mp3",
            &[
                ("title", "First"),
                ("artist", "Artist One"),
                ("album", "Album One"),
                ("track", "1/2"),
                ("date", "2001"),
            ],
            true,
        );
        mp3(
            r,
            "music/Artist One/Album One/02 Second.mp3",
            &[
                ("title", "Second"),
                ("artist", "Artist One"),
                ("album", "Album One"),
                ("track", "2/2"),
            ],
            false,
        );
        mp3(
            r,
            "music/Other/Single/Loose.mp3",
            &[
                ("title", "Loose Track"),
                ("artist", "Other"),
                ("album", "Single"),
            ],
            false,
        );
        mp3(
            r,
            "books/Audio/My Book/ch2.mp3",
            &[
                ("title", "Second chapter"),
                ("artist", "Some Author"),
                ("album", "My Book"),
                ("track", "2/2"),
            ],
            false,
        );
        mp3(
            r,
            "books/Audio/My Book/ch1.mp3",
            &[
                ("title", "First chapter"),
                ("artist", "Some Author"),
                ("album", "My Book"),
                ("track", "1/2"),
            ],
            false,
        );
    }
    let write = |rel: &str, data: Vec<u8>| {
        let p = root.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    };
    write("photos/p1.jpg", jpeg_exif(40, 20, 6, "2021:07:04 18:30:00"));
    write(
        "photos/trip/p2.jpg",
        jpeg_exif(30, 30, 1, "2021:08:01 09:00:00"),
    );
    write("photos/trip/p3.png", png(16, 16, 10));
    let container = br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf" media-type="x"/></rootfiles></container>"#.to_vec();
    let opf = br#"<package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>A Tale</dc:title><dc:creator>Ada</dc:creator></metadata><manifest/></package>"#.to_vec();
    write(
        "books/Fiction/Ada - Tale.epub",
        zip_of(&[("META-INF/container.xml", container), ("c.opf", opf)]),
    );
    write(
        "books/Comics/Saga/Saga 001.cbz",
        zip_of(&[
            ("p10.png", png(8, 12, 30)),
            ("p2.png", png(8, 12, 20)),
            ("p1.png", png(8, 12, 10)),
            (
                "ComicInfo.xml",
                b"<ComicInfo><Series>Saga</Series><Number>1</Number></ComicInfo>".to_vec(),
            ),
        ]),
    );

    let Some((t, cfg)) = setup(root.path()).await else {
        return;
    };
    let cat = &t.cat;
    let music = cat
        .upsert_library(
            "Music",
            LibraryKind::Music,
            &json!({"path_prefixes": ["music"]}),
        )
        .await
        .unwrap();
    let photos = cat
        .upsert_library(
            "Photos",
            LibraryKind::Photos,
            &json!({"path_prefixes": ["photos"]}),
        )
        .await
        .unwrap();
    let books = cat
        .upsert_library(
            "Books",
            LibraryKind::Books,
            &json!({"path_prefixes": ["books"]}),
        )
        .await
        .unwrap();

    let ing = Ingester::new(cat.clone());
    let stats = ing.sync_source(&cfg).await.unwrap();
    assert!(stats.media >= 5, "{stats:?}");
    // idempotent: a second sync changes nothing
    let again = ing.sync_source(&cfg).await.unwrap();
    assert_eq!(again.added + again.changed, 0, "{again:?}");
    // media files never reach the video probe queue
    assert!(cat.files_needing_probe(100).await.unwrap().is_empty());

    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    // the API under test serves art from its own store: tag into the same one
    let state_art = t._art.path().to_path_buf();
    let _ = (art, art_dir);
    let mut sources = HashMap::new();
    sources.insert(
        "disk".to_string(),
        Arc::new(Source::new(cfg.clone()).unwrap()),
    );
    let tagger = MediaTagger::new(
        cat.clone(),
        sources,
        ArtStore::new(state_art).unwrap(),
        TaggerConfig::default(),
    );
    while tagger.run_once(50).await.unwrap() > 0 {}
    let p = cat.media_progress().await.unwrap();
    assert_eq!((p.pending, p.failed), (0, 0), "{p:?}");

    // ---- libraries
    let libs = t.get("/libraries").await;
    let by_kind: HashMap<String, i64> = libs
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["kind"].as_str().unwrap().to_string(),
                l["count"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(by_kind["photos"], 3);
    assert_eq!(by_kind["books"], if have_ffmpeg { 3 } else { 2 });
    if have_ffmpeg {
        assert_eq!(by_kind["music"], 2, "two albums");
    }

    // ---- music
    if have_ffmpeg {
        let albums = t.get(&format!("/music/albums?library={}", music.0)).await;
        let titles: Vec<&str> = albums["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["title"].as_str().unwrap())
            .collect();
        assert_eq!(titles, ["Album One", "Single"]);
        let a1 = albums["items"][0].clone();
        assert_eq!(
            (a1["trackCount"].as_i64(), a1["year"].as_i64()),
            (Some(2), Some(2001))
        );
        let cover = a1["art"]["poster"]
            .as_str()
            .expect("embedded cover became album art")
            .to_string();
        let img = t
            .call_raw(
                "GET",
                cover.trim_start_matches("/api/v1"),
                None,
                &t.token,
                &[],
            )
            .await;
        assert_eq!(img.status, StatusCode::OK);
        assert!(img.body.starts_with(&[0xFF, 0xD8]));
        assert!(albums["items"][1]["art"]["poster"].is_null());

        let detail = t
            .get(&format!("/music/albums/{}", a1["id"].as_str().unwrap()))
            .await;
        let tr: Vec<&str> = detail["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["title"].as_str().unwrap())
            .collect();
        assert_eq!(tr, ["First", "Second"]);
        let first_id = detail["tracks"][0]["id"].as_str().unwrap().to_string();
        assert!(detail["tracks"][0]["durationMs"].as_i64().unwrap() > 800);
        let td = t.get(&format!("/music/tracks/{first_id}")).await;
        assert!(
            td["gapless"]["encoderDelay"].as_i64().is_some(),
            "LAME delay is exposed: {td}"
        );

        // ---- lyrics: sidecar .lrc, LRCLIB (mocked), cached misses
        write(
            "music/Artist One/Album One/01 First.lrc",
            b"[ar:Artist One]\n[00:00.50]Hello\n[00:01.00]World\n".to_vec(),
        );
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h2 = hits.clone();
        let mock = axum::Router::new().route(
            "/api/get",
            axum::routing::get(move |q: axum::extract::Query<HashMap<String, String>>| {
                let h2 = h2.clone();
                async move {
                    h2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if q.get("track_name").map(String::as_str) == Some("Second") && q.get("artist_name").map(String::as_str) == Some("Artist One") {
                        (StatusCode::OK, axum::Json(json!({"syncedLyrics": "[00:00.20]Online", "plainLyrics": "Online", "instrumental": false}))).into_response()
                    } else {
                        (StatusCode::NOT_FOUND, "").into_response()
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
        sqlx::query("INSERT INTO settings (key, value) VALUES ('lyrics', $1)")
            .bind(json!({"lrclibUrl": format!("http://{addr}")}))
            .execute(cat.pool())
            .await
            .unwrap();
        let l1 = t.get(&format!("/music/tracks/{first_id}/lyrics")).await;
        assert_eq!(l1["source"], "sidecar", "{l1}");
        assert_eq!(
            l1["synced"],
            json!([{"ms": 500, "text": "Hello"}, {"ms": 1000, "text": "World"}])
        );
        assert_eq!(l1["plain"], "Hello\nWorld");
        let second_id = detail["tracks"][1]["id"].as_str().unwrap().to_string();
        let l2 = t.get(&format!("/music/tracks/{second_id}/lyrics")).await;
        assert_eq!(
            (l2["source"].as_str(), l2["synced"][0]["text"].as_str()),
            (Some("lrclib"), Some("Online")),
            "{l2}"
        );
        let loose = t.get("/music/search?q=Loose").await["tracks"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let l3 = t.get(&format!("/music/tracks/{loose}/lyrics")).await;
        assert!(
            l3["source"].is_null() && l3["synced"].is_null() && l3["plain"].is_null(),
            "{l3}"
        );
        let before = hits.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            before, 2,
            "sidecar answered the first track without a lookup"
        );
        let _ = t.get(&format!("/music/tracks/{loose}/lyrics")).await;
        let _ = t.get(&format!("/music/tracks/{second_id}/lyrics")).await;
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            before,
            "hits and misses are cached"
        );

        // ---- music playlists
        let (s, pl) = t
            .call(
                "POST",
                "/music/playlists",
                Some(json!({"name": "  Road trip ", "trackIds": [second_id, first_id]})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{pl}");
        let pl_id = pl["id"].as_str().unwrap().to_string();
        assert_eq!(
            (pl["name"].as_str(), pl["trackCount"].as_i64()),
            (Some("Road trip"), Some(2))
        );
        assert_eq!(pl["covers"].as_array().unwrap().len(), 1, "one album cover");
        let (s, pl) = t
            .call(
                "POST",
                &format!("/music/playlists/{pl_id}/tracks"),
                Some(json!({"trackIds": [loose], "position": 1})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{pl}");
        let titles = |v: &Value| {
            v["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["title"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(&pl), ["Second", "Loose Track", "First"]);
        let items: Vec<String> = pl["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["itemId"].as_str().unwrap().to_string())
            .collect();
        let (s, pl) = t
            .call(
                "PUT",
                &format!("/music/playlists/{pl_id}/order"),
                Some(json!({"itemIds": [items[2], items[0], items[1]]})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{pl}");
        assert_eq!(titles(&pl), ["First", "Second", "Loose Track"]);
        let (s, _) = t
            .call(
                "PUT",
                &format!("/music/playlists/{pl_id}/order"),
                Some(json!({"itemIds": [items[0]]})),
            )
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "must list every entry");
        let (s, q) = t
            .call("POST", "/music/queue", Some(json!({"playlistId": pl_id})))
            .await;
        assert_eq!(s, StatusCode::OK, "{q}");
        assert_eq!(
            q["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["title"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["First", "Second", "Loose Track"]
        );
        let r = t
            .call_raw(
                "DELETE",
                &format!("/music/playlists/{pl_id}/tracks/{}", items[1]),
                None,
                &t.token,
                &[],
            )
            .await;
        assert_eq!(r.status, StatusCode::NO_CONTENT);
        assert_eq!(t.get("/music/playlists").await["items"][0]["trackCount"], 2);
        let r = t
            .call_raw(
                "PATCH",
                &format!("/music/playlists/{pl_id}"),
                Some(json!({"name": ""})),
                &t.token,
                &[],
            )
            .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
        let r = t
            .call_raw(
                "DELETE",
                &format!("/music/playlists/{pl_id}"),
                None,
                &t.token,
                &[],
            )
            .await;
        assert_eq!(r.status, StatusCode::NO_CONTENT);
        assert_eq!(
            t.status(&format!("/music/playlists/{pl_id}"), &t.token)
                .await,
            StatusCode::NOT_FOUND
        );

        let artists = t.get("/music/artists").await;
        let names: Vec<&str> = artists["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Artist One", "Other"]);
        let ad = t
            .get(&format!(
                "/music/artists/{}",
                artists["items"][0]["id"].as_str().unwrap()
            ))
            .await;
        assert_eq!(ad["albums"].as_array().unwrap().len(), 1);
        let s = t.get("/music/search?q=loose").await;
        assert_eq!(s["tracks"][0]["title"], "Loose Track");
        assert_eq!(
            t.get("/music/search?q=album").await["albums"][0]["title"],
            "Album One"
        );

        // streaming: direct, Range-capable
        let r = t
            .call_raw(
                "GET",
                &format!("/music/tracks/{first_id}/stream"),
                None,
                &t.token,
                &[("range", "bytes=0-9")],
            )
            .await;
        assert_eq!(r.status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(r.body.len(), 10);
        assert_eq!(r.headers["content-type"], "audio/mpeg");
        assert!(r.headers["content-range"]
            .to_str()
            .unwrap()
            .starts_with("bytes 0-9/"));
        // no ffmpeg service in this harness: asking for a transcode is a clean 503
        let r = t
            .call_raw(
                "GET",
                &format!("/music/tracks/{first_id}/stream?codec=aac"),
                None,
                &t.token,
                &[],
            )
            .await;
        assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);

        // the stream from the start counted as a listen: music picks have it
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let picks = t.get("/music/discover").await;
        assert!(picks["empty"].is_null(), "{picks}");
        assert!(
            picks["genres"].is_array() && picks["canRequest"].is_boolean(),
            "{picks}"
        );
        // a genre chip with no albums in it is just empty, never an error
        assert!(t.get("/music/discover?genre=nonexistent").await["rows"]
            .as_array()
            .unwrap()
            .is_empty());
        let rows = picks["rows"].as_array().unwrap();
        assert_eq!(rows[0]["title"], "Jump back in", "{picks}");
        assert_eq!(rows[0]["items"][0]["title"], "Album One", "{picks}");
        assert!(
            rows.iter().any(|r| r["title"] == "Recently added"),
            "{picks}"
        );
        assert_eq!(
            picks["suggestedArtists"],
            json!([]),
            "no music requests here"
        );

        // play queue
        let (_, q) = {
            let r = t
                .call_raw(
                    "POST",
                    "/music/queue",
                    Some(json!({"albumId": a1["id"], "startTrackId": detail["tracks"][1]["id"]})),
                    &t.token,
                    &[],
                )
                .await;
            (r.status, serde_json::from_slice::<Value>(&r.body).unwrap())
        };
        assert_eq!(q["index"], 1);
        assert_eq!(q["items"].as_array().unwrap().len(), 2);
        assert_eq!(q["items"][0]["continuesToNext"], true);
        assert_eq!(q["items"][1]["continuesToNext"], false);
        assert_eq!(q["items"][0]["method"], "direct");
        let r = t
            .call_raw(
                "POST",
                "/music/queue",
                Some(json!({"libraryId": music.0.to_string(), "shuffle": true})),
                &t.token,
                &[],
            )
            .await;
        assert_eq!(
            serde_json::from_slice::<Value>(&r.body).unwrap()["items"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            t.call_raw("POST", "/music/queue", Some(json!({})), &t.token, &[])
                .await
                .status,
            StatusCode::BAD_REQUEST
        );
    }

    // ---- photos
    let months = t.get(&format!("/photos/months?library={}", photos.0)).await;
    assert!(months
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["key"] == "2021-08" && m["count"] == 1));
    assert!(months
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["key"] == "2021-07" && m["count"] == 1));
    let july = t.get("/photos?month=2021-07").await;
    assert_eq!(july["items"].as_array().unwrap().len(), 1);
    let p1 = july["items"][0].clone();
    assert_eq!(p1["takenAt"], "2021-07-04T18:30:00Z");
    assert_eq!(
        (p1["width"].as_i64(), p1["height"].as_i64()),
        (Some(20), Some(40)),
        "orientation 6 swaps the displayed size"
    );
    let day = t.get("/photos/days?month=2021-08").await;
    assert_eq!(day[0]["key"], "2021-08-01");
    let all = t.get("/photos").await;
    assert_eq!(all["items"].as_array().unwrap().len(), 3);
    assert_eq!(
        all["items"][0]["takenExif"], false,
        "the PNG has no EXIF date so it is the newest by mtime"
    );
    let folders = t.get("/photos/folders").await;
    let paths: Vec<&str> = folders
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["photos", "photos/trip"]);
    assert_eq!(
        t.get("/photos?folder=photos%2Ftrip").await["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let id = p1["id"].as_str().unwrap();
    let d = t.get(&format!("/photos/{id}")).await;
    assert_eq!(d["orientation"], 6);
    assert!(d["original"].as_str().unwrap().ends_with("/image"));
    let th = t
        .call_raw(
            "GET",
            &format!("/photos/{id}/thumb?w=160"),
            None,
            &t.token,
            &[],
        )
        .await;
    assert_eq!(th.status, StatusCode::OK);
    assert_eq!(th.headers["content-type"], "image/jpeg");
    let im = image::load_from_memory(&th.body).unwrap();
    assert_eq!((im.width(), im.height()), (20, 40), "rotated upright");
    let etag = th.headers["etag"].to_str().unwrap().to_string();
    let again = t
        .call_raw(
            "GET",
            &format!("/photos/{id}/thumb?w=160"),
            None,
            &t.token,
            &[("if-none-match", &etag)],
        )
        .await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    let full = t
        .call_raw("GET", &format!("/photos/{id}/image"), None, &t.token, &[])
        .await;
    assert_eq!(full.status, StatusCode::OK);
    assert!(full.body.starts_with(&[0xFF, 0xD8]));

    // ---- books
    let list = t.get("/books?sort=title").await;
    let kinds: Vec<(&str, &str)> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| (b["kind"].as_str().unwrap(), b["title"].as_str().unwrap()))
        .collect();
    assert!(kinds.contains(&("ebook", "A Tale")), "{kinds:?}");
    assert!(kinds.contains(&("comic", "Saga 001")), "{kinds:?}");
    let epub = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["kind"] == "ebook")
        .unwrap()
        .clone();
    assert_eq!(epub["author"], "Ada");
    let ed = t
        .get(&format!("/books/{}", epub["id"].as_str().unwrap()))
        .await;
    assert_eq!(ed["mime"], "application/epub+zip");
    let f = t
        .call_raw(
            "GET",
            &format!("/books/{}/file", epub["id"].as_str().unwrap()),
            None,
            &t.token,
            &[("range", "bytes=0-3")],
        )
        .await;
    assert_eq!(f.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(&f.body, b"PK\x03\x04");

    let comic = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["kind"] == "comic")
        .unwrap()
        .clone();
    assert_eq!(
        (
            comic["pages"].as_i64(),
            comic["series"].as_str(),
            comic["seriesIndex"].as_f64()
        ),
        (Some(3), Some("Saga"), Some(1.0))
    );
    let cid = comic["id"].as_str().unwrap();
    let pg = t
        .call_raw("GET", &format!("/books/{cid}/pages/2"), None, &t.token, &[])
        .await;
    assert_eq!(pg.status, StatusCode::OK);
    assert_eq!(pg.headers["content-type"], "image/png");
    assert_eq!(image::load_from_memory(&pg.body).unwrap().width(), 8);
    let small = t
        .call_raw(
            "GET",
            &format!("/books/{cid}/pages/0?w=160"),
            None,
            &t.token,
            &[],
        )
        .await;
    assert_eq!(small.headers["content-type"], "image/jpeg");
    assert_eq!(
        t.status(&format!("/books/{cid}/pages/3"), &t.token).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(t.get("/books/series").await[0]["name"], "Saga");

    // progress per profile
    let r = t
        .call_raw(
            "PUT",
            &format!("/books/{cid}/progress"),
            Some(json!({"position": "1", "percent": 0.5})),
            &t.token,
            &[],
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let cd = t.get(&format!("/books/{cid}")).await;
    assert_eq!(
        (
            cd["resume"]["position"].as_str(),
            cd["resume"]["percent"].as_f64()
        ),
        (Some("1"), Some(0.5))
    );
    assert_eq!(cd["resume"]["finished"], false);
    assert_eq!(t.get("/books/continue").await[0]["id"], cid);
    // book picks: recently added at least, and nothing to request without requests set up
    let picks = t.get("/books/discover").await;
    // new fields for the apps: nothing to say about an empty library, and no genres without requests
    assert!(picks["empty"].is_null(), "{picks}");
    assert_eq!(picks["canRequest"], false, "{picks}");
    assert_eq!(picks["genres"], serde_json::json!([]), "{picks}");
    assert!(
        t.get("/books/discover?kind=ebook").await["rows"].is_array(),
        "one form at a time still works"
    );
    assert!(
        picks["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["title"] == "Recently added"),
        "{picks}"
    );
    assert_eq!(picks["suggestedBooks"], json!([]));
    assert_eq!(
        t.get("/books?filter=reading").await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let r = t
        .call_raw(
            "PUT",
            &format!("/books/{cid}/progress"),
            Some(json!({"position": "2", "percent": 1.0})),
            &t.token,
            &[],
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        t.get(&format!("/books/{cid}")).await["resume"]["finished"],
        true
    );
    assert_eq!(t.get("/books/continue").await.as_array().unwrap().len(), 0);

    if have_ffmpeg {
        let ab = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["kind"] == "audiobook")
            .expect("folder audiobook")
            .clone();
        assert_eq!(
            (ab["title"].as_str(), ab["author"].as_str()),
            (Some("My Book"), Some("Some Author"))
        );
        let abd = t
            .get(&format!("/books/{}", ab["id"].as_str().unwrap()))
            .await;
        let parts = abd["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 2);
        assert!(abd["fileUrl"].is_null());
        assert_eq!(
            abd["chapters"][0]["title"], "First chapter",
            "ordered by track number, not file name"
        );
        assert_eq!(abd["chapters"][1]["title"], "Second chapter");
        assert!(
            parts[1]["startMs"].as_i64().unwrap() > 800,
            "second part starts after the first"
        );
        let total = abd["durationMs"].as_i64().unwrap();
        assert!(total > 1800 && total < 2600, "{total}");
        let r = t
            .call_raw(
                "GET",
                parts[0]["url"]
                    .as_str()
                    .unwrap()
                    .trim_start_matches("/api/v1"),
                None,
                &t.token,
                &[("range", "bytes=0-1")],
            )
            .await;
        assert_eq!(r.status, StatusCode::PARTIAL_CONTENT);
    }

    // ---- library access: a user limited to the music library cannot see photos or books
    let hash = tachyon_api::auth::hash_password("another one").unwrap();
    let uid = cat
        .create_user(
            "kid",
            &hash,
            &json!({"admin": false, "libraries": [music.0]}),
        )
        .await
        .unwrap();
    let pid = cat.upsert_profile(uid, "kid").await.unwrap();
    let kid = Tokens::new(b"k".to_vec(), 3600).issue(uid.0, pid.0, chrono::Utc::now().timestamp());
    let r = t.call_raw("GET", "/photos", None, &kid, &[]).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&r.body).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        t.status(&format!("/photos/{id}"), &kid).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.status(&format!("/photos/{id}/thumb"), &kid).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.status(&format!("/books/{cid}"), &kid).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.status(&format!("/books/{cid}/pages/0"), &kid).await,
        StatusCode::NOT_FOUND
    );
    let r = t.call_raw("GET", "/books", None, &kid, &[]).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&r.body).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    if have_ffmpeg {
        let r = t.call_raw("GET", "/music/albums", None, &kid, &[]).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&r.body).unwrap()["items"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
    let _ = (photos, books);
    t.finish().await;
}

/// Audiobooks in a music library were filed as albums. The tagger files them as audiobooks now,
/// and migration 1600 moves the ones already indexed (run here against rows that exist).
#[tokio::test(flavor = "multi_thread")]
async fn audiobooks_in_a_music_library_are_filed_as_audiobooks() {
    if !ffmpeg_ok() {
        eprintln!("SKIP: no ffmpeg, so the audiobook fixtures could not be made");
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let r = root.path();
    mp3(
        r,
        "music/Artist/Album/01 Song.mp3",
        &[
            ("title", "Song"),
            ("artist", "Artist"),
            ("album", "Album"),
            ("genre", "Rock"),
        ],
        false,
    );
    for (n, f) in [(1, "ch1.mp3"), (2, "ch2.mp3")] {
        mp3(
            r,
            &format!("music/Atomic Habits/{f}"),
            &[
                ("title", &format!("Chapter {n}")),
                ("artist", "James Clear"),
                ("album", "Atomic Habits"),
                ("genre", "Audiobook"),
                ("track", &format!("{n}/2")),
            ],
            false,
        );
    }
    mp3(
        r,
        "music/Audiobooks/Other Book/01.mp3",
        &[
            ("title", "One"),
            ("artist", "Someone"),
            ("album", "Other Book"),
        ],
        false,
    );
    let Some((t, cfg)) = setup(r).await else {
        return;
    };
    let cat = &t.cat;
    let music = cat
        .upsert_library(
            "Music",
            LibraryKind::Music,
            &json!({"path_prefixes": ["music"]}),
        )
        .await
        .unwrap();
    // where the apps look for audiobooks
    cat.upsert_library(
        "Books",
        LibraryKind::Books,
        &json!({"path_prefixes": ["books"]}),
    )
    .await
    .unwrap();
    Ingester::new(cat.clone()).sync_source(&cfg).await.unwrap();
    let mut sources = HashMap::new();
    sources.insert(
        "disk".to_string(),
        Arc::new(Source::new(cfg.clone()).unwrap()),
    );
    let tagger = MediaTagger::new(
        cat.clone(),
        sources,
        ArtStore::new(t._art.path().to_path_buf()).unwrap(),
        TaggerConfig::default(),
    );

    // Old data: what the tagger used to do, every file filed as a music track and album.
    let files: Vec<(i64, String)> =
        sqlx::query_as("SELECT file_id, path FROM media_files ORDER BY path")
            .fetch_all(cat.pool())
            .await
            .unwrap();
    assert_eq!(files.len(), 4);
    for (id, path) in &files {
        let (artist, album, genre) = if path.contains("Atomic") {
            ("James Clear", "Atomic Habits", Some("Audiobook"))
        } else if path.contains("Other Book") {
            ("Someone", "Other Book", None)
        } else {
            ("Artist", "Album", Some("Rock"))
        };
        cat.store_track(&NewTrack {
            file_id: *id,
            library_id: music.0,
            artist: artist.into(),
            artist_key: artist.to_lowercase(),
            artist_sort: artist.into(),
            album: album.into(),
            album_key: album.to_lowercase(),
            album_sort: album.into(),
            title: "t".into(),
            disc: 1,
            genre: genre.map(String::from),
            ..Default::default()
        })
        .await
        .unwrap();
    }
    sqlx::query("UPDATE media_files SET state = 'done'")
        .execute(cat.pool())
        .await
        .unwrap();
    let albums: i64 = sqlx::query_scalar("SELECT count(*) FROM music_albums")
        .fetch_one(cat.pool())
        .await
        .unwrap();
    assert_eq!(albums, 3);

    // The migration takes the audiobooks out of Music, tidies up and queues them again.
    sqlx::raw_sql(include_str!(
        "../../catalog/migrations/1600_audiobooks_filed_as_music.sql"
    ))
    .execute(cat.pool())
    .await
    .unwrap();
    let left: Vec<String> = sqlx::query_scalar("SELECT title FROM music_albums ORDER BY title")
        .fetch_all(cat.pool())
        .await
        .unwrap();
    assert_eq!(left, ["Album"], "no audiobook albums are left");
    let artists: i64 = sqlx::query_scalar("SELECT count(*) FROM music_artists")
        .fetch_one(cat.pool())
        .await
        .unwrap();
    assert_eq!(artists, 1, "no empty artists are left");
    let pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM media_files WHERE state = 'pending'")
            .fetch_one(cat.pool())
            .await
            .unwrap();
    assert_eq!(pending, 3);

    // Reading them again files them as audiobooks (and a fresh read does the same).
    while tagger.run_once(50).await.unwrap() > 0 {}
    let list = t.get("/books?kind=audiobook").await;
    let mut titles: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["title"].as_str().unwrap())
        .collect();
    titles.sort();
    assert_eq!(titles, ["Atomic Habits", "Other Book"], "{list}");
    let albums = t.get(&format!("/music/albums?library={}", music.0)).await;
    assert_eq!(albums["items"].as_array().unwrap().len(), 1, "{albums}");
    assert_eq!(albums["items"][0]["title"], "Album");
    let genres: i64 =
        sqlx::query_scalar("SELECT count(*) FROM music_tracks WHERE genre = 'Audiobook'")
            .fetch_one(cat.pool())
            .await
            .unwrap();
    assert_eq!(genres, 0);
    t.finish().await;
}
