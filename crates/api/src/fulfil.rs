//! Native request fulfilment, with no Seerr, Radarr or Sonarr: search an indexer (SchroDrive,
//! Prowlarr or Jackett), pick a release (`releases`), and hand it to a download client
//! (SchroDrive or anything that speaks the qBittorrent API: qBittorrent, rdt-client, Decypharr,
//! SchroDrive's own bridge). The files then arrive through the library's sources as usual.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::releases::{magnet_from_hash, query, Release, Want};
use crate::trackers::{self, Tracker};

trait Sign {
    fn sign(self, base: &str) -> Self;
}
impl Sign for reqwest::RequestBuilder {
    /// With SchroDrive's API key, when it has one.
    fn sign(self, base: &str) -> Self {
        crate::torrents::signed(self, base)
    }
}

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
    /// SchroDrive also downloads, so it can be given the results only it can fetch.
    #[serde(skip)]
    pub same_client: bool,
    /// Leave out what can only be downloaded to our own disk (private trackers).
    #[serde(skip)]
    pub debrid_only: bool,
}

/// What is wanted, for the trackers and scrapers that can look it up instead of reading a name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ids {
    pub imdb: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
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
    /// Whether SchroDrive downloads to its own disk what debrid can't get (`None`: it may).
    pub fallback: Option<bool>,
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

/// A result of one of SchroDrive's own indexers, which only SchroDrive can download.
const SCHRODRIVE_LINK: &str = "indexer:";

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
    let link = s(v, &["downloadUrl", "Link", "link"])
        .filter(|l| l.starts_with("http") || l.starts_with(SCHRODRIVE_LINK));
    let private = v.get("private").and_then(Value::as_bool) == Some(true);
    Some(Release {
        last: private,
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

/// Searches for what a request wants. With an IMDb number SchroDrive also asks Torrentio and its
/// other scrapers, which don't depend on the indexers.
pub async fn search_for(
    ix: &Indexer,
    want: &Want,
    imdb: Option<&str>,
) -> Result<Vec<Release>, String> {
    let (movie, season, episode) = match want {
        Want::Movie { .. } => (true, None, None),
        Want::Season { season, .. } => (false, Some(*season), None),
        Want::Episode {
            season, episode, ..
        } => (false, Some(*season), Some(*episode)),
        // Known by its date only, which can't be looked up
        Want::Dated { .. } => return search(ix, &query(want), false).await,
    };
    let ids = Ids {
        imdb: imdb.map(str::to_owned),
        season,
        episode,
    };
    search_with(ix, &query(want), &category(movie).to_string(), &ids).await
}

/// Searches the indexer in Newznab categories (`"3040,3000"`: lossless audio, then any audio).
///
/// Several categories go as one parameter each: Prowlarr and Jackett read a repeated parameter,
/// and refuse "3040,3000" in one (Prowlarr answers 400). SchroDrive passes its one `categories`
/// parameter straight to Prowlarr, so it is searched once per category and the answers merged.
/// That was why no music, audiobook or e-book request ever found a release.
pub async fn search_in(ix: &Indexer, q: &str, cat: &str) -> Result<Vec<Release>, String> {
    search_with(ix, q, cat, &Ids::default()).await
}

async fn search_with(ix: &Indexer, q: &str, cat: &str, ids: &Ids) -> Result<Vec<Release>, String> {
    let cats: Vec<&str> = cat
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect();
    let main = async {
        if ix.main_ready() {
            let found = search_main(ix, q, &cats, ids).await;
            let mut health = crate::searchhealth::health();
            match found {
                Ok(f) => {
                    health.found(q, f.releases.len(), f.problems);
                    Ok(f.releases)
                }
                Err(e) => {
                    health.failed(&e);
                    Err(e)
                }
            }
        } else {
            Ok(vec![])
        }
    };
    let (main, private) = tokio::join!(main, trackers::search_all(&ix.trackers, q, &cats));
    let private = if ix.debrid_only { vec![] } else { private };
    match main {
        Ok(mut rs) => {
            rs.extend(private);
            rs.retain(|r| !(ix.debrid_only && r.last));
            Ok(rs)
        }
        Err(e) if private.is_empty() => Err(e),
        Err(e) => {
            tracing::warn!("indexer: {e}; using the private trackers' results");
            Ok(private)
        }
    }
}

/// What an indexer found, and what it says is wrong with it.
#[derive(Default)]
struct Answer {
    releases: Vec<Release>,
    problems: Vec<String>,
}

async fn search_main(ix: &Indexer, q: &str, cats: &[&str], ids: &Ids) -> Result<Answer, String> {
    if ix.kind == "schrodrive" && cats.len() > 1 {
        let mut all = Answer::default();
        let mut last_err = None;
        for c in cats {
            match search_one(ix, q, &[c], ids).await {
                Ok(a) => {
                    all.problems = a.problems;
                    for r in a.releases {
                        if !all
                            .releases
                            .iter()
                            .any(|a| a.title == r.title && a.magnet == r.magnet && a.link == r.link)
                        {
                            all.releases.push(r);
                        }
                    }
                }
                Err(e) => last_err = Some(e),
            }
        }
        return match (all.releases.is_empty(), last_err) {
            (true, Some(e)) => Err(e),
            _ => Ok(all),
        };
    }
    search_one(ix, q, cats, ids).await
}

async fn search_one(ix: &Indexer, q: &str, cats: &[&str], ids: &Ids) -> Result<Answer, String> {
    let (season, episode) = (
        ids.season.map(|n| n.to_string()),
        ids.episode.map(|n| n.to_string()),
    );
    let c = http()?;
    let base = ix.url.trim_end_matches('/');
    let mut params: Vec<(&str, &str)> = vec![];
    let req = match ix.kind.as_str() {
        "schrodrive" => {
            params.push(("q", q));
            params.extend(cats.iter().map(|c| ("categories", *c)));
            // Older versions ignore these
            params.extend(
                [
                    ("imdbId", &ids.imdb),
                    ("season", &season),
                    ("episode", &episode),
                ]
                .into_iter()
                .filter_map(|(k, v)| Some((k, v.as_deref()?))),
            );
            c.get(format!("{base}/api/search"))
                .sign(base)
                .query(&params)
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
    let releases = list
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(release_from)
                .filter(|r| {
                    ix.same_client
                        || r.magnet.is_some()
                        || !r
                            .link
                            .as_deref()
                            .is_some_and(|l| l.starts_with(SCHRODRIVE_LINK))
                })
                .collect()
        })
        .unwrap_or_default();
    let problems = body
        .get("problems")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .take(5)
                .map(|p| p.chars().take(300).collect())
                .collect()
        })
        .unwrap_or_default();
    Ok(Answer { releases, problems })
}

/// How many people really seed these releases, asked of public trackers by SchroDrive 0.23 with
/// CHECK_SEEDERS=true. `None` for one it can't tell; an error when it doesn't offer it. Releases
/// from private trackers are never asked about.
pub async fn real_seeders(ix: &Indexer, rs: &[&Release]) -> Result<Vec<Option<u32>>, String> {
    use std::sync::Mutex;
    use std::time::Instant;
    /// Where it isn't offered, and when that was found out.
    static WITHOUT: Mutex<Option<(String, Instant)>> = Mutex::new(None);
    let base = ix.url.trim_end_matches('/').to_owned();
    let without = || {
        WITHOUT
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|(b, at)| *b == base && at.elapsed() < Duration::from_secs(600))
    };
    if ix.kind != "schrodrive" || !ix.main_ready() || without() {
        return Err("needs SchroDrive 0.23 with CHECK_SEEDERS=true".into());
    }
    let mut out = vec![None; rs.len()];
    let (at, links): (Vec<usize>, Vec<&str>) = rs
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.last && r.tracker.is_none())
        .filter_map(|(i, r)| Some((i, r.magnet.as_deref().or(r.link.as_deref())?)))
        .take(40)
        .unzip();
    if links.is_empty() {
        return Ok(out);
    }
    let res = http()?
        .post(format!("{base}/api/seeders"))
        .sign(&base)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(json!({ "links": links }).to_string())
        .send()
        .await
        .map_err(|e| format!("SchroDrive unreachable: {}", e.without_url()))?;
    if res.status().as_u16() == 404 {
        *WITHOUT.lock().unwrap() = Some((base.clone(), Instant::now()));
        return Err("needs SchroDrive 0.23 with CHECK_SEEDERS=true".into());
    }
    let v: Value =
        serde_json::from_slice(&res.bytes().await.unwrap_or_default()).unwrap_or_default();
    let counts = v["seeders"]
        .as_array()
        .filter(|c| c.len() == links.len())
        .ok_or("SchroDrive couldn't check the seeders")?;
    for (i, n) in at.into_iter().zip(counts) {
        out[i] = n.as_u64().map(|n| n as u32);
    }
    Ok(out)
}

/// Puts real seeder counts on the releases that would be picked, best first, until the best one
/// has somebody seeding it: at most three rounds of eight. Without the check nothing changes.
pub async fn verify(
    ix: &Indexer,
    rs: &mut [Release],
    top: impl Fn(&[Release], usize) -> Vec<usize>,
) {
    for _ in 0..3 {
        let best = top(rs, 8);
        match best.first() {
            None => return,
            Some(&b) if rs[b].checked && rs[b].seeders > 0 => return,
            _ => {}
        }
        let ask: Vec<usize> = best.into_iter().filter(|i| !rs[*i].checked).collect();
        if ask.is_empty() {
            return;
        }
        let refs: Vec<&Release> = ask.iter().map(|i| &rs[*i]).collect();
        let Ok(counts) = real_seeders(ix, &refs).await else {
            return;
        };
        for (i, n) in ask.into_iter().zip(counts) {
            rs[i].checked = true;
            if let Some(n) = n {
                rs[i].seeders = n;
            }
        }
    }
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
    let debrid_only = cl.kind == "schrodrive" && cl.fallback == Some(false);
    if debrid_only {
        if r.last || r.tracker.is_some() {
            return Err("It is from a private tracker, so it can only be downloaded to your own disk, and debrid only was chosen".into());
        }
        // An older SchroDrive would ignore the choice and use the disk after all
        let res = c
            .get(format!("{base}/api/status"))
            .sign(base)
            .send()
            .await
            .map_err(|e| format!("SchroDrive unreachable: {}", e.without_url()))?;
        let v: Value =
            serde_json::from_slice(&res.bytes().await.unwrap_or_default()).unwrap_or_default();
        if !v["features"]
            .as_array()
            .is_some_and(|f| f.iter().any(|x| x == "add-fallback"))
        {
            return Err("Debrid only needs SchroDrive 0.20 or newer".into());
        }
    }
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
            // It gets the torrent itself when the indexer gave only a link
            let magnet = r
                .magnet
                .as_deref()
                .or(r.link.as_deref())
                .ok_or("no magnet or link")?;
            let res = c
                .post(format!("{base}/api/add"))
                .sign(base)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body({
                    let mut b = json!({ "magnet": magnet, "name": r.title });
                    if let Some(cat) = category {
                        b["category"] = json!(cat);
                    }
                    if debrid_only {
                        b["fallback"] = json!(false);
                    }
                    b.to_string()
                })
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
                .sign(base)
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
                .sign(base)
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
    search_main(ix, "big buck bunny", &[&cat], &Ids::default())
        .await
        .map(|a| a.releases.len())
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
                .sign(base)
                .send()
                .await
                .map_err(|e| format!("SchroDrive unreachable: {}", e.without_url()))?;
            if res.status().as_u16() == 401 {
                Err(crate::torrents::NEEDS_KEY.into())
            } else if res.status().is_success() {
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

    /// SchroDrive is told what is wanted, so it can ask Torrentio, and its results that have only
    /// a link of its own are kept and handed back to it.
    #[tokio::test]
    async fn schrodrive_looks_titles_up_and_gets_its_own_links_back() {
        use axum::extract::RawQuery;
        use std::sync::{Arc, Mutex};
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let (a, b) = (seen.clone(), seen.clone());
        let app = axum::Router::new()
            .route(
                "/api/search",
                axum::routing::get(move |RawQuery(q): RawQuery| async move {
                    a.lock().unwrap().push(q.unwrap_or_default());
                    json!({"ok": true, "problems": ["1337x has no address here"], "results": [
                        {"title": "Dark S01E02 1080p WEB", "size": 2000000000u64, "seeders": 5, "downloadUrl": "indexer:ab:Zm9v:1:60", "private": true},
                        {"title": "Dark S01E02 720p WEB", "size": 1000000000u64, "seeders": 9, "magnetUrl": "http://prowlarr/1/download", "infoHash": "aa"},
                    ]})
                    .to_string()
                }),
            )
            .route(
                "/api/add",
                axum::routing::post(move |body: String| async move {
                    b.lock().unwrap().push(body);
                    r#"{"ok":true}"#
                }),
            );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let mut ix = Indexer {
            kind: "schrodrive".into(),
            url: url.clone(),
            same_client: true,
            ..Default::default()
        };
        let want = Want::Episode {
            title: "Dark".into(),
            alt: vec![],
            season: 1,
            episode: 2,
        };
        let rs = search_for(&ix, &want, Some("tt5753856")).await.unwrap();
        assert_eq!(
            seen.lock().unwrap()[0],
            "q=dark+S01E02&categories=5000&imdbId=tt5753856&season=1&episode=2"
        );
        assert_eq!(rs.len(), 2);
        assert_eq!(rs[0].link.as_deref(), Some("indexer:ab:Zm9v:1:60"));
        // A private tracker's release costs ratio, so it waits until nothing else fits
        assert!(rs[0].last && !rs[1].last);

        let cl = Client {
            kind: "schrodrive".into(),
            url,
            ..Default::default()
        };
        send(&cl, &rs[0]).await.unwrap();
        assert!(seen.lock().unwrap()[1].contains("indexer:ab:Zm9v:1:60"));

        // Another download client can't do anything with SchroDrive's own links
        ix.same_client = false;
        assert_eq!(search_for(&ix, &want, None).await.unwrap().len(), 1);
        assert_eq!(
            seen.lock().unwrap()[2],
            "q=dark+S01E02&categories=5000&season=1&episode=2"
        );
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
