//! Native request fulfilment, with no Seerr, Radarr or Sonarr: search an indexer (SchroDrive,
//! Prowlarr or Jackett), pick a release (`releases`), and hand it to a download client
//! (SchroDrive or anything that speaks the qBittorrent API: qBittorrent, rdt-client, Decypharr,
//! SchroDrive's own bridge). The files then arrive through the library's sources as usual.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::releases::{magnet_from_hash, Release};
use crate::trackers::{self, Tracker};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Indexer {
    /// `schrodrive`, `prowlarr` or `jackett`.
    pub kind: String,
    pub url: String,
    pub api_key: String,
    /// Private trackers searched along with it. Kept in the requests settings, not here.
    #[serde(skip)]
    pub trackers: Vec<Tracker>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Client {
    /// `schrodrive` or `qbittorrent`.
    pub kind: String,
    pub url: String,
    pub username: String,
    pub password: String,
    /// qBittorrent category (rdt-client and Decypharr route by it).
    pub category: String,
    /// The same private trackers, to fetch what they found.
    #[serde(skip)]
    pub trackers: Vec<Tracker>,
}

impl Indexer {
    /// Whether there is anything to search: the indexer itself, or a private tracker.
    pub fn ready(&self) -> bool {
        self.main_ready() || self.trackers.iter().any(Tracker::ready)
    }

    fn main_ready(&self) -> bool {
        !self.url.is_empty()
            && (self.kind == "schrodrive"
                || (matches!(self.kind.as_str(), "prowlarr" | "jackett")
                    && !self.api_key.is_empty()))
    }
}

impl Client {
    pub fn ready(&self) -> bool {
        !self.url.is_empty() && matches!(self.kind.as_str(), "schrodrive" | "qbittorrent")
    }
}

fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())
}

/// Newznab categories: 2000 movies, 5000 TV.
pub fn category(movie: bool) -> u32 {
    if movie {
        2000
    } else {
        5000
    }
}

fn s(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
}
fn n(v: &Value, keys: &[&str]) -> u64 {
    keys.iter()
        .find_map(|k| {
            v.get(*k)
                .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)))
        })
        .unwrap_or(0)
}

/// One indexer result in any of the three shapes, as a `Release`.
pub fn release_from(v: &Value) -> Option<Release> {
    let title = s(v, &["title", "Title"])?;
    let magnet = s(v, &["magnetUrl", "MagnetUri", "magnetUri"])
        .filter(|m| m.starts_with("magnet:"))
        .or_else(|| s(v, &["infoHash", "InfoHash"]).and_then(|h| magnet_from_hash(&h, &title)))
        .or_else(|| {
            s(v, &["downloadUrl", "Link", "link", "guid", "Guid"])
                .filter(|m| m.starts_with("magnet:"))
        });
    let link = s(v, &["downloadUrl", "Link", "link"]).filter(|l| l.starts_with("http"));
    Some(Release {
        size: n(v, &["size", "Size"]),
        seeders: n(v, &["seeders", "Seeders"]) as u32,
        magnet,
        link,
        indexer: s(v, &["indexer", "Tracker", "tracker"]),
        title,
        ..Default::default()
    })
}

/// Searches the indexer. Errors never contain the API key.
pub async fn search(ix: &Indexer, q: &str, movie: bool) -> Result<Vec<Release>, String> {
    search_in(ix, q, &category(movie).to_string()).await
}

/// Searches the indexer in Newznab categories (`"3040,3000"`: lossless audio, then any audio).
///
/// Several categories go as one parameter each: Prowlarr and Jackett read a repeated parameter,
/// and refuse "3040,3000" in one (Prowlarr answers 400). SchroDrive passes its one `categories`
/// parameter straight to Prowlarr, so it is searched once per category and the answers merged.
/// That was why no music, audiobook or e-book request ever found a release.
pub async fn search_in(ix: &Indexer, q: &str, cat: &str) -> Result<Vec<Release>, String> {
    let cats: Vec<&str> = cat
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect();
    let main = async {
        if ix.main_ready() {
            search_main(ix, q, &cats).await
        } else {
            Ok(vec![])
        }
    };
    let (main, private) = tokio::join!(main, trackers::search_all(&ix.trackers, q, &cats));
    match main {
        Ok(mut rs) => {
            rs.extend(private);
            Ok(rs)
        }
        Err(e) if private.is_empty() => Err(e),
        Err(e) => {
            tracing::warn!("indexer: {e}; using the private trackers' results");
            Ok(private)
        }
    }
}

async fn search_main(ix: &Indexer, q: &str, cats: &[&str]) -> Result<Vec<Release>, String> {
    if ix.kind == "schrodrive" && cats.len() > 1 {
        let mut all: Vec<Release> = vec![];
        let mut last_err = None;
        for c in cats {
            match search_one(ix, q, &[c]).await {
                Ok(rs) => {
                    for r in rs {
                        if !all
                            .iter()
                            .any(|a| a.title == r.title && a.magnet == r.magnet)
                        {
                            all.push(r);
                        }
                    }
                }
                Err(e) => last_err = Some(e),
            }
        }
        return match (all.is_empty(), last_err) {
            (true, Some(e)) => Err(e),
            _ => Ok(all),
        };
    }
    search_one(ix, q, cats).await
}

async fn search_one(ix: &Indexer, q: &str, cats: &[&str]) -> Result<Vec<Release>, String> {
    let c = http()?;
    let base = ix.url.trim_end_matches('/');
    let mut params: Vec<(&str, &str)> = vec![];
    let req = match ix.kind.as_str() {
        "schrodrive" => {
            params.push(("q", q));
            params.extend(cats.iter().map(|c| ("categories", *c)));
            c.get(format!("{base}/api/search")).query(&params)
        }
        "prowlarr" => {
            params.extend([("query", q), ("type", "search"), ("limit", "100")]);
            params.extend(cats.iter().map(|c| ("categories", *c)));
            c.get(format!("{base}/api/v1/search"))
                .header("X-Api-Key", &ix.api_key)
                .query(&params)
        }
        "jackett" => {
            params.extend([("apikey", ix.api_key.as_str()), ("Query", q)]);
            params.extend(cats.iter().map(|c| ("Category[]", *c)));
            c.get(format!("{base}/api/v2.0/indexers/all/results"))
                .query(&params)
        }
        other => return Err(format!("unknown indexer kind {other:?}")),
    };
    let res = req
        .send()
        .await
        .map_err(|e| format!("indexer unreachable: {}", e.without_url()))?;
    let st = res.status();
    if st.as_u16() == 401 || st.as_u16() == 403 {
        return Err("the indexer refused the API key".into());
    }
    let bytes = res
        .bytes()
        .await
        .map_err(|e| format!("indexer: {}", e.without_url()))?;
    let body: Value = serde_json::from_slice(&bytes)
        .map_err(|_| format!("indexer answered {st} with something that isn't JSON"))?;
    if !st.is_success() {
        return Err(format!(
            "indexer answered {st}{}",
            s(&body, &["error", "message"])
                .map(|m| format!(": {m}"))
                .unwrap_or_default()
        ));
    }
    let list = body
        .get("results")
        .or_else(|| body.get("Results"))
        .unwrap_or(&body);
    Ok(list
        .as_array()
        .map(|a| a.iter().filter_map(release_from).collect())
        .unwrap_or_default())
}

/// Hands a release to the download client.
pub async fn send(cl: &Client, r: &Release) -> Result<(), String> {
    send_as(cl, r, None).await
}

/// Like `send`, saying what the release is ("music", "audiobooks" or "books") so SchroDrive files
/// it in the right place instead of guessing from the name. Older SchroDrive versions ignore it.
pub async fn send_as(cl: &Client, r: &Release, category: Option<&str>) -> Result<(), String> {
    let c = http()?;
    let base = cl.url.trim_end_matches('/');
    if let Some(id) = &r.tracker {
        let t = cl
            .trackers
            .iter()
            .find(|t| &t.id == id)
            .ok_or("the private tracker it is from was removed")?;
        return send_private(&c, base, cl, t, r, category).await;
    }
    match cl.kind.as_str() {
        "schrodrive" => {
            let magnet = r
                .magnet
                .as_deref()
                .ok_or("SchroDrive needs a magnet link")?;
            let res = c
                .post(format!("{base}/api/add"))
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(
                    match category {
                        Some(cat) => json!({ "magnet": magnet, "name": r.title, "category": cat }),
                        None => json!({ "magnet": magnet, "name": r.title }),
                    }
                    .to_string(),
                )
                .send()
                .await
                .map_err(|e| format!("SchroDrive unreachable: {}", e.without_url()))?;
            let st = res.status();
            let body: Value =
                serde_json::from_slice(&res.bytes().await.unwrap_or_default()).unwrap_or_default();
            if st.is_success() && body.get("ok").and_then(Value::as_bool) != Some(false) {
                Ok(())
            } else {
                Err(format!(
                    "SchroDrive answered {st}{}",
                    s(&body, &["error"])
                        .map(|m| format!(": {m}"))
                        .unwrap_or_default()
                ))
            }
        }
        "qbittorrent" => {
            let sid = qbit_login(&c, base, cl).await?;
            let url = r
                .magnet
                .clone()
                .or_else(|| r.link.clone())
                .ok_or("no magnet or link")?;
            let mut form = vec![("urls", url)];
            if !cl.category.is_empty() {
                form.push(("category", cl.category.clone()));
            }
            let mut req = c.post(format!("{base}/api/v2/torrents/add")).form(&form);
            if let Some(sid) = &sid {
                req = req.header(reqwest::header::COOKIE, format!("SID={sid}"));
            }
            let res = req
                .send()
                .await
                .map_err(|e| format!("download client unreachable: {}", e.without_url()))?;
            let st = res.status();
            let text = res.text().await.unwrap_or_default();
            if st.is_success() && !text.trim().eq_ignore_ascii_case("fails.") {
                Ok(())
            } else {
                Err(format!(
                    "download client answered {st} {}",
                    text.trim().chars().take(120).collect::<String>()
                ))
            }
        }
        other => Err(format!("unknown client kind {other:?}")),
    }
}

/// Hands over a private tracker's release as its `.torrent` file.
async fn send_private(
    c: &reqwest::Client,
    base: &str,
    cl: &Client,
    t: &Tracker,
    r: &Release,
    category: Option<&str>,
) -> Result<(), String> {
    match cl.kind.as_str() {
        "schrodrive" => {
            // Asked first: a download from the tracker shouldn't be spent on nothing
            let res = c
                .get(format!("{base}/api/local-torrents"))
                .send()
                .await
                .map_err(|e| format!("SchroDrive unreachable: {}", e.without_url()))?;
            let old = res.status().as_u16() == 404;
            let v: Value =
                serde_json::from_slice(&res.bytes().await.unwrap_or_default()).unwrap_or_default();
            if old || v.get("enabled").is_none() && v.get("error").is_none() {
                return Err("private trackers need SchroDrive 0.16 or newer".into());
            }
            if v["enabled"].as_bool() == Some(false) {
                return Err("private trackers need SchroDrive's local torrents: set LOCAL_TORRENTS_ENABLED=true there".into());
            }
            if let Some(e) = s(&v, &["error"]) {
                return Err(format!("SchroDrive: {e}"));
            }
            let file = trackers::fetch(t, r).await?;
            let res = c
                .post(format!("{base}/api/local-torrents"))
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(trackers::for_schrodrive(t, r, &file, category).to_string())
                .send()
                .await
                .map_err(|e| format!("SchroDrive unreachable: {}", e.without_url()))?;
            let st = res.status();
            let v: Value =
                serde_json::from_slice(&res.bytes().await.unwrap_or_default()).unwrap_or_default();
            if st.is_success() && v["ok"].as_bool() == Some(true) {
                Ok(())
            } else {
                Err(format!(
                    "SchroDrive answered {st}{}",
                    s(&v, &["error"])
                        .map(|m| format!(": {m}"))
                        .unwrap_or_default()
                ))
            }
        }
        "qbittorrent" => {
            let sid = qbit_login(c, base, cl).await?;
            let file = trackers::fetch(t, r).await?;
            let (kind, body) = trackers::for_qbittorrent(t, r, &file, &cl.category);
            let mut req = c
                .post(format!("{base}/api/v2/torrents/add"))
                .header(reqwest::header::CONTENT_TYPE, kind)
                .body(body);
            if let Some(sid) = &sid {
                req = req.header(reqwest::header::COOKIE, format!("SID={sid}"));
            }
            let res = req
                .send()
                .await
                .map_err(|e| format!("download client unreachable: {}", e.without_url()))?;
            let st = res.status();
            let text = res.text().await.unwrap_or_default();
            if st.is_success() && !text.trim().eq_ignore_ascii_case("fails.") {
                Ok(())
            } else {
                Err(format!(
                    "download client answered {st} {}",
                    text.trim().chars().take(120).collect::<String>()
                ))
            }
        }
        other => Err(format!("unknown client kind {other:?}")),
    }
}

/// qBittorrent login; `None` when the client needs none (local bypass, or a bridge without auth).
async fn qbit_login(
    c: &reqwest::Client,
    base: &str,
    cl: &Client,
) -> Result<Option<String>, String> {
    if cl.username.is_empty() && cl.password.is_empty() {
        return Ok(None);
    }
    let res = c
        .post(format!("{base}/api/v2/auth/login"))
        .header(reqwest::header::REFERER, base)
        .form(&[
            ("username", cl.username.as_str()),
            ("password", cl.password.as_str()),
        ])
        .send()
        .await
        .map_err(|e| format!("download client unreachable: {}", e.without_url()))?;
    let sid = res
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .find_map(|h| {
            h.strip_prefix("SID=")
                .map(|v| v.split(';').next().unwrap_or("").to_owned())
        });
    let text = res.text().await.unwrap_or_default();
    if text.trim().eq_ignore_ascii_case("fails.") {
        return Err("the download client refused the username or password".into());
    }
    Ok(sid)
}

/// Checks that the indexer answers (with a harmless search).
pub async fn test_indexer(ix: &Indexer) -> Result<usize, String> {
    if !ix.main_ready() {
        return Err("set the indexer's kind, URL and API key".into());
    }
    let cat = category(true).to_string();
    search_main(ix, "big buck bunny", &[&cat])
        .await
        .map(|v| v.len())
}

/// Checks that the download client answers and accepts the login, without adding anything.
pub async fn test_client(cl: &Client) -> Result<String, String> {
    if !cl.ready() {
        return Err("set the download client's kind and URL".into());
    }
    let c = http()?;
    let base = cl.url.trim_end_matches('/');
    match cl.kind.as_str() {
        "schrodrive" => {
            let res = c
                .get(format!("{base}/api/status"))
                .send()
                .await
                .map_err(|e| format!("SchroDrive unreachable: {}", e.without_url()))?;
            if res.status().is_success() {
                Ok("SchroDrive answered".into())
            } else {
                Err(format!("SchroDrive answered {}", res.status()))
            }
        }
        _ => {
            let sid = qbit_login(&c, base, cl).await?;
            let mut req = c.get(format!("{base}/api/v2/app/version"));
            if let Some(sid) = &sid {
                req = req.header(reqwest::header::COOKIE, format!("SID={sid}"));
            }
            let res = req
                .send()
                .await
                .map_err(|e| format!("download client unreachable: {}", e.without_url()))?;
            let st = res.status();
            let v = res.text().await.unwrap_or_default();
            if st.is_success() {
                Ok(format!(
                    "version {}",
                    v.trim().chars().take(40).collect::<String>()
                ))
            } else {
                Err(format!("download client answered {st}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SchroDrive hands its one `categories` parameter to Prowlarr, which refuses "7020,7000":
    /// a search in several categories must ask once per category (here a stand-in answers 500 to
    /// a comma list, as SchroDrive did, and one release per single category).
    #[tokio::test]
    async fn several_categories_are_asked_one_at_a_time_from_schrodrive() {
        use axum::extract::Query;
        use std::collections::HashMap;
        async fn search(
            Query(q): Query<HashMap<String, String>>,
        ) -> (axum::http::StatusCode, String) {
            let cat = q.get("categories").cloned().unwrap_or_default();
            if cat.contains(',') {
                return (
                    axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                    r#"{"ok":false,"results":[]}"#.into(),
                );
            }
            let r = json!({"results": [{"title": format!("Atomic Habits {cat}"), "size": 1, "seeders": 5,
                "magnetUrl": format!("magnet:?xt=urn:btih:{cat}")}]});
            (axum::http::StatusCode::OK, r.to_string())
        }
        let app = axum::Router::new().route("/api/search", axum::routing::get(search));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let ix = Indexer {
            kind: "schrodrive".into(),
            url: format!("http://{addr}"),
            api_key: String::new(),
            ..Default::default()
        };
        let got = search_in(&ix, "James Clear Atomic Habits", "7020,7000")
            .await
            .unwrap();
        let titles: Vec<&str> = got.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["Atomic Habits 7020", "Atomic Habits 7000"]);
        let one = search_in(&ix, "Atomic Habits", "3030").await.unwrap();
        assert_eq!(one.len(), 1);
    }

    #[test]
    fn reads_every_indexer_shape() {
        let schro = json!({"title": "Dune 2021 1080p", "size": 9000000000u64, "seeders": 12, "magnetUrl": "magnet:?xt=urn:btih:abc", "indexer": "1337x"});
        let r = release_from(&schro).unwrap();
        assert_eq!(
            (
                r.title.as_str(),
                r.size,
                r.seeders,
                r.magnet.as_deref(),
                r.indexer.as_deref()
            ),
            (
                "Dune 2021 1080p",
                9_000_000_000,
                12,
                Some("magnet:?xt=urn:btih:abc"),
                Some("1337x")
            )
        );
        let prowlarr = json!({"title": "Dune 2021 720p", "size": 4.0e9, "seeders": 3, "infoHash": "0123456789abcdef0123456789abcdef01234567", "downloadUrl": "http://prowlarr/dl/1"});
        let r = release_from(&prowlarr).unwrap();
        assert!(r.magnet.unwrap().starts_with("magnet:?xt=urn:btih:0123"));
        assert_eq!(r.link.as_deref(), Some("http://prowlarr/dl/1"));
        let jackett = json!({"Title": "Dune 2021 2160p", "Size": 20, "Seeders": 1, "MagnetUri": null, "Link": "http://jackett/dl", "Tracker": "RARBG"});
        let r = release_from(&jackett).unwrap();
        assert_eq!(
            (r.magnet, r.link.as_deref(), r.indexer.as_deref()),
            (None, Some("http://jackett/dl"), Some("RARBG"))
        );
        assert!(release_from(&json!({"size": 1})).is_none());
    }

    #[test]
    fn readiness() {
        assert!(Indexer {
            kind: "schrodrive".into(),
            url: "http://s".into(),
            ..Default::default()
        }
        .ready());
        assert!(!Indexer {
            kind: "prowlarr".into(),
            url: "http://p".into(),
            ..Default::default()
        }
        .ready());
        assert!(Indexer {
            kind: "prowlarr".into(),
            url: "http://p".into(),
            api_key: "k".into(),
            ..Default::default()
        }
        .ready());
        assert!(!Client {
            kind: "transmission".into(),
            url: "http://t".into(),
            ..Default::default()
        }
        .ready());
        assert!(Client {
            kind: "qbittorrent".into(),
            url: "http://q".into(),
            ..Default::default()
        }
        .ready());
    }
}
