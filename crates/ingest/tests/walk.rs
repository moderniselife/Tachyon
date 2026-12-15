//! Walker tests: WebDAV XML fixtures and a mock WebDAV server, local temp dirs, path lists, events.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{Method, StatusCode, Uri};
use axum::response::IntoResponse;
use axum::Router;
use futures::StreamExt;
use tachyon_ingest::*;

// ---- multistatus parsing --------------------------------------------------------------------

const FIXTURE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>/dav/Movies/</D:href>
    <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype>
      <D:getlastmodified>Tue, 03 Mar 2026 10:00:00 GMT</D:getlastmodified></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>/dav/Movies/Am%C3%A9lie%20(2001)/</D:href>
    <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>/dav/Movies/Tom%20&amp;%20Jerry%20(1992).mkv</D:href>
    <D:propstat><D:prop>
      <D:resourcetype/>
      <D:getcontentlength>1234567890</D:getcontentlength>
      <D:getlastmodified>Tue, 03 Mar 2026 10:15:30 GMT</D:getlastmodified>
      <D:getetag>"abc123"</D:getetag></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>http://host:8085/dav/Movies/100%25%20Wolf%20%5B2020%5D.mp4</D:href>
    <D:propstat><D:prop><D:getcontentlength>42</D:getcontentlength><D:getetag>W/"weak"</D:getetag></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
    <D:propstat><D:prop><D:getlastmodified/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat>
  </D:response>
</D:multistatus>"#;

#[test]
fn parses_multistatus_with_encoded_names() {
    let e = parse_multistatus(FIXTURE).unwrap();
    assert_eq!(e.len(), 4);
    assert_eq!(e[0].href, "/dav/Movies");
    assert!(e[0].is_dir);
    assert_eq!(e[1].href, "/dav/Movies/Amélie (2001)");
    assert!(e[1].is_dir);
    assert_eq!(e[2].href, "/dav/Movies/Tom & Jerry (1992).mkv");
    assert!(!e[2].is_dir);
    assert_eq!(e[2].size, Some(1_234_567_890));
    assert_eq!(e[2].etag.as_deref(), Some("abc123"));
    assert_eq!(
        e[2].modified.unwrap().to_rfc3339(),
        "2026-03-03T10:15:30+00:00"
    );
    assert_eq!(
        e[3].href,
        "http://host:8085/dav/Movies/100% Wolf [2020].mp4"
    );
    assert_eq!(e[3].size, Some(42));
    assert_eq!(e[3].etag.as_deref(), Some("weak"));
    assert_eq!(
        e[3].modified, None,
        "an empty property from a 404 propstat is not a date"
    );
}

#[test]
fn parses_lowercase_and_unprefixed_namespaces() {
    let xml = r#"<multistatus xmlns="DAV:"><response><href>/a/b.mkv</href><propstat><prop>
        <getcontentlength>7</getcontentlength></prop></propstat></response>
        <d:response xmlns:d="DAV:"><d:href>/a/c/</d:href><d:propstat><d:prop>
        <d:resourcetype><d:collection></d:collection></d:resourcetype></d:prop></d:propstat></d:response></multistatus>"#;
    let e = parse_multistatus(xml).unwrap();
    assert_eq!(
        (e[0].href.as_str(), e[0].size, e[0].is_dir),
        ("/a/b.mkv", Some(7), false)
    );
    assert_eq!((e[1].href.as_str(), e[1].is_dir), ("/a/c", true));
}

#[test]
fn rejects_malformed_xml() {
    assert!(parse_multistatus("<multistatus><response><href>/a</response>").is_err());
}

// ---- mock WebDAV server ---------------------------------------------------------------------

#[derive(Clone)]
struct Dav {
    /// `Show N` folders under the collection root, each with `files` files.
    dirs: usize,
    files: usize,
    in_flight: Arc<AtomicUsize>,
    max_in_flight: Arc<AtomicUsize>,
    requests: Arc<AtomicUsize>,
    fail_first: Arc<AtomicUsize>,
}

fn enc(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

fn file_entry(href: &str, size: u64) -> String {
    format!(
        "<D:response><D:href>{href}</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>{size}</D:getcontentlength>\
         <D:getlastmodified>Tue, 03 Mar 2026 10:15:30 GMT</D:getlastmodified><D:getetag>\"e{size}\"</D:getetag></D:prop>\
         <D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
    )
}

fn dir_entry(href: &str) -> String {
    format!(
        "<D:response><D:href>{href}</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop>\
         <D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
    )
}

async fn dav_handler(State(s): State<Dav>, method: Method, uri: Uri) -> impl IntoResponse {
    if method.as_str() != "PROPFIND" {
        return (StatusCode::METHOD_NOT_ALLOWED, String::new());
    }
    s.requests.fetch_add(1, Ordering::SeqCst);
    let now = s.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
    s.max_in_flight.fetch_max(now, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(30)).await;
    s.in_flight.fetch_sub(1, Ordering::SeqCst);
    if s.fail_first.load(Ordering::SeqCst) > 0 && s.fail_first.fetch_sub(1, Ordering::SeqCst) > 0 {
        return (StatusCode::SERVICE_UNAVAILABLE, String::new());
    }

    let path = percent_encoding::percent_decode_str(uri.path())
        .decode_utf8_lossy()
        .into_owned();
    let rel = path
        .trim_start_matches("/dav")
        .trim_matches('/')
        .to_string();
    let mut body = String::from("<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\">");
    let me = if rel.is_empty() {
        "/dav/".to_string()
    } else {
        format!(
            "/dav/{}/",
            rel.split('/').map(enc).collect::<Vec<_>>().join("/")
        )
    };
    body.push_str(&dir_entry(&me));
    if rel.is_empty() {
        for d in 0..s.dirs {
            body.push_str(&dir_entry(&format!(
                "/dav/{}/",
                enc(&format!("Show {d} (20{:02})", d % 30))
            )));
        }
        body.push_str(&dir_entry("/dav/Samples/"));
        body.push_str(&dir_entry("/dav/.hidden/"));
        body.push_str(&file_entry("/dav/readme.txt", 5));
    } else if rel.starts_with("Show ") && !rel.contains('/') {
        for f in 0..s.files {
            body.push_str(&file_entry(
                &format!(
                    "/dav/{}/{}",
                    rel.split('/').map(enc).collect::<Vec<_>>().join("/"),
                    enc(&format!("Show S01E{:02}.mkv", f + 1))
                ),
                1000 + f as u64,
            ));
        }
        body.push_str(&file_entry(
            &format!("/dav/{}/{}", enc(&rel), enc("Show S01E01.sample.mkv")),
            9,
        ));
        body.push_str(&dir_entry(&format!(
            "/dav/{}/{}/",
            enc(&rel),
            enc("Season 02")
        )));
    } else if rel.ends_with("Season 02") {
        body.push_str(&file_entry(
            &format!(
                "/dav/{}/{}",
                rel.split('/').map(enc).collect::<Vec<_>>().join("/"),
                enc("Show S02E01 & more.mkv")
            ),
            77,
        ));
    } else {
        return (StatusCode::NOT_FOUND, String::new());
    }
    body.push_str("</D:multistatus>");
    (StatusCode::MULTI_STATUS, body)
}

async fn serve(dav: Dav) -> String {
    let app = Router::new().fallback(dav_handler).with_state(dav);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}/dav")
}

fn new_dav(dirs: usize, files: usize) -> Dav {
    Dav {
        dirs,
        files,
        in_flight: Default::default(),
        max_in_flight: Default::default(),
        requests: Default::default(),
        fail_first: Default::default(),
    }
}

async fn collect(s: impl futures::Stream<Item = Result<FileEvent>>) -> (Vec<FileEvent>, usize) {
    let items: Vec<_> = s.collect().await;
    let errs = items.iter().filter(|i| i.is_err()).count();
    (items.into_iter().filter_map(|i| i.ok()).collect(), errs)
}

#[tokio::test]
async fn webdav_walk_recurses_decodes_and_filters() {
    let dav = new_dav(5, 3);
    let url = serve(dav.clone()).await;
    let (evs, errs) = collect(walk_webdav("dav".into(), WebDavConfig::new(url))).await;
    assert_eq!(errs, 0);
    let paths: BTreeSet<_> = evs.iter().map(|e| e.path.clone()).collect();
    // 5 shows x (3 episodes + 1 in Season 02); sample file, readme, Samples and .hidden are skipped
    assert_eq!(paths.len(), 20, "{paths:?}");
    assert!(paths.contains("Show 0 (2000)/Show S01E01.mkv"));
    assert!(paths.contains("Show 4 (2004)/Season 02/Show S02E01 & more.mkv"));
    assert!(paths
        .iter()
        .all(|p| !p.contains("sample") && !p.contains("Samples") && !p.contains("hidden")));
    let e = evs
        .iter()
        .find(|e| e.path == "Show 1 (2001)/Show S01E02.mkv")
        .unwrap();
    assert_eq!(
        (e.kind, e.source.as_str(), e.size),
        (FileEventKind::Added, "dav", Some(1001))
    );
    assert_eq!(e.etag.as_deref(), Some("e1001"));
    assert_eq!(e.mtime.unwrap().to_rfc3339(), "2026-03-03T10:15:30+00:00");
    // root + 5 shows + 5 season folders
    assert_eq!(dav.requests.load(Ordering::SeqCst), 11);
}

#[tokio::test]
async fn webdav_concurrency_is_bounded() {
    let dav = new_dav(24, 1);
    let url = serve(dav.clone()).await;
    let mut cfg = WebDavConfig::new(url);
    cfg.concurrency = 3;
    let (evs, errs) = collect(walk_webdav("dav".into(), cfg)).await;
    assert_eq!((evs.len(), errs), (48, 0));
    let max = dav.max_in_flight.load(Ordering::SeqCst);
    assert!(max <= 3, "max in flight {max}");
    assert!(max >= 2, "expected some parallelism, got {max}");
}

#[tokio::test]
async fn webdav_retries_busy_answers() {
    let dav = new_dav(2, 1);
    dav.fail_first.store(2, Ordering::SeqCst);
    let url = serve(dav).await;
    let (evs, errs) = collect(walk_webdav("dav".into(), WebDavConfig::new(url))).await;
    assert_eq!((evs.len(), errs), (4, 0));
}

#[tokio::test]
async fn webdav_unreachable_folder_is_an_error_item() {
    // nothing listens here
    let mut cfg = WebDavConfig::new("http://127.0.0.1:1/dav");
    cfg.attempts = 1;
    let (evs, errs) = collect(walk_webdav("dav".into(), cfg)).await;
    assert_eq!((evs.len(), errs), (0, 1));
}

#[tokio::test]
async fn walk_source_dispatches_on_kind() {
    let url = serve(new_dav(1, 1)).await;
    let cfg: tachyon_source::SourceConfig =
        serde_json::from_value(serde_json::json!({"name": "d", "kind": "http", "base_url": url}))
            .unwrap();
    let (evs, _) = collect(walk_source(&cfg).unwrap()).await;
    assert_eq!(evs.len(), 2);
    let bad: tachyon_source::SourceConfig =
        serde_json::from_value(serde_json::json!({"name": "d", "kind": "local"})).unwrap();
    assert!(walk_source(&bad).is_err());
}

// ---- local ----------------------------------------------------------------------------------

fn touch(root: &std::path::Path, rel: &str, bytes: usize) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, vec![0u8; bytes]).unwrap();
}

#[tokio::test]
async fn local_walk_filters_and_reports_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    touch(r, "Movies/Alien (1979)/Alien.1979.1080p.mkv", 10);
    touch(r, "Movies/Alien (1979)/Sample/sample.mkv", 1);
    touch(r, "Movies/Alien (1979)/alien-sample.mp4", 1);
    touch(r, "Movies/Alien (1979)/poster.jpg", 1);
    touch(r, "Movies/Alien (1979)/.hidden.mkv", 1);
    touch(r, ".Trash/x.mkv", 1);
    touch(r, "@eaDir/y.mkv", 1);
    touch(r, "Shows/Dark/Season 1/Dark.S01E01.MP4", 20);
    touch(r, "Shows/Dark/Season 1/Dark.S01E02.ts", 30);
    touch(r, "Shows/Dark/Season 1/Dark.S01E03.webm", 40);
    touch(r, "Shows/Dark/Season 1/notes.txt", 5);
    touch(r, "Shows/Dark/Season 1/Dark.S01E04.avi", 50);
    touch(r, "Shows/Dark/Season 1/Dark.S01E05.m4v", 60);
    let (evs, errs) = collect(walk_local(r.to_path_buf(), "nas".into())).await;
    assert_eq!(errs, 0);
    let got: Vec<(String, u64)> = evs
        .iter()
        .map(|e| (e.path.clone(), e.size.unwrap()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("Movies/Alien (1979)/Alien.1979.1080p.mkv".to_string(), 10),
            ("Shows/Dark/Season 1/Dark.S01E01.MP4".into(), 20),
            ("Shows/Dark/Season 1/Dark.S01E02.ts".into(), 30),
            ("Shows/Dark/Season 1/Dark.S01E03.webm".into(), 40),
            ("Shows/Dark/Season 1/Dark.S01E04.avi".into(), 50),
            ("Shows/Dark/Season 1/Dark.S01E05.m4v".into(), 60),
        ]
    );
    assert!(evs.iter().all(|e| e.source == "nas"
        && e.mtime.is_some()
        && e.mtime.unwrap().timestamp_subsec_nanos() == 0));
}

#[tokio::test]
async fn local_walk_of_missing_root_is_an_error_item() {
    let (evs, errs) = collect(walk_local("/definitely/not/here".into(), "x".into())).await;
    assert_eq!((evs.len(), errs), (0, 1));
}

#[cfg(unix)]
#[tokio::test]
async fn local_walk_follows_file_symlinks_but_not_folder_loops() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    touch(r, "real/a.mkv", 3);
    std::os::unix::fs::symlink(r.join("real/a.mkv"), r.join("link.mkv")).unwrap();
    std::os::unix::fs::symlink(r, r.join("real/loop")).unwrap();
    let (evs, errs) = collect(walk_local(r.to_path_buf(), "s".into())).await;
    assert_eq!(errs, 0);
    let p: Vec<_> = evs.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(p, vec!["link.mkv", "real/a.mkv"]);
}

// ---- path list ------------------------------------------------------------------------------

#[test]
fn path_list_lines() {
    assert_eq!(
        parse_list_line("Movies/A (2020)/a.mkv"),
        Some((None, "Movies/A (2020)/a.mkv".into()))
    );
    assert_eq!(
        parse_list_line("1234\t/Movies/b.mp4\r"),
        Some((Some(1234), "Movies/b.mp4".into()))
    );
    assert_eq!(
        parse_list_line("./Shows\\X\\x.S01E01.mkv"),
        Some((None, "Shows/X/x.S01E01.mkv".into()))
    );
    assert_eq!(
        parse_list_line("a\tb/c.mkv"),
        Some((None, "a\tb/c.mkv".into())),
        "a non-numeric first field is part of the path"
    );
    assert_eq!(parse_list_line(""), None);
    assert_eq!(parse_list_line("# comment"), None);
    assert_eq!(parse_list_line("Movies/readme.txt"), None);
    assert_eq!(parse_list_line("Movies/Samples/x.mkv"), None);
    // music and books go through too: the library rules decide what is kept
    assert_eq!(
        parse_list_line("12\tmusic/Artist - Album/01. Song.flac"),
        Some((Some(12), "music/Artist - Album/01. Song.flac".to_string()))
    );
    assert!(parse_list_line("audiobooks/Book/Book.m4b").is_some());
    assert_eq!(parse_list_line("music/Artist - Album/00.Info.nfo"), None);
    assert_eq!(parse_list_line("Movies/.cache/x.mkv"), None);
    assert_eq!(parse_list_line("99\tMovies/x-sample.mkv"), None);
}

#[tokio::test]
async fn path_list_stream_and_file() {
    let text = "# bulk import\n100\tMovies/A (2020)/a.mkv\nShows/B/b.S01E01.mkv\n\nnotes.txt\n";
    let (evs, errs) = collect(walk_path_list(
        "bulk".into(),
        std::io::Cursor::new(text.as_bytes().to_vec()),
    ))
    .await;
    assert_eq!(errs, 0);
    assert_eq!(evs.len(), 2);
    assert_eq!((evs[0].size, evs[0].source.as_str()), (Some(100), "bulk"));
    assert_eq!(evs[1].size, None);

    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("list.txt");
    std::fs::write(&f, text).unwrap();
    let (evs, errs) = collect(walk_path_list_file("bulk".into(), &f)).await;
    assert_eq!((evs.len(), errs), (2, 0));
    let (evs, errs) = collect(walk_path_list_file(
        "bulk".into(),
        &dir.path().join("nope.txt"),
    ))
    .await;
    assert_eq!((evs.len(), errs), (0, 1));
}

// ---- events ---------------------------------------------------------------------------------

#[test]
fn nats_payload_decoding() {
    let ev = decode_nats_payload(br#"{"event":"added","source":"sd","path":"Movies/A (2020)/a.mkv","size":123,"etag":"x","mtime":"2026-03-03T10:00:00Z"}"#).unwrap();
    assert_eq!(ev.kind, FileEventKind::Added);
    assert_eq!((ev.size, ev.etag.as_deref()), (Some(123), Some("x")));
    assert_eq!(ev.mtime.unwrap().timestamp(), 1772532000);

    // aliases, unix seconds and milliseconds, missing optionals
    let ev = decode_nats_payload(br#"{"kind":"deleted","source":"sd","path":"a.mkv"}"#).unwrap();
    assert_eq!(
        (ev.kind, ev.size, ev.mtime),
        (FileEventKind::Removed, None, None)
    );
    let a =
        decode_nats_payload(br#"{"event":"modified","path":"a.mkv","mtime":1772532000}"#).unwrap();
    let b = decode_nats_payload(br#"{"event":"changed","path":"a.mkv","mtime":1772532000000}"#)
        .unwrap();
    assert_eq!(a.mtime, b.mtime);
    assert_eq!(a.kind, FileEventKind::Changed);

    assert!(decode_nats_payload(b"not json").is_err());
    assert!(decode_nats_payload(br#"{"event":"exploded","path":"a"}"#).is_err());
    assert!(decode_nats_payload(br#"{"event":"added"}"#).is_err());
}

#[test]
fn nats_subject_fills_missing_source_and_round_trips() {
    assert_eq!(subject_for_source("debrid.a"), "tachyon.files.debrid.a");
    assert_eq!(
        source_from_subject("tachyon.files.debrid.a"),
        Some("debrid.a")
    );
    assert_eq!(source_from_subject("other.files.x"), None);
    let ev =
        decode_nats_message("tachyon.files.nas", br#"{"event":"added","path":"a.mkv"}"#).unwrap();
    assert_eq!(ev.source, "nas");
    let ev = decode_nats_message(
        "tachyon.files.nas",
        br#"{"event":"added","source":"x","path":"a.mkv"}"#,
    )
    .unwrap();
    assert_eq!(ev.source, "x");

    let out = FileEvent::added("nas", "a.mkv", Some(5)).with_etag("e");
    let back = decode_nats_payload(&serde_json::to_vec(&out).unwrap()).unwrap();
    assert_eq!(out, back);
}
