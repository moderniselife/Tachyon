//! A mock plex.tv plus a mock friend's Plex server in one axum app, for tests. The friend's
//! server logs every request (so tests can check who it was told is asking, and how often) and can
//! be switched offline.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde_json::{json, Value};

pub const MACHINE: &str = "machine-sam-0001";
pub const SERVER_NAME: &str = "Sam's Plex";
pub const ACCOUNT_TOKEN: &str = "acct-token-xyz";
pub const SERVER_TOKEN: &str = "friend-access-token";
/// Size of every mock file.
pub const FILE_BYTES: usize = 200_000;

#[derive(Debug, Clone, Default)]
pub struct MockItem {
    pub rating_key: String,
    pub title: String,
    pub year: i32,
    pub guids: Vec<String>,
    /// `/library/parts/...` key; empty for shows.
    pub part_key: String,
    pub duration_ms: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct MockEpisode {
    pub item: MockItem,
    pub show_key: String,
    pub season: i32,
    pub index: i32,
}

#[derive(Debug, Clone, Default)]
pub struct MockLibrary {
    pub movies: Vec<MockItem>,
    pub shows: Vec<MockItem>,
    pub episodes: Vec<MockEpisode>,
}

#[derive(Debug, Clone)]
pub struct Logged {
    pub path: String,
    pub query: String,
    pub token: Option<String>,
    pub product: Option<String>,
    pub client_id: Option<String>,
    pub device: Option<String>,
    pub range: Option<String>,
}

pub struct MockState {
    pub library: Mutex<MockLibrary>,
    pub log: Mutex<Vec<Logged>>,
    pub online: AtomicBool,
    pub approved: AtomicBool,
    pub pin_polls: AtomicU32,
    pub transcodes: Mutex<Vec<String>>,
    pub stopped: Mutex<Vec<String>>,
    /// Becomes the address the resources list gives out.
    pub addr: Mutex<Option<SocketAddr>>,
}

pub struct MockPlex {
    pub addr: SocketAddr,
    pub state: Arc<MockState>,
}

impl MockPlex {
    pub async fn spawn(library: MockLibrary) -> Self {
        let state = Arc::new(MockState {
            library: Mutex::new(library),
            log: Default::default(),
            online: AtomicBool::new(true),
            approved: AtomicBool::new(false),
            pin_polls: AtomicU32::new(0),
            transcodes: Default::default(),
            stopped: Default::default(),
            addr: Default::default(),
        });
        let app = Router::new().fallback(handle).with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        *state.addr.lock().unwrap() = Some(addr);
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        Self { addr, state }
    }

    /// Both plex.tv bases (the mock serves plex.tv and clients.plex.tv under one prefix).
    pub fn tv_bases(&self) -> (String, String) {
        let b = format!("http://{}/tv", self.addr);
        (b.clone(), b)
    }

    pub fn friend_url(&self) -> String {
        format!("http://{}/friend", self.addr)
    }

    pub fn requests_to(&self, prefix: &str) -> Vec<Logged> {
        self.state
            .log
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.path.starts_with(prefix))
            .cloned()
            .collect()
    }

    pub fn set_online(&self, on: bool) {
        self.state.online.store(on, Ordering::SeqCst);
    }

    pub fn approve_pin(&self) {
        self.state.approved.store(true, Ordering::SeqCst);
    }
}

pub fn movie(n: u32, title: &str, year: i32, tmdb: i64) -> MockItem {
    MockItem {
        rating_key: n.to_string(),
        title: title.into(),
        year,
        guids: vec![format!("tmdb://{tmdb}"), format!("imdb://tt{:07}", tmdb)],
        part_key: format!(
            "/library/parts/{n}/1700000000/{}.mkv",
            title.replace(' ', "%20")
        ),
        duration_ms: 7_200_000,
        updated_at: 1_700_000_000 + n as i64,
    }
}

fn media_json(it: &MockItem) -> Value {
    if it.part_key.is_empty() {
        return json!([]);
    }
    json!([{ "container": "mkv", "videoCodec": "h264", "audioCodec": "aac", "audioChannels": 2, "width": 1920, "height": 1080, "bitrate": 8000, "duration": it.duration_ms,
             "Part": [{ "id": it.rating_key.parse::<i64>().unwrap_or(0), "key": it.part_key, "file": format!("/srv/{}.mkv", it.title), "size": FILE_BYTES, "container": "mkv", "duration": it.duration_ms }] }])
}

fn item_json(it: &MockItem, kind: &str) -> Value {
    json!({ "ratingKey": it.rating_key, "type": kind, "title": it.title, "year": it.year, "summary": format!("About {}", it.title), "duration": it.duration_ms, "updatedAt": it.updated_at,
            "Guid": it.guids.iter().map(|g| json!({ "id": g })).collect::<Vec<_>>(), "Media": media_json(it) })
}

fn query_of(q: &str, key: &str) -> Option<String> {
    q.split('&').find_map(|kv| {
        kv.split_once('=')
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| v.to_owned())
    })
}

fn json_ok(v: Value) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], v.to_string()).into_response()
}

fn file_bytes(from: usize, to: usize) -> Vec<u8> {
    (from..to).map(|i| (i % 251) as u8).collect()
}

async fn handle(State(st): State<Arc<MockState>>, req: Request) -> Response {
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or("").to_owned();
    let h: &HeaderMap = req.headers();
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let token = get("x-plex-token").or_else(|| query_of(&query, "X-Plex-Token"));
    st.log.lock().unwrap().push(Logged {
        path: path.clone(),
        query: query.clone(),
        token: token.clone(),
        product: get("x-plex-product"),
        client_id: get("x-plex-client-identifier"),
        device: get("x-plex-device-name"),
        range: get("range"),
    });

    if let Some(rest) = path.strip_prefix("/tv") {
        return tv(&st, req.method().as_str(), rest, token.as_deref());
    }
    let Some(rest) = path.strip_prefix("/friend") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !st.online.load(Ordering::SeqCst) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if token.as_deref() != Some(SERVER_TOKEN) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let lib = st.library.lock().unwrap().clone();
    match rest {
        "/identity" => json_ok(json!({ "MediaContainer": { "machineIdentifier": MACHINE } })),
        "/library/sections" => json_ok(json!({ "MediaContainer": { "Directory": [
            { "key": "1", "type": "movie", "title": "Movies" }, { "key": "2", "type": "show", "title": "TV" }, { "key": "3", "type": "artist", "title": "Music" }] } })),
        r if r.starts_with("/library/sections/") && r.ends_with("/all") => {
            let kind: u8 = query_of(&query, "type")
                .and_then(|t| t.parse().ok())
                .unwrap_or(1);
            let start: usize = query_of(&query, "X-Plex-Container-Start")
                .and_then(|t| t.parse().ok())
                .unwrap_or(0);
            let size: usize = query_of(&query, "X-Plex-Container-Size")
                .and_then(|t| t.parse().ok())
                .unwrap_or(50);
            let since: i64 = query_of(&query, "updatedAt%3E%3E%3D")
                .and_then(|t| t.parse().ok())
                .unwrap_or(0);
            let all: Vec<Value> = match kind {
                1 => lib
                    .movies
                    .iter()
                    .filter(|m| m.updated_at >= since)
                    .map(|m| item_json(m, "movie"))
                    .collect(),
                2 => lib
                    .shows
                    .iter()
                    .filter(|m| m.updated_at >= since)
                    .map(|m| item_json(m, "show"))
                    .collect(),
                _ => lib
                    .episodes
                    .iter()
                    .filter(|e| e.item.updated_at >= since)
                    .map(|e| {
                        let mut v = item_json(&e.item, "episode");
                        v["grandparentRatingKey"] = json!(e.show_key);
                        v["parentIndex"] = json!(e.season);
                        v["index"] = json!(e.index);
                        v
                    })
                    .collect(),
            };
            let total = all.len();
            let page: Vec<Value> = all.into_iter().skip(start).take(size).collect();
            json_ok(
                json!({ "MediaContainer": { "size": page.len(), "totalSize": total, "Metadata": page } }),
            )
        }
        r if r.starts_with("/library/metadata/") => {
            let rk = r.trim_start_matches("/library/metadata/");
            let found = lib
                .movies
                .iter()
                .chain(lib.shows.iter())
                .map(|m| (m, "movie"))
                .chain(lib.episodes.iter().map(|e| (&e.item, "episode")))
                .find(|(m, _)| m.rating_key == rk);
            match found {
                Some((m, k)) => json_ok(
                    json!({ "MediaContainer": { "size": 1, "Metadata": [item_json(m, k)] } }),
                ),
                None => StatusCode::NOT_FOUND.into_response(),
            }
        }
        r if r.starts_with("/library/parts/") => {
            let range = get("range").and_then(|r| r.strip_prefix("bytes=").map(str::to_owned));
            match range.and_then(|r| r.split_once('-').map(|(a, b)| (a.to_owned(), b.to_owned()))) {
                Some((a, b)) => {
                    let from: usize = a.parse().unwrap_or(0).min(FILE_BYTES);
                    let to: usize = b
                        .parse::<usize>()
                        .map(|x| x + 1)
                        .unwrap_or(FILE_BYTES)
                        .min(FILE_BYTES);
                    Response::builder()
                        .status(StatusCode::PARTIAL_CONTENT)
                        .header(
                            header::CONTENT_RANGE,
                            format!("bytes {from}-{}/{FILE_BYTES}", to.saturating_sub(1)),
                        )
                        .header(header::ACCEPT_RANGES, "bytes")
                        .body(Body::from(file_bytes(from, to)))
                        .unwrap()
                }
                None => Response::builder()
                    .header(header::ACCEPT_RANGES, "bytes")
                    .body(Body::from(file_bytes(0, FILE_BYTES)))
                    .unwrap(),
            }
        }
        "/video/:/transcode/universal/start.m3u8" => {
            let session = query_of(&query, "session").unwrap_or_default();
            st.transcodes
                .lock()
                .unwrap()
                .push(format!("{}?{}", path, query));
            let body = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720\nsession/{session}/base/index.m3u8?X-Plex-Token={SERVER_TOKEN}\n");
            (
                [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")],
                body,
            )
                .into_response()
        }
        r if r.starts_with("/video/:/transcode/universal/session/")
            && r.ends_with("/index.m3u8") =>
        {
            let body = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:4.0,\n00000.ts\n#EXTINF:4.0,\n00001.ts\n#EXT-X-ENDLIST\n";
            (
                [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")],
                body,
            )
                .into_response()
        }
        r if r.starts_with("/video/:/transcode/universal/session/") && r.ends_with(".ts") => {
            ([(header::CONTENT_TYPE, "video/mp2t")], file_bytes(0, 1880)).into_response()
        }
        "/video/:/transcode/universal/stop" => {
            st.stopped
                .lock()
                .unwrap()
                .push(query_of(&query, "session").unwrap_or_default());
            StatusCode::OK.into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

fn tv(st: &MockState, method: &str, rest: &str, token: Option<&str>) -> Response {
    match (method, rest) {
        ("POST", "/api/v2/pins") => json_ok(json!({ "id": 5, "code": "ABCD", "authToken": null })),
        ("GET", "/api/v2/pins/5") => {
            st.pin_polls.fetch_add(1, Ordering::SeqCst);
            let tok = st.approved.load(Ordering::SeqCst).then_some(ACCOUNT_TOKEN);
            json_ok(json!({ "id": 5, "code": "ABCD", "authToken": tok }))
        }
        ("GET", "/api/v2/user") => {
            if token != Some(ACCOUNT_TOKEN) {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            json_ok(json!({ "username": "joe" }))
        }
        ("GET", "/api/v2/resources") => {
            if token != Some(ACCOUNT_TOKEN) {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            let addr = st.addr.lock().unwrap().expect("addr");
            json_ok(json!([
                { "name": SERVER_NAME, "provides": "server", "owned": false, "accessToken": SERVER_TOKEN, "clientIdentifier": MACHINE, "sourceTitle": "sam",
                  "connections": [
                    { "protocol": "http", "address": "127.0.0.1", "port": addr.port(), "uri": format!("http://{addr}/friend"), "local": true, "relay": false, "IPv6": false },
                    { "protocol": "https", "address": "203.0.113.1", "port": 1, "uri": "https://203-0-113-1.dead.plex.direct:1", "local": false, "relay": true, "IPv6": false }] },
                { "name": "My own server", "provides": "server", "owned": true, "accessToken": "mine", "clientIdentifier": "machine-mine", "connections": [] }
            ]))
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
