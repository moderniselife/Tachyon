//! Background media analysis: scrub-preview (trickplay) sheets and intro/credits markers.
//!
//! The jobs pace themselves to what the server can sustain (see `pacing.rs`): the next one starts
//! when the last finishes unless viewers, the source's request budget, background bandwidth, the
//! CPU or recent errors say wait, and a job in flight is dropped within seconds of a viewer
//! starting (the preview sheets it had cut are kept and the next run carries on after them; viewers
//! on other sources only slow it down, see `make_sheets`). The `*_per_hour` settings are optional ceilings on top (blank = automatic, 0 = off).
//! They only touch files whose open index is already cached (so reads are cheap to start), and
//! look at what people are about to watch first: the next episodes of shows watched in the last
//! 60 days, then the newest titles. ffmpeg reads the files through this server's own `/stream`.
//!
//! Results: `<cache_dir>/trickplay/<file id>/sheet-<n>.jpg` plus a `trickplay` row, and a
//! `media_markers` row per episode. A third loop keeps TMDB collections in step with metadata.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tachyon_analysis::fingerprint::{self, Fingerprint, MatchParams, Method};
use tachyon_analysis::markers::{self, TailScan};
use tachyon_analysis::trickplay::{self, Layout};
use tachyon_catalog::Catalog;
use tachyon_playback::Backend;

use crate::admin_hooks::Tasks;
use crate::pacing::{Ceiling, Lane, Outcome, Pacing, SourceState};
use crate::playback::LoopbackBackend;
use crate::App;

pub struct Settings {
    pub ffmpeg: String,
    pub dir: PathBuf,
    /// Most files per hour (`None` = automatic, 0 = off).
    pub trickplay_per_hour: Option<u32>,
    /// Most episodes and films per hour (`None` = automatic, 0 = off).
    pub markers_per_hour: Option<u32>,
    /// Most files per hour measured for volume levelling (`None` = automatic, 0 = off).
    pub loudness_per_hour: Option<u32>,
}

/// Register the tasks and start the loops.
pub fn spawn(app: Arc<App>, catalog: Catalog, port: u16, s: Settings, tasks: Arc<Tasks>) {
    tasks.register(
        "trickplay",
        "Trickplay thumbnails",
        "Scrub-preview thumbnail sheets for indexed files, next-up and newest first.",
        "continuous",
        None,
        false,
    );
    tasks.register(
        "markers",
        "Intro and credits detection",
        "Finds the intro and credits of episodes by comparing the audio of a season, and where the credits of films start.",
        "continuous",
        None,
        false,
    );
    tasks.register("loudness", "Volume levelling", "Measures the loudness of films and episodes (a few sampled minutes each) so players can even out the volume.", "continuous", None, false);
    tasks.register(
        "tmdb-collections",
        "TMDB collections",
        "Creates a collection for every TMDB collection two or more movies belong to.",
        "interval",
        Some(Duration::from_secs(3600)),
        false,
    );
    let backend = Arc::new(LoopbackBackend {
        app: app.clone(),
        port,
        tokens: None,
    });
    {
        let (catalog, tasks) = (catalog.clone(), tasks.clone());
        tokio::spawn(async move {
            loop {
                tasks.start("tmdb-collections");
                let r = match tachyon_api::collections::sync_tmdb_collections(catalog.pool()).await
                {
                    Ok((created, existing)) => {
                        format!("{created} created, {existing} already there")
                    }
                    Err(e) => format!("failed: {}", e.message),
                };
                tasks.finish("tmdb-collections", r);
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
        });
    }
    let s = Arc::new(s);
    // The backlog shown in the admin panel: counted when somebody looks, at most every fifteen
    // minutes, and not while people are watching (unless it is hours old).
    {
        let (app, catalog, tasks) = (app.clone(), catalog.clone(), tasks.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                if !tasks.backlog_due() {
                    continue;
                }
                let stale = tasks
                    .backlog_age()
                    .is_none_or(|a| a > Duration::from_secs(6 * 3600));
                if active_files(&app) > 0 && !stale {
                    continue;
                }
                let counted = tokio::time::timeout(
                    Duration::from_secs(120),
                    tachyon_api::analysis_backlog(catalog.pool()),
                )
                .await;
                match counted {
                    Ok(Ok(b)) => tasks.set_backlog(Some(b)),
                    Ok(Err(e)) => {
                        tracing::warn!("analysis backlog: {e}");
                        tasks.set_backlog(None);
                    }
                    Err(_) => {
                        tracing::warn!("analysis backlog: counting took over two minutes");
                        tasks.set_backlog(None);
                    }
                }
            }
        });
    }
    let pacing = {
        let (a, b) = (app.clone(), app.clone());
        Pacing::new(
            app.bg_meter.clone(),
            Arc::new(move || active_files(&a)),
            Arc::new(move |name| {
                b.sources.get(name).map(|s| SourceState {
                    watched: watched_remote(&b, s),
                    ..source_state(s)
                })
            }),
            tasks.clone(),
        )
    };
    tokio::spawn(async move {
        if !tachyon_analysis::ffmpeg::available(&s.ffmpeg).await {
            tracing::warn!(
                "cannot run {}: trickplay and intro detection are off",
                s.ffmpeg
            );
            return;
        }
        let lane = |kind, setting, max_viewers| {
            pacing.lane(kind, Ceiling::from_setting(setting), max_viewers)
        };
        for (kind, setting) in [
            ("trickplay", s.trickplay_per_hour),
            ("loudness", s.loudness_per_hour),
            ("markers", s.markers_per_hour),
        ] {
            if setting == Some(0) {
                pacing.show_off(kind);
            }
        }
        if s.trickplay_per_hour != Some(0) {
            tokio::spawn(trickplay_loop(
                catalog.clone(),
                backend.clone(),
                s.clone(),
                tasks.clone(),
                lane("trickplay", s.trickplay_per_hour, 0).slow_for_viewers(),
            ));
        }
        if s.loudness_per_hour != Some(0) {
            tokio::spawn(loudness_loop(
                catalog.clone(),
                backend.clone(),
                s.clone(),
                tasks.clone(),
                lane("loudness", s.loudness_per_hour, 0),
            ));
        }
        if s.markers_per_hour != Some(0) {
            let method = if tachyon_analysis::ffmpeg::has_chromaprint(&s.ffmpeg).await {
                Method::Chromaprint
            } else {
                Method::Spectral
            };
            tracing::info!(?method, "intro detection enabled");
            let lane = lane("markers", s.markers_per_hour, MARKERS_MAX_ACTIVE);
            tokio::spawn(markers_loop(catalog, backend, s, tasks, method, lane));
        }
    });
}

/// Files read by somebody in the last two minutes (about one per person watching). The
/// analysis's own reads (`?bg=1`) are not counted: a job must not mistake itself for a viewer.
pub(crate) fn active_files(app: &App) -> usize {
    app.open
        .lock()
        .unwrap()
        .values()
        .filter(|f| f.viewed_within(Duration::from_secs(120)))
        .count()
}

/// A source's request budget and health, for the pacing.
pub(crate) fn source_state(s: &tachyon_source::Source) -> SourceState {
    let h = s.health();
    SourceState {
        rpm: s.requests_per_minute(),
        used_last_minute: s.requests_last_minute(),
        recently_busy: s.recently_busy(),
        unhealthy: h.circuit_open || h.state.as_str() != "healthy",
        watched: false,
    }
}

/// Whether someone is playing from this source and it is a remote one: over HTTP, or a folder that is remote storage
/// mounted here (whose reads go to the source behind it). "Only the sound" of ten minutes is still every byte of them
/// (2 GB of a Blu-ray remux), and a WebDAV source may give less than one such film needs. Disks have room for both.
pub(crate) fn watched_remote(app: &App, s: &tachyon_source::Source) -> bool {
    remote_storage(app, s).is_some_and(|names| {
        app.open.lock().unwrap().iter().any(|((source, _), f)| {
            names.contains(&source.as_str()) && f.viewed_within(Duration::from_secs(120))
        })
    })
}

/// Whether someone has a film or episode from this remote source playing, whatever was read of it
/// lately: they pressed Play a second ago, or their player is minutes ahead (see [`watched_remote`]).
pub(crate) fn playing_remote(app: &App, s: &tachyon_source::Source) -> bool {
    remote_storage(app, s).is_some_and(|names| {
        app.viewers.any(Duration::from_secs(120), |source, path| {
            names.contains(&source) || names.contains(&app.route(source, path).0)
        })
    })
}

/// The names the storage behind a remote source goes by (its own, and those its folders are mapped
/// to); None for a disk.
fn remote_storage<'a>(app: &'a App, s: &'a tachyon_source::Source) -> Option<Vec<&'a str>> {
    let mut names: Vec<&str> = app
        .redirects
        .iter()
        .filter(|(folder, _, _)| folder == s.name())
        .map(|(_, _, remote)| remote.as_str())
        .collect();
    if s.kind() == tachyon_source::SourceKind::Local && names.is_empty() {
        return None;
    }
    names.push(s.name());
    Some(names)
}

/// Skip intro is wanted by whoever is watching now, so intro detection waits only while more
/// than this many files are being played, or while one of them comes from the remote source it
/// would read (see [`watched_remote`]).
/// (Waiting for no one at all meant it almost never ran on a server people use all day.)
const MARKERS_MAX_ACTIVE: usize = 2;

/// After this many times in a row that a viewer or a source cut the same item short, it is
/// treated as failed (looked at again later) instead of being restarted for ever.
const MAX_INTERRUPTS: u32 = 6;

/// Counts how often in a row the same item was cut short.
#[derive(Default)]
struct Interrupts(Option<(i64, u32)>);

impl Interrupts {
    /// True when the item has been cut short too often.
    fn hit(&mut self, id: i64) -> bool {
        let n = match self.0 {
            Some((i, n)) if i == id => n + 1,
            _ => 1,
        };
        self.0 = Some((id, n));
        n >= MAX_INTERRUPTS
    }

    fn clear(&mut self) {
        self.0 = None;
    }
}

/// A sheet of previews reads about 1000 seconds of the file (a second at most a quarter of an hour).
const SHEET_TIMEOUT_SECS: u64 = 900;

/// How long the intro queue waits before looking again when it has nothing to do.
const IDLE_LOOK: Duration = Duration::from_secs(60);

/// Shows watched in the last 60 days: the next twelve episodes from the latest one on, and how far
/// off each is (`rn`), so a night is enough to get an evening's watching ready, nearest first.
/// Dozens of shows have an episode at the same distance, so `last_played` settles those: the show
/// watched last night goes before one nobody has opened for weeks.
/// MATERIALIZED: worked out once per query. Joined to every file, Postgres otherwise
/// inlines it and works it out again for every row (a 70 s query on a large library).
pub(crate) const UPCOMING: &str = "upcoming AS MATERIALIZED (
    SELECT u.id, min(u.rn) AS rn, max(u.last_played) AS last_played FROM (
        SELECT e2.id, a.last_played, row_number() OVER (PARTITION BY a.profile_id, a.show ORDER BY se2.season_number, e2.episode_number) AS rn
        FROM (SELECT DISTINCT ON (w.profile_id, se.parent_id) w.profile_id, se.parent_id AS show, se.season_number AS s, e.episode_number AS n, w.last_played
              FROM watch_state w JOIN titles e ON e.id = w.title_id AND e.kind = 'episode' JOIN titles se ON se.id = e.parent_id
              WHERE w.last_played > now() - interval '60 days'
              ORDER BY w.profile_id, se.parent_id, w.last_played DESC) a
        JOIN titles se2 ON se2.parent_id = a.show AND se2.season_number > 0
        JOIN titles e2 ON e2.parent_id = se2.id
        WHERE (se2.season_number, e2.episode_number) >= (a.s, a.n)) u
    WHERE u.rn <= 12 GROUP BY u.id)";

// ---- trickplay ----------------------------------------------------------------------------

type Candidate = (i64, i64, String, String, i64, Option<i32>, Option<i32>);

async fn next_trickplay(catalog: &Catalog) -> Result<Option<Candidate>, sqlx::Error> {
    sqlx::query_as(&format!(
        "WITH {UPCOMING}
         SELECT f.id, f.title_id, s.name, f.path, f.duration_ms, st.width, st.height
         FROM files f JOIN sources s ON s.id = f.source_id
         JOIN titles t ON t.id = f.title_id AND t.kind IN ('movie', 'episode')
         LEFT JOIN upcoming u ON u.id = t.id
         JOIN index_entries ie ON ie.file_id = f.id AND ie.kind = 'open_index'
         LEFT JOIN LATERAL (SELECT width, height FROM streams WHERE file_id = f.id AND kind = 'video' ORDER BY is_default DESC, idx LIMIT 1) st ON true
         WHERE f.state = 'available' AND f.duration_ms > 60000
           AND NOT EXISTS (SELECT 1 FROM trickplay tp WHERE tp.file_id = f.id AND (tp.status = 'ready' OR tp.created_at > now() - interval '7 days'))
           AND NOT EXISTS (SELECT 1 FROM trickplay tp WHERE tp.title_id = t.id AND tp.status = 'ready')
         ORDER BY u.rn NULLS LAST, u.last_played DESC NULLS LAST, t.added_at DESC, f.id
         LIMIT 1"
    ))
    .fetch_optional(catalog.pool())
    .await
}

/// Cuts the sheets of `layout` into `dir` one after the other with `cut(n, path)`, carrying on after
/// the sheets already there, and resting for `breather` between two sheets of this run: while
/// people watch from other sources the job goes on, slowly (from the source it reads, the pacing
/// stops it instead). Dropping this loses only the sheet being cut.
pub(crate) async fn make_sheets<C, Fut>(
    layout: Layout,
    dir: &std::path::Path,
    breather: crate::pacing::Breather,
    cut: C,
) -> anyhow::Result<Layout>
where
    C: Fn(u32, PathBuf) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let kept = trickplay::sheets_kept(dir, &layout).await;
    trickplay::generate(layout, dir, |n, out| {
        let breather = breather.clone();
        let cutting = cut(n, out);
        async move {
            if n > kept {
                let rest = breather.pause();
                if !rest.is_zero() {
                    tokio::time::sleep(rest).await;
                }
            }
            cutting.await
        }
    })
    .await
}

async fn trickplay_loop(
    catalog: Catalog,
    backend: Arc<LoopbackBackend>,
    s: Arc<Settings>,
    tasks: Arc<Tasks>,
    mut lane: Lane,
) {
    tracing::info!(ceiling = ?s.trickplay_per_hour, dir = %s.dir.display(), "trickplay generation enabled");
    // the count of the last 24 hours in the admin panel carries over a restart
    if let Ok(ages) = sqlx::query_scalar::<_, f64>(
        "SELECT extract(epoch FROM now() - created_at)::float8 FROM trickplay WHERE status = 'ready' AND created_at > now() - interval '24 hours'",
    )
    .fetch_all(catalog.pool())
    .await
    {
        let ages: Vec<Duration> = ages.into_iter().map(|a| Duration::from_secs_f64(a.max(0.0))).collect();
        tasks.seed_made("trickplay", &ages);
    }
    // let the indexer get ahead first
    tokio::time::sleep(Duration::from_secs(60)).await;
    let mut interrupts = Interrupts::default();
    loop {
        lane.wait_turn(None, false).await;
        let cand = match next_trickplay(&catalog).await {
            Ok(Some(c)) => c,
            Ok(None) => {
                lane.idle();
                tokio::time::sleep(Duration::from_secs(300)).await;
                continue;
            }
            Err(e) => {
                tracing::warn!("trickplay: {e}");
                tokio::time::sleep(Duration::from_secs(300)).await;
                continue;
            }
        };
        let (file, title, source, path, duration_ms, w, h) = cand;
        let Some(layout) =
            Layout::plan(duration_ms as u64, w.map(|w| w as u32), h.map(|h| h as u32))
        else {
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        };
        lane.wait_turn(Some(&source), false).await;
        tasks.start("trickplay");
        let url = crate::playback::background_url(backend.loopback_url(&source, &path));
        let started = Instant::now();
        let out_dir = s.dir.join(file.to_string());
        // Sheets an earlier, cut-short run made are kept: this one carries on after them.
        let kept = trickplay::sheets_kept(&out_dir, &layout).await;
        let job = make_sheets(layout, &out_dir, lane.breather(), |n, out| {
            let (ffmpeg, url) = (s.ffmpeg.clone(), url.clone());
            async move {
                trickplay::cut_sheet(
                    &ffmpeg,
                    &url,
                    &layout,
                    n,
                    &out,
                    Duration::from_secs(SHEET_TIMEOUT_SECS),
                )
                .await
            }
        });
        let result = match lane.run(Some(&source), job).await {
            Some(r) => {
                interrupts.clear();
                r
            }
            None => {
                let now_kept = trickplay::sheets_kept(&out_dir, &layout).await;
                tasks.finish(
                    "trickplay",
                    format!(
                        "{path}: stopped to give way, {now_kept} of {} sheets kept",
                        layout.sheet_count
                    ),
                );
                // A run that got further than the last one has not failed: it only needs
                // another go, and gets one.
                if now_kept > kept {
                    interrupts.clear();
                    continue;
                }
                if !interrupts.hit(file) {
                    continue;
                }
                interrupts.clear();
                Err(anyhow::anyhow!(
                    "cut short too many times; tried again later"
                ))
            }
        };
        let (status, made, error) = match &result {
            Ok(l) => ("ready", *l, None),
            Err(e) => ("failed", layout, Some(e.to_string())),
        };
        let outcome = match &error {
            None => Outcome::Ok,
            Some(e) => lane.classify(Some(&source), e),
        };
        lane.done(Some(&source), outcome);
        let stored = sqlx::query(
            "INSERT INTO trickplay (file_id, title_id, status, interval_ms, tile_width, tile_height, tile_columns, tile_rows, thumb_count, sheet_count, error)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
             ON CONFLICT (file_id) DO UPDATE SET status = EXCLUDED.status, interval_ms = EXCLUDED.interval_ms, tile_width = EXCLUDED.tile_width,
                 tile_height = EXCLUDED.tile_height, tile_columns = EXCLUDED.tile_columns, tile_rows = EXCLUDED.tile_rows,
                 thumb_count = EXCLUDED.thumb_count, sheet_count = EXCLUDED.sheet_count, error = EXCLUDED.error, created_at = now()",
        )
        .bind(file)
        .bind(title)
        .bind(status)
        .bind(made.interval_ms as i32)
        .bind(made.tile_width as i32)
        .bind(made.tile_height as i32)
        .bind(made.columns as i32)
        .bind(made.rows as i32)
        .bind(made.thumb_count as i32)
        .bind(made.sheet_count as i32)
        .bind(&error)
        .execute(catalog.pool())
        .await;
        match stored {
            Err(e) => tracing::warn!(file, "storing trickplay: {e}"),
            // the frame from the previews takes over from the one grabbed when they stopped
            Ok(_) if status == "ready" => {
                if let Err(e) = crate::resume_frames::superseded(&catalog, title).await {
                    tracing::warn!(file, "dropping grabbed frames: {e}");
                }
            }
            Ok(_) => {}
        }
        match &error {
            None => tasks.finish(
                "trickplay",
                format!(
                    "{path}: {} sheets in {}s",
                    made.sheet_count,
                    started.elapsed().as_secs()
                ),
            ),
            Some(e) => {
                tracing::warn!(%path, "trickplay failed: {e}");
                tasks.finish("trickplay", format!("{path}: failed ({e})"));
            }
        }
    }
}

// ---- markers ------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Ep {
    title: i64,
    source: String,
    url: String,
    duration_ms: i64,
}

/// The season most worth analysing next: episodes without markers, preferring what is about to
/// be watched, then the newest. Returns its id.
/// The next season to analyse, and whether someone is watching it (one of its episodes is among
/// the next few someone will watch).
async fn next_season(
    catalog: &Catalog,
    skip: &[i64],
    skip_seasons: &[i64],
) -> Result<Option<(i64, bool)>, sqlx::Error> {
    sqlx::query_as(&format!(
        "WITH {UPCOMING}
         SELECT se.id, count(u.id) FILTER (WHERE m.title_id IS NULL) > 0 AS watched FROM titles se
         JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode'
         JOIN files f ON f.title_id = e.id AND f.state = 'available' AND f.duration_ms > 300000
         JOIN index_entries ie ON ie.file_id = f.id AND ie.kind = 'open_index'
         LEFT JOIN media_markers m ON m.title_id = e.id
         LEFT JOIN upcoming u ON u.id = e.id
         WHERE se.kind = 'season' AND se.season_number > 0 AND NOT (e.id = ANY($1)) AND NOT (se.id = ANY($2))
         GROUP BY se.id
         HAVING count(DISTINCT e.id) >= 2 AND count(DISTINCT e.id) FILTER (WHERE m.title_id IS NULL) > 0
         ORDER BY min(u.rn) FILTER (WHERE m.title_id IS NULL) NULLS LAST,
                  max(u.last_played) FILTER (WHERE m.title_id IS NULL) DESC NULLS LAST, max(e.added_at) DESC, se.id
         LIMIT 1"
    ))
    .bind(skip)
    .bind(skip_seasons)
    .fetch_optional(catalog.pool())
    .await
}

/// Whether a season other than `season` has an episode someone is about to watch that still
/// has no markers.
async fn watched_waiting(catalog: &Catalog, season: i64, skip: &[i64]) -> bool {
    sqlx::query_scalar::<_, bool>(&format!(
        "WITH {UPCOMING}
         SELECT EXISTS (SELECT 1 FROM upcoming u JOIN titles e ON e.id = u.id
                        JOIN files f ON f.title_id = e.id AND f.state = 'available' AND f.duration_ms > 300000
                        WHERE e.parent_id <> $1 AND NOT (e.id = ANY($2))
                          AND NOT EXISTS (SELECT 1 FROM media_markers m WHERE m.title_id = e.id))"
    ))
    .bind(season)
    .bind(skip)
    .fetch_one(catalog.pool())
    .await
    .unwrap_or(false)
}

/// Up to `limit` indexed episodes of a season in watch order, those still without markers
/// first chosen, kept in order.
async fn season_episodes(
    catalog: &Catalog,
    backend: &LoopbackBackend,
    season: i64,
    skip: &[i64],
    limit: usize,
) -> Result<Vec<Ep>, sqlx::Error> {
    let rows: Vec<(i64, String, String, i64, bool, bool)> = sqlx::query_as(&format!(
        "WITH {UPCOMING}
         SELECT DISTINCT ON (e.episode_number, e.id) e.id, s.name, f.path, f.duration_ms, m.title_id IS NULL,
                EXISTS (SELECT 1 FROM upcoming u WHERE u.id = e.id)
         FROM titles e JOIN files f ON f.title_id = e.id AND f.state = 'available' AND f.duration_ms > 300000
         JOIN sources s ON s.id = f.source_id
         JOIN index_entries ie ON ie.file_id = f.id AND ie.kind = 'open_index'
         LEFT JOIN media_markers m ON m.title_id = e.id
         WHERE e.parent_id = $1 AND e.kind = 'episode' AND NOT (e.id = ANY($2))
         ORDER BY e.episode_number, e.id, f.size DESC"
    ))
    .bind(season)
    .bind(skip)
    .fetch_all(catalog.pool())
    .await?;
    // the first `limit` entries starting at the episode someone is about to watch, else at the
    // first one that still needs markers
    let first = rows
        .iter()
        .position(|r| r.4 && r.5)
        .or_else(|| rows.iter().position(|r| r.4))
        .unwrap_or(0);
    let start = first.min(rows.len().saturating_sub(limit));
    Ok(rows
        .into_iter()
        .skip(start)
        .take(limit)
        .map(|(title, source, path, d, _, _)| Ep {
            title,
            url: crate::playback::background_url(backend.loopback_url(&source, &path)),
            source,
            duration_ms: d,
        })
        .collect())
}

/// Episodes already read for a season that was then cut short: reading them again would cost a
/// gigabyte or more each on a Blu-ray remux, and a season watched over an evening is cut short often.
#[derive(Default)]
struct Kept {
    whole: HashMap<i64, (Instant, Probed)>,
    /// What is done of an episode being read, so that one cut short goes on from there: a remux takes
    /// a quarter of an hour, longer than it often stays undisturbed.
    parts: Mutex<Vec<Part>>,
}

struct Part {
    title: i64,
    url: String,
    intro: Fingerprint,
    /// None: not read yet. Some(None): read, and nothing usable in it.
    tail: Option<Option<Fingerprint>>,
}

impl Kept {
    const FOR: Duration = Duration::from_secs(86_400);
    const MOST: usize = 60;

    /// What was read of this same file, if it is still kept.
    fn take(&mut self, ep: &Ep) -> Option<Probed> {
        let (at, p) = self.whole.remove(&ep.title)?;
        (at.elapsed() < Self::FOR && p.ep.url == ep.url && p.ep.duration_ms == ep.duration_ms)
            .then_some(p)
    }

    fn keep(&mut self, probed: Vec<Probed>) {
        self.whole.retain(|_, (at, _)| at.elapsed() < Self::FOR);
        for p in probed {
            if self.whole.len() >= Self::MOST {
                let oldest = self
                    .whole
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(t, _)| *t);
                oldest.and_then(|t| self.whole.remove(&t));
            }
            self.whole.insert(p.ep.title, (Instant::now(), p));
        }
    }
}

struct Probed {
    ep: Ep,
    intro: Fingerprint,
    tail: Option<Fingerprint>,
    scan: TailScan,
}

async fn markers_loop(
    catalog: Catalog,
    backend: Arc<LoopbackBackend>,
    s: Arc<Settings>,
    tasks: Arc<Tasks>,
    method: Method,
    mut lane: Lane,
) {
    let mut failed: HashMap<i64, Instant> = HashMap::new();
    // seasons with too few readable episodes for now: looked at again after a day
    let mut thin: HashMap<i64, Instant> = HashMap::new();
    // seasons done since the last film: films get a turn after every few seasons, so a long
    // queue of episodes never keeps them waiting for good
    let mut since_film = 0u32;
    let mut interrupts = Interrupts::default();
    let mut kept = Kept::default();
    tokio::time::sleep(Duration::from_secs(120)).await;
    loop {
        failed.retain(|_, t| t.elapsed() < Duration::from_secs(86_400));
        thin.retain(|_, t| t.elapsed() < Duration::from_secs(86_400));
        let skip: Vec<i64> = failed.keys().copied().collect();
        let skip_seasons: Vec<i64> = thin.keys().copied().collect();
        // Only whether anything may run at all: how much of the line is free is asked for each
        // episode or film, when it is known whether someone is about to watch it. Asked here, a
        // copy that ran all night kept the show watched last from ever being looked at.
        lane.wait_turn(None, true).await;
        if since_film >= FILMS_AFTER_SEASONS
            && film_markers(
                &mut lane,
                &catalog,
                &backend,
                &s,
                &tasks,
                &mut failed,
                &mut interrupts,
            )
            .await
        {
            since_film = 0;
            continue;
        }
        let (season, watched) = match next_season(&catalog, &skip, &skip_seasons).await {
            Ok(Some(s)) => s,
            // nothing to do: films, else look again soon, so a show someone has just started is
            // picked up within a minute or so
            Ok(None) => {
                if !film_markers(
                    &mut lane,
                    &catalog,
                    &backend,
                    &s,
                    &tasks,
                    &mut failed,
                    &mut interrupts,
                )
                .await
                {
                    lane.idle();
                    tokio::time::sleep(IDLE_LOOK).await;
                }
                continue;
            }
            Err(e) => {
                tracing::warn!("markers: {e}");
                tokio::time::sleep(Duration::from_secs(600)).await;
                continue;
            }
        };
        let eps = match season_episodes(&catalog, &backend, season, &skip, 6).await {
            Ok(e) if e.len() >= 2 => e,
            _ => {
                thin.insert(season, Instant::now());
                continue;
            }
        };
        tasks.start("markers");
        let mut probed = Vec::new();
        let mut redo: Option<Ep> = None;
        for ep in eps {
            // a season nobody is watching gives way, once it has enough to work with, to one
            // somebody has just started
            if !watched && probed.len() >= 2 && watched_waiting(&catalog, season, &skip).await {
                tracing::info!(
                    season,
                    "markers: making way for a season someone is watching"
                );
                break;
            }
            if let Some(p) = kept.take(&ep) {
                probed.push(p);
                continue;
            }
            lane.wait_turn(Some(&ep.source), watched).await;
            match lane
                .run(
                    Some(&ep.source),
                    probe_episode(&s.ffmpeg, &ep, method, &kept.parts),
                )
                .await
            {
                Some(Ok(p)) => {
                    interrupts.clear();
                    lane.done(Some(&ep.source), Outcome::Ok);
                    probed.push(p);
                }
                Some(Err(e)) => {
                    interrupts.clear();
                    tracing::warn!(title = ep.title, "intro detection: {e}");
                    let outcome = lane.classify(Some(&ep.source), &e.to_string());
                    lane.done(Some(&ep.source), outcome);
                    failed.insert(ep.title, Instant::now());
                }
                // cut short for a viewer or a busy source: this episode is tried again after
                // the wait, unless it keeps happening
                None if interrupts.hit(ep.title) => {
                    interrupts.clear();
                    failed.insert(ep.title, Instant::now());
                }
                None => redo = Some(ep),
            }
            if redo.is_some() {
                break;
            }
        }
        if let Some(ep) = redo.take() {
            // starts the season over once the wait is over, with the episodes already read
            kept.keep(probed);
            tasks.finish(
                "markers",
                format!("episode {}: stopped to give way", ep.title),
            );
            continue;
        }
        if probed.len() < 2 {
            for p in &probed {
                failed.insert(p.ep.title, Instant::now());
            }
            tasks.finish("markers", "not enough readable episodes".into());
            continue;
        }
        let found = store(&catalog, &probed, method).await;
        since_film += 1;
        tasks.finish(
            "markers",
            format!(
                "season {season}: {} of {} episodes got markers",
                found,
                probed.len()
            ),
        );
    }
}

/// A film gets a turn after this many seasons.
const FILMS_AFTER_SEASONS: u32 = 3;

/// Looks at one film for its credits (and takes an intro or credits chapter if the file has
/// one); returns whether there was a film to look at. Nothing but the chapters and single frames
/// sampled from the last ten minutes, one every five seconds (`markers::scan_film_credits`: a
/// few small reads, not a decode of the window): the credits are only marked when they roll over
/// black to near the end, otherwise the film is left without. A row is stored either way, so a
/// film is looked at once.
async fn film_markers(
    lane: &mut Lane,
    catalog: &Catalog,
    backend: &LoopbackBackend,
    s: &Settings,
    tasks: &Tasks,
    failed: &mut HashMap<i64, Instant>,
    interrupts: &mut Interrupts,
) -> bool {
    let skip: Vec<i64> = failed.keys().copied().collect();
    let (title, file, source, path, duration_ms) =
        match tachyon_api::next_film_for_markers(catalog.pool(), &skip).await {
            Ok(Some(f)) => f,
            Ok(None) => return false,
            Err(e) => {
                tracing::warn!("markers (films): {e}");
                return false;
            }
        };
    lane.wait_turn(Some(&source), false).await;
    tasks.start("markers");
    let chapters = tachyon_api::chapters_of_file(catalog.pool(), file)
        .await
        .unwrap_or_default();
    let from_chapters = tachyon_api::dto::markers_from_chapters(&chapters);
    let mut frames = 0;
    let (credits, how) = match from_chapters.and_then(|m| m.credits_start_ms) {
        // a chapter says: nothing is read
        Some(c) => (Some(c), "chapters"),
        None => {
            let url = crate::playback::sparse_url(backend.loopback_url(&source, &path));
            let (ffmpeg, url) = (&s.ffmpeg, &url);
            let scan = markers::film_credits_start(duration_ms, None, move |t| {
                markers::sample_frame(ffmpeg, url, t)
            });
            let Some(scan) = lane.run(Some(&source), scan).await else {
                // a viewer or the source asked for room: the film is looked at again later
                // (a few times, then left for a day like any failure)
                if interrupts.hit(title) {
                    interrupts.clear();
                    failed.insert(title, Instant::now());
                }
                tasks.finish("markers", format!("film {title}: stopped to give way"));
                return true;
            };
            interrupts.clear();
            match scan {
                Ok((credits, how, n)) => {
                    lane.done(Some(&source), Outcome::Ok);
                    frames = n;
                    (credits, how)
                }
                Err(e) => {
                    tracing::warn!(title, "credits detection (film): {e}");
                    let outcome = lane.classify(Some(&source), &e.to_string());
                    lane.done(Some(&source), outcome);
                    failed.insert(title, Instant::now());
                    tasks.finish("markers", format!("film {title}: could not be read ({e})"));
                    return true;
                }
            }
        }
    };
    let intro = from_chapters.and_then(|m| m.intro_start_ms.zip(m.intro_end_ms));
    let r = sqlx::query(
        "INSERT INTO media_markers (title_id, intro_start_ms, intro_end_ms, credits_start_ms, source, file_duration_ms) VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (title_id) DO NOTHING",
    )
    .bind(title)
    .bind(intro.map(|i| i.0))
    .bind(intro.map(|i| i.1))
    .bind(credits)
    .bind(how)
    .bind(duration_ms)
    .execute(catalog.pool())
    .await;
    if let Err(e) = r {
        tracing::warn!(title, "storing markers (film): {e}");
    }
    tasks.finish(
        "markers",
        format!(
            "film {title}: {}",
            match credits {
                Some(c) => format!("credits start at {}s ({how}, {frames} frames)", c / 1000),
                None => format!("no credits found ({frames} frames)"),
            }
        ),
    );
    true
}

async fn probe_episode(
    ffmpeg: &str,
    ep: &Ep,
    method: Method,
    parts: &Mutex<Vec<Part>>,
) -> anyhow::Result<Probed> {
    let dur = ep.duration_ms as u64;
    let same = |p: &Part| p.title == ep.title && p.url == ep.url;
    let done = |p: &Mutex<Vec<Part>>| {
        let p = p.lock().unwrap();
        p.iter()
            .find(|p| same(p))
            .map(|p| (p.intro.clone(), p.tail.clone()))
    };
    let (intro, tail) = match done(parts) {
        Some(d) => d,
        None => {
            let intro = fingerprint::fingerprint(
                ffmpeg,
                &ep.url,
                0,
                markers::INTRO_WINDOW_MS.min(dur / 2),
                method,
            )
            .await?;
            let mut p = parts.lock().unwrap();
            p.retain(|p| p.title != ep.title);
            if p.len() >= 20 {
                p.remove(0);
            }
            p.push(Part {
                title: ep.title,
                url: ep.url.clone(),
                intro: intro.clone(),
                tail: None,
            });
            (intro, None)
        }
    };
    let tail = match tail {
        Some(t) => t,
        None => {
            let tail_start = dur.saturating_sub(markers::TAIL_WINDOW_MS);
            let t = fingerprint::fingerprint(ffmpeg, &ep.url, tail_start, dur - tail_start, method)
                .await
                .ok();
            if let Some(p) = parts.lock().unwrap().iter_mut().find(|p| same(p)) {
                p.tail = Some(t.clone());
            }
            t
        }
    };
    let scan = markers::scan_tail(ffmpeg, &ep.url, dur, markers::TAIL_WINDOW_MS)
        .await
        .unwrap_or_default();
    parts.lock().unwrap().retain(|p| !same(p));
    Ok(Probed {
        ep: ep.clone(),
        intro,
        tail,
        scan,
    })
}

/// Work out and save the markers; returns how many episodes got any.
async fn store(catalog: &Catalog, probed: &[Probed], method: Method) -> usize {
    let params = MatchParams::for_method(method);
    let intros = markers::consensus(
        &probed
            .iter()
            .map(|p| (p.ep.title, p.intro.clone()))
            .collect::<Vec<_>>(),
        params,
        markers::INTRO_LEN_MS,
    );
    let tails: Vec<(i64, Fingerprint)> = probed
        .iter()
        .filter_map(|p| p.tail.clone().map(|t| (p.ep.title, t)))
        .collect();
    let shared = markers::consensus(&tails, params, markers::CREDITS_LEN_MS);
    let mut any = 0;
    for p in probed {
        let dur = p.ep.duration_ms;
        let tail_start = (dur - markers::TAIL_WINDOW_MS as i64).max(0);
        let intro = intros
            .get(&p.ep.title)
            .map(|(s, e)| ((*s as i64).max(0), (*e as i64).min(dur)));
        let audio = shared
            .get(&p.ep.title)
            .map(|(s, e)| (tail_start + *s as i64, tail_start + *e as i64));
        let credits = markers::pick_credits(dur, audio, &p.scan);
        let source = credits.map(|c| c.1).unwrap_or("audio");
        if intro.is_some() || credits.is_some() {
            any += 1;
        }
        let r = sqlx::query(
            "INSERT INTO media_markers (title_id, intro_start_ms, intro_end_ms, credits_start_ms, source, file_duration_ms) VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (title_id) DO UPDATE SET intro_start_ms = EXCLUDED.intro_start_ms, intro_end_ms = EXCLUDED.intro_end_ms,
                 credits_start_ms = EXCLUDED.credits_start_ms, source = EXCLUDED.source, file_duration_ms = EXCLUDED.file_duration_ms, detected_at = now()
             WHERE media_markers.source <> 'manual'",
        )
        .bind(p.ep.title)
        .bind(intro.map(|i| i.0))
        .bind(intro.map(|i| i.1))
        .bind(credits.map(|c| c.0))
        .bind(source)
        .bind(dur)
        .execute(catalog.pool())
        .await;
        if let Err(e) = r {
            tracing::warn!(title = p.ep.title, "storing markers: {e}");
        }
    }
    any
}

// ---- loudness -----------------------------------------------------------------------------

/// The next file to measure: next-up episodes first, then the newest titles; indexed files only
/// (so the sampled reads are quick).
async fn next_loudness(
    catalog: &Catalog,
) -> Result<Option<(i64, String, String, i64)>, sqlx::Error> {
    sqlx::query_as(&format!(
        "WITH {UPCOMING}
         SELECT f.id, s.name, f.path, f.duration_ms
         FROM files f JOIN sources s ON s.id = f.source_id
         JOIN titles t ON t.id = f.title_id AND t.kind IN ('movie', 'episode')
         LEFT JOIN upcoming u ON u.id = t.id
         JOIN index_entries ie ON ie.file_id = f.id AND ie.kind = 'open_index'
         WHERE f.state = 'available' AND f.duration_ms > 120000
           AND NOT EXISTS (SELECT 1 FROM file_loudness l WHERE l.file_id = f.id AND (l.error IS NULL OR l.measured_at > now() - interval '7 days'))
         ORDER BY u.rn NULLS LAST, u.last_played DESC NULLS LAST, t.added_at DESC, f.id
         LIMIT 1"
    ))
    .fetch_optional(catalog.pool())
    .await
}

async fn loudness_loop(
    catalog: Catalog,
    backend: Arc<LoopbackBackend>,
    s: Arc<Settings>,
    tasks: Arc<Tasks>,
    mut lane: Lane,
) {
    tracing::info!(
        ceiling = ?s.loudness_per_hour,
        "volume levelling (loudness) enabled"
    );
    tokio::time::sleep(Duration::from_secs(180)).await;
    let mut interrupts = Interrupts::default();
    loop {
        lane.wait_turn(None, false).await;
        let (file, source, path, duration_ms) = match next_loudness(&catalog).await {
            Ok(Some(c)) => c,
            Ok(None) => {
                lane.idle();
                tokio::time::sleep(Duration::from_secs(600)).await;
                continue;
            }
            Err(e) => {
                tracing::warn!("loudness: {e}");
                tokio::time::sleep(Duration::from_secs(600)).await;
                continue;
            }
        };
        lane.wait_turn(Some(&source), false).await;
        tasks.start("loudness");
        let url = crate::playback::background_url(backend.loopback_url(&source, &path));
        let job = tachyon_analysis::loudness::measure(&s.ffmpeg, &url, duration_ms as u64);
        let r = match lane.run(Some(&source), job).await {
            Some(r) => {
                interrupts.clear();
                r
            }
            None => {
                tasks.finish("loudness", format!("{path}: stopped to give way"));
                if !interrupts.hit(file) {
                    continue;
                }
                interrupts.clear();
                Err(anyhow::anyhow!(
                    "cut short too many times; tried again later"
                ))
            }
        };
        let (lufs, peak, err) = match &r {
            Ok(l) => (
                Some(l.integrated_lufs as f32),
                Some(l.true_peak_db as f32),
                None,
            ),
            Err(e) => (None, None, Some(e.to_string())),
        };
        let outcome = match &err {
            None => Outcome::Ok,
            Some(e) => lane.classify(Some(&source), e),
        };
        lane.done(Some(&source), outcome);
        let _ = sqlx::query(
            "INSERT INTO file_loudness (file_id, integrated_lufs, true_peak_db, error) VALUES ($1, $2, $3, $4)
             ON CONFLICT (file_id) DO UPDATE SET integrated_lufs = $2, true_peak_db = $3, error = $4, measured_at = now()",
        )
        .bind(file)
        .bind(lufs)
        .bind(peak)
        .bind(&err)
        .execute(catalog.pool())
        .await;
        tasks.finish(
            "loudness",
            match (&r, &err) {
                (Ok(l), _) => format!(
                    "{path}: {:.1} LUFS, peak {:.1} dBTP",
                    l.integrated_lufs, l.true_peak_db
                ),
                (_, Some(e)) => format!("{path}: {e}"),
                _ => String::new(),
            },
        );
    }
}

#[cfg(test)]
mod kept_tests {
    use super::*;

    fn read(title: i64, url: &str) -> Probed {
        Probed {
            ep: Ep {
                title,
                source: "dav".into(),
                url: url.into(),
                duration_ms: 1_300_000,
            },
            intro: Fingerprint {
                frames: vec![],
                frame_ms: 0.0,
            },
            tail: None,
            scan: Default::default(),
        }
    }

    #[test]
    fn an_episode_read_before_a_season_was_cut_short_is_not_read_again() {
        let mut k = Kept::default();
        k.keep(vec![read(1, "a.mkv"), read(2, "b.mkv")]);
        assert!(k.take(&read(1, "a.mkv").ep).is_some());
        assert!(k.take(&read(1, "a.mkv").ep).is_none(), "handed out once");
        assert!(
            k.take(&read(2, "better.mkv").ep).is_none(),
            "another file of the episode is read for itself"
        );
        assert!(k.take(&read(3, "c.mkv").ep).is_none());
    }

    #[test]
    fn only_so_many_are_kept() {
        let mut k = Kept::default();
        k.keep((0..200).map(|i| read(i, "x")).collect());
        assert_eq!(k.whole.len(), Kept::MOST);
        assert!(k.take(&read(199, "x").ep).is_some(), "the newest stay");
    }

    /// ffmpeg that counts its runs and gives a second of sound, or stops for good on the run named.
    #[tokio::test]
    async fn an_episode_cut_short_goes_on_where_it_was() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("tachyon-parts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("ffmpeg");
        let d = dir.display();
        std::fs::write(
            &bin,
            format!("#!/bin/sh\necho x >> {d}/runs\n[ -e {d}/hang ] && [ $(wc -l < {d}/runs) = 2 ] && exec sleep 60\nhead -c 2000000 /dev/urandom\n"),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("hang"), "").unwrap();
        let runs = || {
            std::fs::read_to_string(dir.join("runs"))
                .unwrap()
                .lines()
                .count()
        };
        let ep = read(1, "a.mkv").ep;
        let k = Kept::default();
        let ff = bin.to_string_lossy();
        // the intro is read; the end is cut short
        let cut = tokio::time::timeout(
            Duration::from_secs(3),
            probe_episode(&ff, &ep, Method::Spectral, &k.parts),
        )
        .await;
        assert!(cut.is_err());
        assert_eq!((runs(), k.parts.lock().unwrap().len()), (2, 1));
        std::fs::remove_file(dir.join("hang")).unwrap();
        // the intro is not read again: the end, and the black and silent stretches in it
        assert!(probe_episode(&ff, &ep, Method::Spectral, &k.parts)
            .await
            .is_ok());
        assert_eq!((runs(), k.parts.lock().unwrap().len()), (4, 0));
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use std::str::FromStr;

    /// Two shows whose next episode is equally near: the one watched last goes first, even when the
    /// other was added to the library later. Needs `TACHYON_TEST_DATABASE_URL` (skipped otherwise).
    #[tokio::test]
    async fn the_show_watched_last_goes_first() {
        let Ok(url) = std::env::var("TACHYON_TEST_DATABASE_URL") else {
            eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
            return;
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
            .unwrap();
        let name = format!("tachyon_order_{}", std::process::id());
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&admin)
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(opts.database(&name))
            .await
            .unwrap();
        let cat = Catalog::from_pool(pool);
        cat.migrate().await.unwrap();
        // show, days since it was added, days since its first episode was watched
        sqlx::raw_sql(
            "INSERT INTO sources (name, kind) VALUES ('disk', 'local');
             INSERT INTO users (name, password_hash) VALUES ('u', 'x');
             INSERT INTO profiles (user_id, name) SELECT id, 'p' FROM users;
             DO $$
             DECLARE r record; sh bigint; se bigint; ep bigint; fi bigint; n int;
             BEGIN
               FOR r IN SELECT * FROM (VALUES ('Last night', 300, 1), ('Weeks ago', 1, 30)) v(name, added, seen) LOOP
                 INSERT INTO titles (kind, name, sort_name) VALUES ('show', r.name, r.name) RETURNING id INTO sh;
                 INSERT INTO titles (kind, parent_id, name, sort_name, season_number) VALUES ('season', sh, r.name, r.name, 1) RETURNING id INTO se;
                 FOR n IN 1..3 LOOP
                   INSERT INTO titles (kind, parent_id, name, sort_name, season_number, episode_number, added_at)
                     VALUES ('episode', se, r.name, r.name, 1, n, now() - r.added * interval '1 day') RETURNING id INTO ep;
                   INSERT INTO files (source_id, title_id, path, size, duration_ms)
                     SELECT id, ep, r.name || n, 1000, 1500000 FROM sources RETURNING id INTO fi;
                   INSERT INTO index_entries (file_id, kind, bytes, location) VALUES (fi, 'open_index', 0, 'x');
                   IF n = 1 THEN
                     INSERT INTO watch_state (profile_id, title_id, last_played)
                       SELECT id, ep, now() - r.seen * interval '1 day' FROM profiles;
                   END IF;
                 END LOOP;
               END LOOP;
             END $$;",
        )
        .execute(cat.pool())
        .await
        .unwrap();

        let (season, watched) = next_season(&cat, &[], &[]).await.unwrap().unwrap();
        let first: String = sqlx::query_scalar("SELECT name FROM titles WHERE id = $1")
            .bind(season)
            .fetch_one(cat.pool())
            .await
            .unwrap();
        assert_eq!((first.as_str(), watched), ("Last night", true));
        assert_eq!(
            next_trickplay(&cat).await.unwrap().unwrap().3,
            "Last night1"
        );
        assert_eq!(next_loudness(&cat).await.unwrap().unwrap().2, "Last night1");
        // once that season is done, the other one's turn comes
        let (other, _) = next_season(&cat, &[], &[season]).await.unwrap().unwrap();
        assert_ne!(other, season);

        cat.pool().close().await;
        let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))
            .execute(&admin)
            .await;
    }
}
