//! The health canary: every 15 minutes (the admin Health page sets this) it proves the basics
//! work, the way a viewer would meet them. It signs in as its own hidden account and calls this
//! server's own API over loopback, so a probe goes through the same routes, auth, session setup,
//! `/stream` and HLS code a client uses:
//!
//! 1. start a random movie and an episode (first media bytes, then a seek to 40 %),
//! 2. the direct-play read pattern (head, the last 3 MB, then on),
//! 3. one channel of every live TV tuner that has channels,
//! 4. search and the home and admin pages,
//! 5. a look at each source's health and the host's IO pressure and free disk.
//!
//! Sources are never hammered: a run makes at most [`BUDGET`] requests to them, and a file on a
//! source that pushed back lately (`Source::recently_busy`), or that someone is watching
//! something from, is skipped; a test play stops the moment someone starts. The run is stored with
//! `tachyon_api::canary::record`; the Health page reads it back.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tachyon_api::admin::{setting, CanaryError};
use tachyon_api::auth::Tokens;
use tachyon_api::canary::{self, Probe, Status, CANARY_CLIENT, CANARY_USER};
use tachyon_catalog::Catalog;
use tachyon_source::Source;

use crate::admin_hooks::Tasks;

/// Whether someone is watching: a test play would take a remote source's speed from them.
pub struct Watched {
    /// Someone plays from this (remote) source, by its name.
    pub source: Box<dyn Fn(&str) -> bool + Send + Sync>,
    /// Someone has a film or episode from any remote source playing. Goes by people's sessions
    /// only, so the canary's own built-in channel isn't taken for one.
    pub playing: Box<dyn Fn() -> bool + Send + Sync>,
}

/// Requests a run may send to sources (one per media read it issues).
const BUDGET: u32 = 12;
const HEAD_BYTES: u64 = 256 * 1024;
const TAIL_BYTES: u64 = 3 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const LIVE_WAIT: Duration = Duration::from_secs(20);
/// How long a built-in channel may show its starting slate before the programme counts as failed.
const PROGRAMME_WAIT: Duration = Duration::from_secs(120);

/// Files the canary's own test plays are reading right now (as routed `(source, path)`), so
/// the stream handler can tell its transcoder's reads from a person's.
#[derive(Default)]
pub struct Files(std::sync::Mutex<HashMap<(String, String), usize>>);

fn file_key(source: &str, path: &str) -> (String, String) {
    (source.to_owned(), path.trim_start_matches('/').to_owned())
}

impl Files {
    pub fn add(&self, source: &str, path: &str) {
        *self
            .0
            .lock()
            .unwrap()
            .entry(file_key(source, path))
            .or_default() += 1;
    }

    pub fn remove(&self, source: &str, path: &str) {
        let mut m = self.0.lock().unwrap();
        let k = file_key(source, path);
        if let Some(n) = m.get_mut(&k) {
            *n -= 1;
            if *n == 0 {
                m.remove(&k);
            }
        }
    }

    pub fn contains(&self, source: &str, path: &str) -> bool {
        self.0.lock().unwrap().contains_key(&file_key(source, path))
    }

    /// Marks a file as read by the canary until the returned guard is dropped, so the mark goes
    /// away even when a check is cut short (a timeout or shutdown drops it mid-way).
    pub fn mark<'a>(&'a self, source: &str, path: &str) -> Marked<'a> {
        self.add(source, path);
        Marked(self, source.to_owned(), path.to_owned())
    }
}

/// See [`Files::mark`].
pub struct Marked<'a>(&'a Files, String, String);

impl Drop for Marked<'_> {
    fn drop(&mut self) {
        self.0.remove(&self.1, &self.2);
    }
}

pub struct Canary {
    files: Arc<Files>,
    playback: Option<Arc<tachyon_playback::PlaybackService>>,
    catalog: Catalog,
    tokens: Tokens,
    port: u16,
    sources: HashMap<String, Arc<Source>>,
    data_dir: PathBuf,
    tasks: Arc<Tasks>,
    watched: Watched,
    http: reqwest::Client,
    running: AtomicBool,
    /// Picks the next channel and title (a counter, so runs rotate).
    rotation: AtomicU64,
    /// The health check's own sign-in tokens (user, profile) -> (token, expires), reused across runs
    /// so each run doesn't start new sessions.
    session_tokens: std::sync::Mutex<HashMap<(i64, i64), (String, i64)>>,
}

/// What one run carries from probe to probe.
struct Run {
    budget: u32,
    titles: Vec<i64>,
    /// A direct-play stream seen in this run: (source, url, size), for the read-pattern probe.
    direct: Option<(String, String, u64)>,
    skip_titles: Vec<i64>,
}

struct Fetched {
    ms: u64,
    bytes: u64,
    total: Option<u64>,
    body: Vec<u8>,
}

/// A desktop Chrome's capabilities, as the web app sends them.
fn chrome_profile() -> Value {
    json!({
        "containers": ["mp4", "webm"],
        "videoCodecs": ["h264", "vp9", "av1"],
        "audioCodecs": ["aac", "opus", "mp3", "flac"],
        "maxHeight": 2160,
        "hdr": false,
        "subtitles": ["vtt"],
        "hls": true
    })
}

const CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

/// The non-comment lines of an HLS playlist, in order.
fn playlist_uris(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// `uri` as an absolute URL, relative to the playlist it was read from.
fn resolve(base: &str, uri: &str) -> Result<String, String> {
    let b = reqwest::Url::parse(base).map_err(|e| e.to_string())?;
    b.join(uri)
        .map(|u| u.to_string())
        .map_err(|e| e.to_string())
}

/// The total size from a `Content-Range: bytes 0-99/1234` value.
fn range_total(v: &str) -> Option<u64> {
    v.rsplit('/').next()?.trim().parse().ok()
}

/// "avg60" of the `some` line of `/proc/pressure/io`.
fn io_pressure_avg60(s: &str) -> Option<f64> {
    let line = s.lines().find(|l| l.starts_with("some"))?;
    line.split_whitespace()
        .find_map(|f| f.strip_prefix("avg60="))?
        .parse()
        .ok()
}

/// The server's answer to a play request for a title that is gone (`title_missing`).
fn is_title_missing(err: &str) -> bool {
    err.starts_with("HTTP 404") && err.contains("isn't in the library any more")
}

fn snippet(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    let v: Option<Value> = serde_json::from_str(&s).ok();
    // The viewer's words, then the technical reason the server adds to them.
    let msg = v
        .and_then(|v| {
            v.get("error").and_then(|e| {
                e.as_str().map(str::to_owned).or_else(|| {
                    let m = e.get("message").and_then(Value::as_str)?;
                    Some(match e.pointer("/data/reason").and_then(Value::as_str) {
                        Some(r) if !r.is_empty() => format!("{m} ({r})"),
                        _ => m.to_owned(),
                    })
                })
            })
        })
        .unwrap_or_else(|| s.trim().to_owned());
    msg.chars().take(200).collect()
}

/// Does `work`, unless `someone` is or starts watching: then it is dropped where it is, and the
/// answer is None.
async fn unless<T>(
    someone: impl Fn() -> bool,
    work: impl std::future::Future<Output = T>,
) -> Option<T> {
    let someone = async {
        while !someone() {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };
    tokio::select! {
        biased;
        _ = someone => None,
        r = work => Some(r),
    }
}

impl Canary {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        files: Arc<Files>,
        playback: Option<Arc<tachyon_playback::PlaybackService>>,
        catalog: Catalog,
        tokens: Tokens,
        port: u16,
        sources: HashMap<String, Arc<Source>>,
        data_dir: PathBuf,
        tasks: Arc<Tasks>,
        watched: Watched,
    ) -> Arc<Self> {
        tasks.register("canary", "Health canary", "Plays a movie and an episode, tunes every live TV tuner and times the main pages, so problems show up before your viewers see them. Results are on the Health page.", "interval", Some(Duration::from_secs(15 * 60)), true);
        let http = reqwest::Client::builder()
            .user_agent(CHROME_UA)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("http client");
        Arc::new(Self {
            files,
            playback,
            catalog,
            tokens,
            port,
            sources,
            data_dir,
            tasks,
            watched,
            http,
            running: AtomicBool::new(false),
            rotation: AtomicU64::new(rand::random::<u16>() as u64),
            session_tokens: Default::default(),
        })
    }

    /// Checks every half minute whether a run is due (by the last stored run, so a restart does
    /// not reset the clock). The switch and the interval are read each time: changes apply at once.
    pub fn spawn(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(90)).await;
            loop {
                let enabled = setting(&me.catalog, canary::ENABLED)
                    .await
                    .as_bool()
                    .unwrap_or(true);
                let every = setting(&me.catalog, canary::INTERVAL_MINUTES)
                    .await
                    .as_u64()
                    .unwrap_or(15)
                    .clamp(1, 1440);
                if enabled {
                    let last = canary::latest_run(me.catalog.pool())
                        .await
                        .ok()
                        .flatten()
                        .map(|r| r.at);
                    let due = last.is_none_or(|at| {
                        chrono::Utc::now().signed_duration_since(at)
                            >= chrono::Duration::minutes(every as i64)
                    });
                    if due {
                        if let Err(e) = me.run_once().await {
                            if e != CanaryError::Busy {
                                tracing::warn!("health canary: {e:?}");
                            }
                        }
                    }
                }
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// One run, stored when it finishes.
    pub async fn run_once(&self) -> Result<(), CanaryError> {
        if self
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(CanaryError::Busy);
        }
        self.tasks.start("canary");
        let r = self.run_inner().await;
        self.running.store(false, Ordering::SeqCst);
        match &r {
            Ok(summary) => self.tasks.finish("canary", summary.clone()),
            Err(e) => self.tasks.finish("canary", format!("failed: {e:?}")),
        }
        r.map(|_| ())
    }

    async fn run_inner(&self) -> Result<String, CanaryError> {
        let started = Instant::now();
        let pool = self.catalog.pool();
        let (user, profile) = self.canary_account().await.map_err(CanaryError::Failed)?;
        let token = self
            .token_for(user, profile)
            .await
            .map_err(CanaryError::Failed)?;
        let mut run = Run {
            budget: BUDGET,
            titles: vec![],
            direct: None,
            skip_titles: canary::recent_titles(pool, 8).await,
        };
        let step = self.rotation.fetch_add(1, Ordering::Relaxed) as usize;
        let mut probes: Vec<Probe> = Vec::new();

        probes.extend(self.play_probe("movie", "Movie", &token, &mut run).await);
        probes.extend(
            self.play_probe("episode", "Episode", &token, &mut run)
                .await,
        );
        probes.push(self.direct_pattern(&mut run).await);
        let admin = self.admin_token().await;
        probes.extend(self.live_probes(&token, admin.as_deref(), step).await);
        probes.push(
            self.timed_get("search", "Search", "/api/v1/search?q=the", &token)
                .await,
        );
        probes.push(
            self.timed_get("home", "Home page", "/api/v1/home", &token)
                .await,
        );
        match admin {
            Some(t) => probes.push(
                self.timed_get("admin", "Admin dashboard", "/api/v1/admin/dashboard", &t)
                    .await,
            ),
            None => probes.push(Probe::skipped(
                "admin",
                "Admin dashboard",
                "no admin account to sign in as",
            )),
        }

        let ok = canary::run_ok(&probes);
        let failed = probes.iter().filter(|p| p.status == Status::Fail).count();
        let skipped = probes
            .iter()
            .filter(|p| p.status == Status::Skipped)
            .count();
        // What failed goes on the admin's Playback errors page too (a play the server itself
        // refused is already there from the play route).
        for p in probes.iter().filter(|p| p.status == Status::Fail) {
            let err = p.error.clone().unwrap_or_default();
            if err.contains("could not start") || err.contains("could not tune") {
                continue;
            }
            let (subject, text) = match err.split_once(": ") {
                Some((a, b)) if a.len() <= 80 => (a.to_owned(), b.to_owned()),
                _ => (p.name.clone(), err.clone()),
            };
            tachyon_api::playback_errors::record(
                pool,
                "health",
                None,
                &subject,
                CANARY_CLIENT,
                "health_check",
                &text,
            )
            .await;
        }
        let results = json!({ "probes": probes, "sources": self.source_stats(), "host": self.host_stats(), "titles": run.titles });
        canary::record(pool, started.elapsed().as_millis() as u64, ok, &results)
            .await
            .map_err(|e| CanaryError::Failed(e.message))?;
        // The canary's sessions are not viewing: keep them out of Activity.
        let _ = sqlx::query("DELETE FROM play_history WHERE client = $1")
            .bind(CANARY_CLIENT)
            .execute(pool)
            .await;
        let _ = sqlx::query("DELETE FROM watch_state WHERE profile_id = $1")
            .bind(profile)
            .execute(pool)
            .await;
        Ok(format!(
            "{} probes, {failed} failed, {skipped} skipped",
            probes.len()
        ))
    }

    // ---- accounts -----------------------------------------------------------------------

    /// The canary's own (non-admin) user and profile; made on first use. It cannot sign in.
    async fn canary_account(&self) -> Result<(i64, i64), String> {
        let pool = self.catalog.pool();
        let found: Option<(i64, i64)> = sqlx::query_as("SELECT u.id, p.id FROM users u JOIN profiles p ON p.user_id = u.id WHERE u.name = $1 ORDER BY p.id LIMIT 1")
            .bind(CANARY_USER)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
        if let Some(f) = found {
            return Ok(f);
        }
        let uid: i64 = sqlx::query_scalar("INSERT INTO users (name, password_hash) VALUES ($1, '!') ON CONFLICT (name) DO UPDATE SET name = EXCLUDED.name RETURNING id")
            .bind(CANARY_USER)
            .fetch_one(pool)
            .await
            .map_err(|e| e.to_string())?;
        let pid: i64 = sqlx::query_scalar("INSERT INTO profiles (user_id, name) VALUES ($1, 'canary') ON CONFLICT (user_id, name) DO UPDATE SET name = EXCLUDED.name RETURNING id")
            .bind(uid)
            .fetch_one(pool)
            .await
            .map_err(|e| e.to_string())?;
        Ok((uid, pid))
    }

    /// A token of the first admin, for the admin page timing (read only).
    async fn admin_token(&self) -> Option<String> {
        let row: Option<(i64, i64)> = sqlx::query_as("SELECT u.id, p.id FROM users u JOIN profiles p ON p.user_id = u.id WHERE u.permissions ->> 'admin' = 'true' ORDER BY u.id, p.id LIMIT 1")
            .fetch_optional(self.catalog.pool())
            .await
            .ok()
            .flatten();
        let (u, p) = row?;
        self.token_for(u, p).await.ok()
    }

    /// A token of a health-check session of (user, profile), kept until a day before it ends.
    async fn token_for(&self, user: i64, profile: i64) -> Result<String, String> {
        let now = chrono::Utc::now().timestamp();
        let cached = self
            .session_tokens
            .lock()
            .unwrap()
            .get(&(user, profile))
            .cloned();
        if let Some((t, exp)) = cached {
            // still live: not signed out (an admin's "sign out everywhere" ends it too)
            if exp > now + 86_400 && self.tokens.verify_live(&t, now).await.is_some() {
                return Ok(t);
            }
        }
        let t = tachyon_api::accounts::session_token(
            &self.tokens,
            user,
            profile,
            tachyon_api::accounts::SessionKind::Service,
            "Tachyon health check",
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
        let exp = self
            .tokens
            .verify(&t, now)
            .map(|c| c.expires)
            .unwrap_or(now);
        self.session_tokens
            .lock()
            .unwrap()
            .insert((user, profile), (t.clone(), exp));
        Ok(t)
    }

    // ---- http ---------------------------------------------------------------------------

    fn url(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") {
            path.to_owned()
        } else {
            format!("http://127.0.0.1:{}{path}", self.port)
        }
    }

    /// Gets `path` (optionally one byte range). Reads the body up to `want` bytes (all of it when
    /// `None`); `keep` returns the body (playlists), otherwise it is only counted.
    async fn fetch(
        &self,
        path: &str,
        token: &str,
        range: Option<(u64, u64)>,
        want: Option<u64>,
        keep: bool,
    ) -> Result<Fetched, String> {
        let t0 = Instant::now();
        let mut req = self
            .http
            .get(self.url(path))
            .header("x-tachyon-client", CANARY_CLIENT);
        if !token.is_empty() {
            req = req.bearer_auth(token);
        }
        if let Some((a, b)) = range {
            req = req.header("range", format!("bytes={a}-{b}"));
        }
        let mut res = req.send().await.map_err(|e| {
            if e.is_timeout() {
                format!("no answer within {} s", REQUEST_TIMEOUT.as_secs())
            } else {
                e.to_string()
            }
        })?;
        let status = res.status();
        let total = res
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .and_then(range_total);
        if !status.is_success() {
            let body = res.bytes().await.unwrap_or_default();
            return Err(format!("HTTP {}: {}", status.as_u16(), snippet(&body)));
        }
        let (mut bytes, mut body) = (0u64, Vec::new());
        while let Some(chunk) = res
            .chunk()
            .await
            .map_err(|e| format!("read failed after {bytes} bytes: {e}"))?
        {
            bytes += chunk.len() as u64;
            if keep {
                body.extend_from_slice(&chunk);
            }
            if want.is_some_and(|w| bytes >= w) {
                break;
            }
        }
        if bytes == 0 {
            return Err("answered with no data".into());
        }
        Ok(Fetched {
            ms: t0.elapsed().as_millis() as u64,
            bytes,
            total,
            body,
        })
    }

    async fn post(&self, path: &str, token: &str, body: Value) -> Result<Value, String> {
        let res = self
            .http
            .post(self.url(path))
            .bearer_auth(token)
            .header("x-tachyon-client", CANARY_CLIENT)
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    format!("no answer within {} s", REQUEST_TIMEOUT.as_secs())
                } else {
                    e.to_string()
                }
            })?;
        let status = res.status();
        let bytes = res.bytes().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("HTTP {}: {}", status.as_u16(), snippet(&bytes)));
        }
        Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn timed_get(&self, id: &str, name: &str, path: &str, token: &str) -> Probe {
        match self.fetch(path, token, None, None, false).await {
            Ok(f) => Probe::timed(id, name, f.ms, None),
            Err(e) => Probe::failed(id, name, None, e),
        }
    }

    // ---- movie and episode -------------------------------------------------------------

    /// A random available file of `kind` (`movie` or `episode`): ones played before or added lately
    /// first. Skips titles played by the last runs and files on a source that pushed back.
    /// `Err` is the reason to skip.
    async fn pick(&self, kind: &str, run: &Run) -> Result<(i64, String, String, i64, i64), String> {
        let pool = self.catalog.pool();
        const COLS: &str = "SELECT t.id, t.name, s.name, f.size, f.id FROM titles t JOIN LATERAL (SELECT f.id, f.size, f.source_id FROM files f WHERE f.title_id = t.id AND f.state = 'available' AND NOT f.suppressed ORDER BY f.size DESC LIMIT 1) f ON true JOIN sources s ON s.id = f.source_id WHERE t.kind = $1 AND t.playable AND NOT t.lang_hidden AND NOT EXISTS (SELECT 1 FROM titles se JOIN titles sh ON sh.id = se.parent_id WHERE se.id = t.parent_id AND sh.lang_hidden)";
        let preferred = format!("{COLS} AND (t.added_at > now() - interval '30 days' OR t.id IN (SELECT title_id FROM play_history WHERE title_id IS NOT NULL AND client <> $2 AND started_at > now() - interval '60 days')) ORDER BY random() LIMIT 60");
        // Anywhere in the library: from a random id on, so the query stays cheap on a big catalog.
        let anywhere = format!("{COLS} AND t.id >= (random() * (SELECT coalesce(max(id), 1) FROM titles))::bigint AND $2 <> '' ORDER BY t.id LIMIT 60");
        let mut busy = None;
        for sql in [preferred, anywhere] {
            let rows: Vec<(i64, String, String, i64, i64)> = sqlx::query_as(&sql)
                .bind(kind)
                .bind(CANARY_CLIENT)
                .fetch_all(pool)
                .await
                .map_err(|e| e.to_string())?;
            let mut fresh: Vec<_> = rows
                .into_iter()
                .filter(|r| !run.skip_titles.contains(&r.0))
                .collect();
            if fresh.is_empty() {
                continue;
            }
            fresh.retain(|r| {
                let why = if self.sources.get(&r.2).is_some_and(|s| s.recently_busy()) {
                    "provider pushing back"
                } else if (self.watched.source)(&r.2) {
                    "someone is watching from it"
                } else {
                    return true;
                };
                busy = Some(format!("{why} ({})", r.2));
                false
            });
            if !fresh.is_empty() {
                let i = rand::random::<usize>() % fresh.len();
                return Ok(fresh.swap_remove(i));
            }
        }
        match busy {
            Some(why) => Err(format!("skipped: {why}")),
            None => Err(format!("no available {kind}s to play")),
        }
    }

    async fn unless_watched<T>(
        &self,
        source: &str,
        work: impl std::future::Future<Output = T>,
    ) -> Option<T> {
        unless(|| (self.watched.source)(source), work).await
    }

    /// Start and seek of one title. Always stops the session it opened.
    async fn play_probe(&self, kind: &str, label: &str, token: &str, run: &mut Run) -> Vec<Probe> {
        let (sid, kid) = (format!("{kind}_start"), format!("{kind}_seek"));
        let (sname, kname) = (format!("{label} start"), format!("{label} seek to 40%"));
        // A title that was merged or removed since the library was read (the server says
        // `title_missing`) says nothing about playback: take another, and don't count it.
        let mut gone = 0;
        let (tname, source, t0, play, _opening) = loop {
            let (title, tname, source, _size, file) = match self.pick(kind, run).await {
                Ok(p) => p,
                Err(why) => {
                    let why = if gone > 0 {
                        format!("skipped: {gone} picked titles were no longer in the library")
                    } else {
                        why
                    };
                    return vec![
                        Probe::skipped(&sid, &sname, &why),
                        Probe::skipped(&kid, &kname, &why),
                    ];
                }
            };
            if run.budget < 2 {
                let why = "skipped: this run's source request budget is used";
                return vec![
                    Probe::skipped(&sid, &sname, why),
                    Probe::skipped(&kid, &kname, why),
                ];
            }
            run.titles.push(title);
            // Pressing Play may read the file too (a first look at what is in it): not a viewer either.
            let path: Option<String> = sqlx::query_scalar("SELECT path FROM files WHERE id = $1")
                .bind(file)
                .fetch_optional(self.catalog.pool())
                .await
                .ok()
                .flatten();
            let opening = path.as_ref().map(|p| self.files.mark(&source, p));
            let t0 = Instant::now();
            let at = format!("/api/v1/titles/{title}/play");
            let start = self.post(
                &at,
                token,
                json!({ "profile": chrome_profile(), "fileId": file }),
            );
            let Some(started) = self.unless_watched(&source, start).await else {
                let why = format!("stopped: someone started watching from it ({source})");
                return vec![
                    Probe::skipped(&sid, &sname, &why),
                    Probe::skipped(&kid, &kname, &why),
                ];
            };
            match started {
                Ok(p) => break (tname, source, t0, p, opening),
                Err(e) if is_title_missing(&e) && gone < 3 => {
                    gone += 1;
                    run.skip_titles.push(title);
                    continue;
                }
                Err(e) if is_title_missing(&e) => {
                    let why = "skipped: the picked titles were no longer in the library";
                    return vec![
                        Probe::skipped(&sid, &sname, why),
                        Probe::skipped(&kid, &kname, why),
                    ];
                }
                Err(e) => {
                    return vec![
                        Probe::failed(
                            &sid,
                            &sname,
                            Some(t0.elapsed().as_millis() as u64),
                            format!("{tname}: could not start: {e}"),
                        ),
                        Probe::skipped(&kid, &kname, "start failed"),
                    ]
                }
            }
        };
        let gave_way = || {
            let why = format!("stopped: someone started watching from it ({source})");
            vec![
                Probe::skipped(&sid, &sname, &why),
                Probe::skipped(&kid, &kname, &why),
            ]
        };
        let session = play
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let method = play
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("direct")
            .to_owned();
        let url = play
            .get("hlsUrl")
            .and_then(Value::as_str)
            .filter(|_| method != "direct")
            .or_else(|| play.get("url").and_then(Value::as_str))
            .unwrap_or_default()
            .to_owned();
        // A transcoder reads the file for this session: say so, so it isn't taken for a viewer.
        let reading = self
            .playback
            .as_ref()
            .and_then(|pb| pb.session_file(&session));
        let _marked = reading.as_ref().map(|(s, p)| self.files.mark(s, p));
        let out = self
            .unless_watched(&source, async {
                if method == "direct" {
                    self.direct_start_seek(&source, &url, token, run, t0).await
                } else {
                    self.hls_start_seek(&url, token, run, t0).await
                }
            })
            .await;
        // A slow provider sets the floor for a cold start: say how slow, so a red row is read right.
        let floor = self
            .sources
            .get(&source)
            .and_then(|s| s.health().p50_ms)
            .filter(|ms| *ms >= 5000)
            .map(|ms| {
                format!(
                    "; {source} takes about {:.0} s to start sending",
                    ms as f64 / 1000.0
                )
            })
            .unwrap_or_default();
        let how = format!("{tname} on {source} ({method}){floor}");
        let probes = match out {
            None => gave_way(),
            Some(Ok((start_ms, seek_ms))) => vec![
                Probe::timed(&sid, &sname, start_ms, Some(how.clone())),
                Probe::timed(&kid, &kname, seek_ms, Some(how)),
            ],
            // The start worked (`Some`), the seek did not.
            Some(Err((Some(start_ms), e))) => vec![
                Probe::timed(&sid, &sname, start_ms, Some(how)),
                Probe::failed(&kid, &kname, None, format!("{tname}: {e}")),
            ],
            Some(Err((None, e))) => vec![
                Probe::failed(
                    &sid,
                    &sname,
                    Some(t0.elapsed().as_millis() as u64),
                    format!("{tname}: {e}"),
                ),
                Probe::skipped(&kid, &kname, "start failed"),
            ],
        };
        let _ = self
            .post(
                &format!("/api/v1/sessions/{session}/stop"),
                token,
                json!({ "positionMs": 0 }),
            )
            .await;
        probes
    }

    /// Direct play: the first 256 KB, then 256 KB at 40 %. Returns (ms from `t0` to the first
    /// bytes, seek ms). The error carries the start time when the start worked.
    async fn direct_start_seek(
        &self,
        source: &str,
        url: &str,
        token: &str,
        run: &mut Run,
        t0: Instant,
    ) -> Result<(u64, u64), (Option<u64>, String)> {
        run.budget = run.budget.saturating_sub(1);
        let head = self
            .fetch(
                url,
                token,
                Some((0, HEAD_BYTES - 1)),
                Some(HEAD_BYTES),
                false,
            )
            .await
            .map_err(|e| (None, e))?;
        let start = t0.elapsed().as_millis() as u64;
        let size = head.total.unwrap_or(head.bytes);
        if size > HEAD_BYTES {
            run.direct
                .get_or_insert((source.to_owned(), url.to_owned(), size));
        }
        run.budget = run.budget.saturating_sub(1);
        let at = (size as f64 * 0.4) as u64 / 4096 * 4096;
        let seek = self
            .fetch(
                url,
                token,
                Some((at, at + HEAD_BYTES - 1)),
                Some(HEAD_BYTES),
                false,
            )
            .await
            .map_err(|e| (Some(start), format!("seek to 40% failed: {e}")))?;
        Ok((start, seek.ms))
    }

    /// HLS: master and media playlist plus the first segment, then the segment at 40 %.
    async fn hls_start_seek(
        &self,
        url: &str,
        token: &str,
        run: &mut Run,
        t0: Instant,
    ) -> Result<(u64, u64), (Option<u64>, String)> {
        let (segments, _) = self.hls_segments(url, token).await.map_err(|e| (None, e))?;
        run.budget = run.budget.saturating_sub(1);
        self.fetch(&segments[0], token, None, None, false)
            .await
            .map_err(|e| (None, format!("first segment: {e}")))?;
        let start = t0.elapsed().as_millis() as u64;
        let at = ((segments.len() as f64 * 0.4) as usize).min(segments.len() - 1);
        run.budget = run.budget.saturating_sub(1);
        let seek = self
            .fetch(&segments[at], token, None, None, false)
            .await
            .map_err(|e| (Some(start), format!("segment at 40% failed: {e}")))?;
        Ok((start, seek.ms))
    }

    /// The media playlist's segment URLs (following a master playlist), and the playlist URL.
    async fn hls_segments(&self, url: &str, token: &str) -> Result<(Vec<String>, String), String> {
        let master = self
            .fetch(url, token, None, None, true)
            .await
            .map_err(|e| format!("playlist: {e}"))?;
        let text = String::from_utf8_lossy(&master.body).into_owned();
        let (media_url, media_text) = if text.contains("#EXT-X-STREAM-INF") {
            let variant = playlist_uris(&text)
                .into_iter()
                .next()
                .ok_or("master playlist lists no stream")?;
            let u = resolve(&self.url(url), &variant)?;
            let m = self
                .fetch(&u, token, None, None, true)
                .await
                .map_err(|e| format!("media playlist: {e}"))?;
            (u, String::from_utf8_lossy(&m.body).into_owned())
        } else {
            (self.url(url), text)
        };
        let segments: Vec<String> = playlist_uris(&media_text)
            .iter()
            .map(|s| resolve(&media_url, s))
            .collect::<Result<_, _>>()?;
        if segments.is_empty() {
            return Err("playlist has no segments".into());
        }
        Ok((segments, media_url))
    }

    // ---- direct-play read pattern ------------------------------------------------------

    /// What players do with a file in a container whose index is at the end: the head, the last
    /// 3 MB, then on from the head. Records the tail's latency.
    async fn direct_pattern(&self, run: &mut Run) -> Probe {
        let (id, name) = ("direct_pattern", "Direct play: tail read");
        let Some((source, url, size)) = run.direct.clone() else {
            return Probe::skipped(id, name, "no direct-playable file in this run");
        };
        let work = self.tail_then_on(run, &url, size);
        self.unless_watched(&source, work).await.unwrap_or_else(|| {
            let why = format!("stopped: someone is watching from it ({source})");
            Probe::skipped(id, name, &why)
        })
    }

    async fn tail_then_on(&self, run: &mut Run, url: &str, size: u64) -> Probe {
        let (id, name) = ("direct_pattern", "Direct play: tail read");
        if run.budget < 2 {
            return Probe::skipped(
                id,
                name,
                "skipped: this run's source request budget is used",
            );
        }
        // The stream URL carries its own token, so the session being stopped does not matter.
        let token = "";
        let tail_from = size.saturating_sub(TAIL_BYTES);
        run.budget -= 1;
        let tail = match self
            .fetch(
                url,
                token,
                Some((tail_from, size - 1)),
                Some(TAIL_BYTES),
                false,
            )
            .await
        {
            Ok(f) => f,
            Err(e) => return Probe::failed(id, name, None, format!("last 3 MB: {e}")),
        };
        run.budget -= 1;
        if let Err(e) = self
            .fetch(
                url,
                token,
                Some((HEAD_BYTES, HEAD_BYTES + 1024 * 1024 - 1)),
                Some(1024 * 1024),
                false,
            )
            .await
        {
            return Probe::failed(
                id,
                name,
                Some(tail.ms),
                format!("reading on after the tail: {e}"),
            );
        }
        Probe::timed(
            id,
            name,
            tail.ms,
            Some(format!(
                "last {:.1} MB in {} ms",
                tail.bytes as f64 / 1_048_576.0,
                tail.ms
            )),
        )
    }

    // ---- live TV -----------------------------------------------------------------------

    /// `admin` (read only) tells built-in channel tuners apart and follows their runs.
    async fn live_probes(&self, token: &str, admin: Option<&str>, step: usize) -> Vec<Probe> {
        let status = match self
            .fetch("/api/v1/livetv/status", token, None, None, true)
            .await
        {
            Ok(f) => serde_json::from_slice::<Value>(&f.body).unwrap_or(Value::Null),
            Err(_) => return vec![],
        };
        let tuners = status
            .get("tuners")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if tuners.is_empty()
            || !status
                .get("canPlay")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            return vec![];
        }
        let channels = match self
            .fetch("/api/v1/livetv/channels", token, None, None, true)
            .await
        {
            Ok(f) => serde_json::from_slice::<Value>(&f.body)
                .ok()
                .and_then(|v| v.get("items").and_then(Value::as_array).cloned())
                .unwrap_or_default(),
            Err(e) => {
                return vec![Probe::failed(
                    "live_channels",
                    "Live TV: channel list",
                    None,
                    e,
                )]
            }
        };
        // which tuners are built-in channels (the viewers' status leaves the kind out)
        let virtual_ids: Vec<String> = match self
            .fetch(
                "/api/v1/admin/livetv/tuners",
                admin.unwrap_or_default(),
                None,
                None,
                true,
            )
            .await
        {
            Ok(f) => serde_json::from_slice::<Value>(&f.body)
                .ok()
                .and_then(|v| v.get("items").and_then(Value::as_array).cloned())
                .unwrap_or_default()
                .iter()
                .filter(|t| t.get("kind").and_then(Value::as_str) == Some("virtual"))
                .filter_map(|t| {
                    t.get("id").map(|i| {
                        i.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| i.to_string())
                    })
                })
                .collect(),
            Err(_) => vec![],
        };
        let mut out = Vec::new();
        for t in tuners
            .iter()
            .filter(|t| t.get("enabled").and_then(Value::as_bool).unwrap_or(true))
        {
            let tid = t.get("id").and_then(Value::as_str).unwrap_or_default();
            let tname = t.get("name").and_then(Value::as_str).unwrap_or("tuner");
            let mine: Vec<&Value> = channels
                .iter()
                .filter(|c| {
                    c.get("tunerId").and_then(Value::as_str) == Some(tid)
                        && c.get("enabled").and_then(Value::as_bool).unwrap_or(true)
                })
                .collect();
            if mine.is_empty() {
                continue;
            }
            let (id, name) = (format!("live_{tid}"), format!("Live TV: {tname}"));
            let slots = t.get("tunerCount").and_then(Value::as_i64).unwrap_or(1);
            if t.get("inUse").and_then(Value::as_i64).unwrap_or(0) >= slots {
                out.push(Probe::skipped(
                    &id,
                    &name,
                    "skipped: every tuner is in use by viewers",
                ));
                continue;
            }
            let ch = mine[step % mine.len()];
            let built_in = virtual_ids.iter().any(|v| v == tid);
            // these play the library's own files, for up to two minutes
            if built_in && self.sources.keys().any(|s| (self.watched.source)(s)) {
                out.push(Probe::skipped(
                    &id,
                    &name,
                    "skipped: someone is watching from the library",
                ));
                continue;
            }
            let mut probe = self
                .live_one(&id, &name, ch, token, admin.filter(|_| built_in))
                .await;
            // One channel of a playlist being off air says nothing about the rest: only when a
            // second one fails too is it worth telling anyone
            if probe.status == Status::Fail && !built_in && mine.len() > 1 {
                let other = mine[(step + mine.len() / 2) % mine.len()];
                probe = self.live_one(&id, &name, other, token, None).await;
            }
            out.push(probe);
        }
        out
    }

    /// Seconds until a built-in channel's run plays its programme rather than the slate that
    /// covers the start; None when it hasn't within `PROGRAMME_WAIT`. Err: someone started
    /// watching from the library, and the test makes room.
    async fn programme_after(
        &self,
        cid: &str,
        admin: &str,
        t0: Instant,
        url: &str,
        token: &str,
    ) -> Result<Option<u64>, ()> {
        while t0.elapsed() < PROGRAMME_WAIT {
            if (self.watched.playing)() {
                return Err(());
            }
            // keep watching, as a player would: a run nobody reads is stopped
            let _ = self.hls_segments(url, token).await;
            if let Ok(f) = self
                .fetch("/api/v1/admin/livetv/sessions", admin, None, None, true)
                .await
            {
                let v = serde_json::from_slice::<Value>(&f.body).unwrap_or(Value::Null);
                let method = v
                    .get("items")
                    .and_then(Value::as_array)
                    .and_then(|a| {
                        a.iter()
                            .find(|r| r.get("channelId").and_then(Value::as_str) == Some(cid))
                    })
                    .and_then(|r| r.get("method"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                if method.starts_with("playout (")
                    && !method.contains("slate")
                    && !method.contains("starting")
                {
                    return Ok(Some(t0.elapsed().as_millis() as u64));
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        Ok(None)
    }

    /// Whether the channel has nothing on now and nothing next (its schedule is empty).
    async fn nothing_scheduled(&self, cid: &str, token: &str) -> bool {
        match self
            .fetch(
                &format!("/api/v1/livetv/channels/{cid}"),
                token,
                None,
                None,
                true,
            )
            .await
        {
            Ok(f) => serde_json::from_slice::<Value>(&f.body).is_ok_and(|v| {
                v.get("now").is_none_or(Value::is_null) && v.get("next").is_none_or(Value::is_null)
            }),
            Err(_) => false,
        }
    }

    /// `follow` (an admin token): a built-in channel whose programme is waited for after the slate.
    async fn live_one(
        &self,
        id: &str,
        name: &str,
        ch: &Value,
        token: &str,
        follow: Option<&str>,
    ) -> Probe {
        let cid = ch.get("id").and_then(Value::as_str).unwrap_or_default();
        let cname = format!(
            "{} {}",
            ch.get("number").and_then(Value::as_str).unwrap_or(""),
            ch.get("name").and_then(Value::as_str).unwrap_or("")
        )
        .trim()
        .to_owned();
        let t0 = Instant::now();
        let play = match self
            .post(
                &format!("/api/v1/livetv/channels/{cid}/play"),
                token,
                json!({ "profile": chrome_profile() }),
            )
            .await
        {
            Ok(p) => p,
            Err(e) => {
                return Probe::failed(
                    id,
                    name,
                    Some(t0.elapsed().as_millis() as u64),
                    format!("{cname}: could not tune: {e}"),
                )
            }
        };
        let session = play
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let url = play
            .get("hlsUrl")
            .or_else(|| play.get("url"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut last = String::from("no segment yet");
        let result = loop {
            if t0.elapsed() > LIVE_WAIT {
                break Err(format!(
                    "{cname}: no segment after {} s ({last})",
                    LIVE_WAIT.as_secs()
                ));
            }
            match self.hls_segments(&url, token).await {
                Ok((segs, _)) => match self.fetch(&segs[0], token, None, None, false).await {
                    Ok(_) => break Ok(t0.elapsed().as_millis() as u64),
                    Err(e) => last = e,
                },
                Err(e) => last = e,
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        };
        // A built-in channel shows a slate at once while its programme opens: say how long the
        // programme itself took, and fail when it never came.
        let programme = match (&result, follow) {
            (Ok(_), Some(admin)) => Some(self.programme_after(cid, admin, t0, &url, token).await),
            _ => None,
        };
        let _ = self
            .post(
                &format!("/api/v1/livetv/sessions/{session}/stop"),
                token,
                json!({}),
            )
            .await;
        // Nothing on the schedule is not a playback fault, and the words should say so.
        let unscheduled = match (&result, &programme) {
            (Ok(_), Some(Ok(None))) => self.nothing_scheduled(cid, token).await,
            _ => false,
        };
        match (result, programme) {
            (Ok(_), Some(Err(()))) => Probe::skipped(
                id,
                name,
                "stopped: someone started watching from the library",
            ),
            (Ok(_), Some(Ok(None))) if unscheduled => Probe::failed(
                id,
                name,
                Some(t0.elapsed().as_millis() as u64),
                format!("{cname}: nothing is scheduled on this channel, so only the slate plays (its schedule has not been planned)"),
            ),
            (Ok(_), Some(Ok(None))) => Probe::failed(
                id,
                name,
                Some(t0.elapsed().as_millis() as u64),
                format!(
                    "{cname}: the slate played but the programme had not started after {} s",
                    PROGRAMME_WAIT.as_secs()
                ),
            ),
            (Ok(ms), Some(Ok(Some(p)))) => Probe::timed(
                id,
                name,
                ms,
                Some(format!(
                    "{cname}; the programme itself after {:.0} s",
                    p as f64 / 1000.0
                )),
            ),
            (Ok(ms), None) => Probe::timed(id, name, ms, Some(cname)),
            (Err(e), _) => Probe::failed(id, name, Some(t0.elapsed().as_millis() as u64), e),
        }
    }

    // ---- sources and host -------------------------------------------------------------

    fn source_stats(&self) -> Value {
        let mut names: Vec<&String> = self.sources.keys().collect();
        names.sort();
        Value::Array(
            names
                .into_iter()
                .map(|n| {
                    let s = &self.sources[n];
                    let h = s.health();
                    json!({
                        "name": n,
                        "health": h.state.as_str(),
                        "p50Ms": h.p50_ms,
                        "p95Ms": h.p95_ms,
                        "learnedRequestsPerMinute": s.learned_requests_per_minute(),
                        "requestsLastMinute": s.requests_last_minute(),
                        "recentlyBusy": s.recently_busy(),
                        "freeConnections": s.free_connections(),
                        "maxConnections": s.config().max_connections,
                    })
                })
                .collect(),
        )
    }

    fn host_stats(&self) -> Value {
        let io = std::fs::read_to_string("/proc/pressure/io")
            .ok()
            .and_then(|s| io_pressure_avg60(&s));
        let disk = tachyon_api::sysinfo::disk(&self.data_dir)
            .filter(|d| d.total > 0)
            .map(|d| (d.free as f64 / d.total as f64 * 1000.0).round() / 10.0);
        json!({ "ioPressureAvg60": io, "diskFreePercent": disk, "dataDir": self.data_dir.display().to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_playlists() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv0/index.m3u8\n";
        assert_eq!(playlist_uris(master), vec!["v0/index.m3u8"]);
        assert_eq!(
            resolve(
                "http://127.0.0.1:1/api/v1/hls/abc/master.m3u8",
                "v0/index.m3u8"
            )
            .unwrap(),
            "http://127.0.0.1:1/api/v1/hls/abc/v0/index.m3u8"
        );
        assert_eq!(
            resolve("http://h/a/b.m3u8", "/x/y.mp4").unwrap(),
            "http://h/x/y.mp4"
        );
    }

    #[test]
    fn files_being_played_by_the_canary_are_tracked_per_session() {
        let f = Files::default();
        assert!(!f.contains("s", "a/b.mkv"));
        f.add("s", "/a/b.mkv");
        f.add("s", "a/b.mkv");
        assert!(f.contains("s", "a/b.mkv"));
        assert!(!f.contains("t", "a/b.mkv"));
        f.remove("s", "a/b.mkv");
        assert!(
            f.contains("s", "a/b.mkv"),
            "a second session still reads it"
        );
        f.remove("s", "a/b.mkv");
        assert!(!f.contains("s", "a/b.mkv"));
        f.remove("s", "a/b.mkv");
    }

    #[tokio::test]
    async fn a_test_play_stops_when_someone_starts_watching() {
        let someone = AtomicBool::new(false);
        let watching = || someone.load(Ordering::SeqCst);
        assert_eq!(unless(watching, async { 1 }).await, Some(1));
        let slow = async {
            someone.store(true, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(30)).await;
        };
        let t0 = Instant::now();
        assert_eq!(unless(watching, slow).await, None);
        assert!(t0.elapsed() < Duration::from_secs(5));
        assert_eq!(unless(watching, async { 1 }).await, None, "not even begun");
    }

    #[test]
    fn reads_ranges_and_pressure() {
        assert_eq!(range_total("bytes 0-99/1234"), Some(1234));
        assert_eq!(range_total("bytes */77"), Some(77));
        let p = "some avg10=0.50 avg60=1.25 avg300=0.10 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n";
        assert_eq!(io_pressure_avg60(p), Some(1.25));
        assert_eq!(io_pressure_avg60(""), None);
    }

    #[test]
    fn a_missing_title_is_told_from_other_failures() {
        let body = br#"{"error":{"code":"title_missing","message":"This title isn't in the library any more","data":{"reason":"no such title"}}}"#;
        let e = format!("HTTP 404: {}", snippet(body));
        assert!(is_title_missing(&e));
        assert!(!is_title_missing("HTTP 404: no such session"));
        assert!(!is_title_missing("HTTP 502: source down"));
    }

    #[test]
    fn error_snippets_prefer_the_message() {
        assert_eq!(
            snippet(br#"{"error":"nothing playable"}"#),
            "nothing playable"
        );
        assert_eq!(snippet(b"plain text"), "plain text");
        assert_eq!(
            snippet(
                br#"{"error":{"code":"channel_unavailable","message":"This channel isn't available right now","data":{"reason":"HTTP 403"}}}"#
            ),
            "This channel isn't available right now (HTTP 403)"
        );
    }
}
