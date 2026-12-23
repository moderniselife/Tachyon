use std::collections::{HashMap, HashSet};
use std::ops::AddAssign;
use std::sync::Arc;

use futures::stream::BoxStream;
use futures::{Stream, StreamExt};
use serde_json::Value;
use tachyon_catalog::{
    Catalog, EpisodeKey, FileChange, FileUpsert, LibraryId, MediaQueueItem, SeasonKey, SourceId,
    TitleId, TitleKind, TopLevelKey,
};
use tachyon_release_parser::parse;
use tachyon_source::SourceConfig;
use tokio::sync::Mutex;

use crate::error::{IngestError, Result};
use crate::event::{decode_nats_message, FileEvent, FileEventKind};
use crate::filter::{is_hidden_path, is_video_name, skip_path};
use crate::plan::{plan, EpisodeRef, Plan, TopRef};
use crate::rules::LibraryRules;
use crate::walk::walk_source;

#[derive(Debug, Clone)]
pub struct IngestConfig {
    /// Events per database round (one transaction for the files of a batch).
    pub batch_size: usize,
}

impl Default for IngestConfig {
    fn default() -> Self {
        Self { batch_size: 500 }
    }
}

/// What an ingest run did, counted per event.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IngestStats {
    /// Events seen.
    pub events: u64,
    /// New files.
    pub added: u64,
    /// Files whose size, etag or mtime changed (or that came back): re-probe, cached index dropped.
    pub changed: u64,
    /// Files whose release or title link changed but whose content did not.
    pub relinked: u64,
    /// Files already up to date: nothing written.
    pub unchanged: u64,
    /// Files marked missing.
    pub removed: u64,
    /// Not ingested: not video, hidden, samples, extras, or superseded by a later event for the same path.
    pub skipped: u64,
    /// Stored without a title because the name told us nothing usable.
    pub unmatched: u64,
    /// Events that could not be applied (unknown source).
    pub failed: u64,
    /// Files of music, photo and book libraries (also counted in added, changed, ...); their tags
    /// are read later by the background tagger.
    pub media: u64,
    /// Files of courses libraries (also counted in added, changed, ...).
    pub courses: u64,
}

impl AddAssign for IngestStats {
    fn add_assign(&mut self, o: Self) {
        self.events += o.events;
        self.added += o.added;
        self.changed += o.changed;
        self.relinked += o.relinked;
        self.unchanged += o.unchanged;
        self.removed += o.removed;
        self.skipped += o.skipped;
        self.unmatched += o.unmatched;
        self.failed += o.failed;
        self.media += o.media;
        self.courses += o.courses;
    }
}

#[derive(Clone, Copy)]
struct Cached {
    id: TitleId,
    library: Option<LibraryId>,
}

#[derive(Default)]
struct State {
    sources: HashMap<String, SourceId>,
    rules: Option<Arc<LibraryRules>>,
    movies: HashMap<(String, i32), Cached>,
    shows: HashMap<(String, i32), Cached>,
    seasons: HashMap<(i64, i32), TitleId>,
}

impl State {
    fn clear_titles(&mut self) {
        self.movies.clear();
        self.shows.clear();
        self.seasons.clear();
    }
}

struct Parsed {
    ev: FileEvent,
    release: Value,
    plan: Plan,
    library: Option<LibraryId>,
}

/// Ingests file events into the catalog. Cheap to clone; clones share caches. Calls are
/// serialised, so one ingester never races itself on title creation.
#[derive(Clone)]
pub struct Ingester {
    catalog: Catalog,
    cfg: IngestConfig,
    state: Arc<Mutex<State>>,
}

impl Ingester {
    pub fn new(catalog: Catalog) -> Self {
        Self::with_config(catalog, IngestConfig::default())
    }

    pub fn with_config(catalog: Catalog, cfg: IngestConfig) -> Self {
        Self {
            catalog,
            cfg,
            state: Arc::new(Mutex::new(State::default())),
        }
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Re-read library rules from the catalog (also done on first use). Call after changing libraries.
    pub async fn refresh_libraries(&self) -> Result<()> {
        let libs = self.catalog.libraries().await?;
        let rules = LibraryRules::from_libraries(&libs);
        crate::filter::set_course_files(rules.has_courses());
        self.state.lock().await.rules = Some(Arc::new(rules));
        Ok(())
    }

    /// Forget cached title ids (after titles were deleted or merged behind our back).
    pub async fn clear_cache(&self) {
        self.state.lock().await.clear_titles();
    }

    /// Walk a source (local folder or WebDAV) as a stream of file events.
    pub fn walk_source(&self, cfg: &SourceConfig) -> Result<BoxStream<'static, Result<FileEvent>>> {
        walk_source(cfg)
    }

    /// Decode a NATS JetStream message and ingest it.
    pub async fn ingest_nats_message(&self, subject: &str, payload: &[u8]) -> Result<IngestStats> {
        let ev = decode_nats_message(subject, payload)?;
        self.ingest_events(vec![ev]).await
    }

    /// Ingest a stream of events in batches of `batch_size`.
    pub async fn ingest_stream<S: Stream<Item = FileEvent>>(
        &self,
        events: S,
    ) -> Result<IngestStats> {
        let mut stats = IngestStats::default();
        let mut chunks = Box::pin(events.chunks(self.cfg.batch_size.max(1)));
        while let Some(chunk) = chunks.next().await {
            stats += self.ingest_events(chunk).await?;
        }
        Ok(stats)
    }

    /// Walk a source, ingest everything found and mark files the walk no longer finds as missing.
    /// A folder that could not be listed keeps everything under it; any other walk error keeps
    /// every file. The source must exist in the catalog (by `cfg.name`).
    pub async fn sync_source(&self, cfg: &SourceConfig) -> Result<IngestStats> {
        self.sync_source_paced(cfg, None).await
    }

    /// [`Self::sync_source`] that awaits `pace` before each WebDAV folder listing (to stay out of
    /// the way of streams).
    pub async fn sync_source_paced(
        &self,
        cfg: &SourceConfig,
        pace: Option<crate::walk::Pace>,
    ) -> Result<IngestStats> {
        let source_id = self
            .source_id(&mut *self.state.lock().await, &cfg.name)
            .await?;
        let mut stats = IngestStats::default();
        let mut seen: HashSet<String> = HashSet::new();
        let mut failed_dirs: Vec<String> = Vec::new();
        let mut fatal = 0u64;
        let mut chunks = Box::pin(
            crate::walk::walk_source_all_paced(cfg, pace)?.chunks(self.cfg.batch_size.max(1)),
        );
        while let Some(chunk) = chunks.next().await {
            let mut evs = Vec::with_capacity(chunk.len());
            for item in chunk {
                match item {
                    Ok(e) => {
                        seen.insert(e.path.clone());
                        evs.push(e);
                    }
                    Err(IngestError::Folder { dir, message }) => {
                        tracing::warn!(source = %cfg.name, dir = %dir, error = %message, "folder not listed; keeping its files");
                        failed_dirs.push(dir);
                    }
                    Err(e) => {
                        tracing::warn!(source = %cfg.name, error = %e, "walk error");
                        fatal += 1;
                    }
                }
            }
            stats += self.ingest_events(evs).await?;
        }
        if fatal > 0 || failed_dirs.iter().any(String::is_empty) {
            tracing::warn!(source = %cfg.name, errors = fatal, "walk was incomplete; not marking unseen files missing");
            return Ok(stats);
        }
        let gone: Vec<String> = self
            .catalog
            .available_paths(source_id)
            .await?
            .into_iter()
            .filter(|p| !seen.contains(p) && !under_any(p, &failed_dirs))
            .collect();
        for part in gone.chunks(self.cfg.batch_size.max(1)) {
            stats.removed += self
                .catalog
                .mark_files_missing_batch(source_id, part)
                .await?;
        }
        Ok(stats)
    }

    /// Ingest a batch of events (any sources, any mix of kinds). Per path the last event wins.
    /// Safe to repeat: events that change nothing write nothing.
    pub async fn ingest_events(&self, events: Vec<FileEvent>) -> Result<IngestStats> {
        let mut stats = IngestStats {
            events: events.len() as u64,
            ..Default::default()
        };
        if events.is_empty() {
            return Ok(stats);
        }
        let mut st = self.state.lock().await;
        if st.rules.is_none() {
            let libs = self.catalog.libraries().await?;
            let rules = LibraryRules::from_libraries(&libs);
            crate::filter::set_course_files(rules.has_courses());
            st.rules = Some(Arc::new(rules));
        }
        let rules = st.rules.clone().expect("loaded above");

        let mut by_source: Vec<(String, Vec<FileEvent>)> = Vec::new();
        for ev in events {
            match by_source.iter_mut().find(|(s, _)| *s == ev.source) {
                Some((_, v)) => v.push(ev),
                None => by_source.push((ev.source.clone(), vec![ev])),
            }
        }
        for (source, evs) in by_source {
            let source_id = match self.source_id(&mut st, &source).await {
                Ok(id) => id,
                Err(IngestError::UnknownSource(s)) => {
                    tracing::warn!(source = %s, events = evs.len(), "events for an unknown source dropped");
                    stats.failed += evs.len() as u64;
                    continue;
                }
                Err(e) => return Err(e),
            };
            // last event per path wins; order of first appearance is kept
            let total = evs.len();
            let mut last: HashMap<String, usize> = HashMap::with_capacity(total);
            for (i, e) in evs.iter().enumerate() {
                last.insert(e.path.clone(), i);
            }
            let mut removed = Vec::new();
            let mut upserts = Vec::new();
            let mut media_upserts: Vec<(FileEvent, LibraryId, tachyon_media::MediaKind)> =
                Vec::new();
            let mut course_upserts: Vec<(FileEvent, LibraryId, String)> = Vec::new();
            let mut course_removed: Vec<(LibraryId, String, String)> = Vec::new();
            for (i, mut e) in evs.into_iter().enumerate() {
                if last[&e.path] != i {
                    stats.skipped += 1;
                    continue;
                }
                e.path = crate::filter::clean_path(&e.path);
                if e.kind == FileEventKind::Removed {
                    // only rows that exist change, so any plausible media path may be listed
                    let name = e.path.rsplit('/').next().unwrap_or("");
                    if let Some((lib, root)) = rules.resolve_course(&source, &e.path) {
                        course_removed.push((lib, root, e.path.clone()));
                    }
                    if !skip_path(&e.path)
                        || (!is_hidden_path(&e.path)
                            && (tachyon_media::kinds::is_any_media(name)
                                || crate::courses::is_resource_name(name)))
                    {
                        removed.push(e.path);
                    } else {
                        stats.skipped += 1;
                    }
                } else if let Some((lib, root)) = rules.resolve_course(&source, &e.path) {
                    // Everything in a courses library is read as a course: never parsed as a film
                    // or show, so it never goes to TMDB or to Review.
                    let name = e.path.rsplit('/').next().unwrap_or("");
                    if is_hidden_path(&e.path) || !crate::courses::is_course_file(name) {
                        stats.skipped += 1;
                    } else {
                        course_upserts.push((e, lib, root));
                    }
                } else if let Some((lib, kind)) = media_of(&rules, &source, &e.path) {
                    media_upserts.push((e, lib, kind));
                } else if skip_path(&e.path) {
                    stats.skipped += 1;
                } else {
                    upserts.push(e);
                }
            }
            for part in removed.chunks(self.cfg.batch_size.max(1)) {
                stats.removed += self
                    .catalog
                    .mark_files_missing_batch(source_id, part)
                    .await?;
            }
            if !course_upserts.is_empty() || !course_removed.is_empty() {
                stats += self
                    .process_courses(source_id, &source, &rules, &course_upserts, &course_removed)
                    .await?;
            }
            let mut it = upserts.into_iter().peekable();
            while it.peek().is_some() {
                let chunk: Vec<FileEvent> = it.by_ref().take(self.cfg.batch_size.max(1)).collect();
                let parsed = parse_chunk(chunk, source.clone(), rules.clone()).await;
                let (mut kept, mut extras) = (Vec::with_capacity(parsed.len()), Vec::new());
                for p in parsed {
                    if p.plan == Plan::Extra {
                        extras.push(p.ev.path);
                    } else {
                        kept.push(p);
                    }
                }
                stats.skipped += extras.len() as u64;
                // Bonus material ingested before the parser knew it was bonus material: take it
                // out of the catalog now (a no-op for paths that were never in it).
                if !extras.is_empty() {
                    self.catalog
                        .mark_files_missing_batch(source_id, &extras)
                        .await?;
                }
                let mut attempt = 0u32;
                let part = loop {
                    match self.process_chunk(&mut st, source_id, &kept).await {
                        Ok(s) => break s,
                        Err(IngestError::Catalog(tachyon_catalog::Error::Db(e))) if attempt < 5 => {
                            attempt += 1;
                            // Two ingesters writing the same titles at once can deadlock; Postgres
                            // cancels one, which simply goes again after a short, uneven pause.
                            // Anything else is most likely a cached title id that no longer
                            // exists, so the cache starts clean.
                            if tachyon_catalog::is_contention(&e) {
                                tracing::debug!(error = %e, attempt, "chunk hit a lock conflict; retrying");
                                let jitter = u64::from(
                                    std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.subsec_nanos())
                                        .unwrap_or(0),
                                ) % 40;
                                tokio::time::sleep(std::time::Duration::from_millis(
                                    20 * u64::from(attempt) + jitter,
                                ))
                                .await;
                            } else {
                                tracing::warn!(error = %e, "chunk failed; clearing title cache and retrying");
                                st.clear_titles();
                                if attempt > 1 {
                                    return Err(IngestError::Catalog(tachyon_catalog::Error::Db(
                                        e,
                                    )));
                                }
                            }
                        }
                        // A cached show or season that was merged away meanwhile: start clean once.
                        Err(IngestError::Catalog(tachyon_catalog::Error::NotFound(what)))
                            if attempt == 0 =>
                        {
                            attempt += 1;
                            tracing::warn!("chunk refers to a {what} that no longer exists; clearing title cache and retrying");
                            st.clear_titles();
                        }
                        Err(e) => return Err(e),
                    }
                };
                stats += part;
            }
            for part in media_upserts.chunks(self.cfg.batch_size.max(1)) {
                stats += self.process_media(source_id, part).await?;
            }
        }
        Ok(stats)
    }

    /// Files of music, photo and book libraries: stored like any file (no title, `release.media`
    /// says what they are, which keeps them out of the video probe and index queues) and put on
    /// the tagging queue. Their tags are read later, never during ingest.
    async fn process_media(
        &self,
        source: SourceId,
        items: &[(FileEvent, LibraryId, tachyon_media::MediaKind)],
    ) -> Result<IngestStats> {
        let mut stats = IngestStats {
            media: items.len() as u64,
            ..Default::default()
        };
        let files: Vec<FileUpsert> = items
            .iter()
            .map(|(e, _, kind)| FileUpsert {
                path: e.path.clone(),
                size: e.size.map(|s| s as i64),
                etag: e.etag.clone(),
                mtime: e.mtime,
                release: serde_json::json!({ "media": kind.as_str() }),
                title_id: None,
            })
            .collect();
        let results = self.catalog.upsert_files_batch(source, &files).await?;
        let (mut fresh, mut known) = (Vec::new(), Vec::new());
        for (r, (_, lib, kind)) in results.iter().zip(items) {
            match r.change {
                FileChange::Added => stats.added += 1,
                FileChange::Changed => stats.changed += 1,
                FileChange::Relinked => stats.relinked += 1,
                FileChange::Unchanged => stats.unchanged += 1,
            }
            let item = MediaQueueItem {
                file_id: r.id,
                source_id: source,
                library_id: *lib,
                kind: kind.as_str().to_string(),
                path: r.path.clone(),
            };
            if matches!(r.change, FileChange::Added | FileChange::Changed) {
                fresh.push(item);
            } else {
                known.push(item);
            }
        }
        self.catalog.queue_media_files(&fresh, true).await?;
        // files that were ingested before (or whose library was recreated) but never queued
        self.catalog.queue_media_files(&known, false).await?;
        Ok(stats)
    }

    /// Files of courses libraries: stored without a title, then the courses they are in are
    /// rebuilt from every file under their folder (so the order of arrival does not matter).
    async fn process_courses(
        &self,
        source: SourceId,
        source_name: &str,
        rules: &LibraryRules,
        items: &[(FileEvent, LibraryId, String)],
        removed: &[(LibraryId, String, String)],
    ) -> Result<IngestStats> {
        let mut stats = IngestStats {
            courses: items.len() as u64,
            ..Default::default()
        };
        let files: Vec<FileUpsert> = items
            .iter()
            .map(|(e, _, _)| {
                let name = e.path.rsplit('/').next().unwrap_or("");
                FileUpsert {
                    path: e.path.clone(),
                    size: e.size.map(|s| s as i64),
                    etag: e.etag.clone(),
                    mtime: e.mtime,
                    release: if is_video_name(name) {
                        serde_json::json!({ "course": true })
                    } else {
                        // not a video: out of the probe and index queues
                        serde_json::json!({ "course": true, "media": "resource" })
                    },
                    title_id: None,
                }
            })
            .collect();
        for r in self.catalog.upsert_files_batch(source, &files).await? {
            match r.change {
                FileChange::Added => stats.added += 1,
                FileChange::Changed => stats.changed += 1,
                FileChange::Relinked => stats.relinked += 1,
                FileChange::Unchanged => stats.unchanged += 1,
            }
        }
        // which courses to rebuild: the folder under the library's own folder holds them
        let mut dirty: Vec<(LibraryId, String, String, Vec<String>)> = Vec::new();
        let touched = items
            .iter()
            .map(|(e, l, r)| (l, r, &e.path))
            .chain(removed.iter().map(|(l, r, p)| (l, r, p)));
        for (lib, root, path) in touched {
            let top = top_folder(root, path);
            match dirty
                .iter_mut()
                .find(|(l, r, t, _)| l == lib && r == root && *t == top)
            {
                Some(d) => d.3.push(path.clone()),
                None => dirty.push((*lib, root.clone(), top, vec![path.clone()])),
            }
        }
        for (lib, root, top, changed) in dirty {
            self.rebuild_courses(source, source_name, rules, lib, &root, &top, Some(&changed))
                .await?;
        }
        Ok(stats)
    }

    /// Rebuilds the courses under `top` (a folder of the library that starts at `root`): the ones
    /// that have one of the `changed` files, or all of them with `None`. Returns how many.
    #[allow(clippy::too_many_arguments)]
    async fn rebuild_courses(
        &self,
        source: SourceId,
        source_name: &str,
        rules: &LibraryRules,
        lib: LibraryId,
        root: &str,
        top: &str,
        changed: Option<&[String]>,
    ) -> Result<usize> {
        let files: Vec<(String, i64)> = self
            .catalog
            .course_files_under(source, top)
            .await?
            .into_iter()
            // a folder inside this one that another library takes is not ours
            .filter(|(p, _)| {
                rules
                    .resolve_course(source_name, p)
                    .is_some_and(|(l, _)| l == lib)
            })
            .collect();
        let hints = self.catalog.course_hints(source).await?;
        // files an admin or the AI put in another course leave their own folder's reading
        let mut files = files;
        let moved: HashMap<&str, &str> = hints
            .strays
            .iter()
            .map(|(p, c)| (p.as_str(), c.as_str()))
            .collect();
        files.retain(|(p, _)| !moved.contains_key(p.as_str()));
        let paths: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
        let mut built = 0;
        for g in crate::courses::group_courses_with(root, &paths, &hints.roots) {
            if let Some(changed) = changed {
                let prefix = format!("{}/", g.root);
                let hit = changed.iter().any(|c| c.starts_with(&prefix))
                    || g.root == root
                        && changed
                            .iter()
                            .any(|c| c.rsplit_once('/').is_some_and(|(d, _)| d == root));
                if !hit {
                    continue;
                }
            }
            let own: Vec<(String, i64)> = g.files.iter().map(|i| files[*i].clone()).collect();
            let sections: Vec<crate::courses::SectionHint> = hints
                .sections
                .iter()
                .filter(|(f, _)| f.eq_ignore_ascii_case(&g.root))
                .flat_map(|(_, l)| l.iter())
                .map(|(title, start)| crate::courses::SectionHint {
                    title: title.clone(),
                    start: start.clone(),
                })
                .collect();
            let mut layout = crate::courses::layout_with(&g.root, &own, &sections);
            let mine: Vec<String> = moved
                .iter()
                .filter(|(_, c)| c.eq_ignore_ascii_case(&g.root))
                .map(|(p, _)| (*p).to_owned())
                .collect();
            if !mine.is_empty() {
                let strays = self.catalog.course_files_at(source, &mine).await?;
                layout.add_strays(&strays);
            }
            if layout.sections.is_empty() {
                continue;
            }
            self.catalog
                .apply_course(&layout.into_spec(source, lib, &g.root))
                .await?;
            built += 1;
        }
        Ok(built)
    }

    /// Reads these folders of a source again (after an admin or the AI changed how they are read).
    /// Each is a course folder, or a folder that holds courses.
    pub async fn rebuild_course_folders(
        &self,
        source: SourceId,
        folders: &[String],
    ) -> Result<usize> {
        let rules = {
            let mut st = self.state.lock().await;
            if st.rules.is_none() {
                let libs = self.catalog.libraries().await?;
                st.rules = Some(Arc::new(LibraryRules::from_libraries(&libs)));
            }
            st.rules.clone().expect("loaded above")
        };
        let Some(src) = self
            .catalog
            .all_sources()
            .await?
            .into_iter()
            .find(|s| s.id == source)
        else {
            return Ok(0);
        };
        let mut built = 0;
        for f in folders {
            // the library is found from a made-up file inside the folder
            let probe = format!("{}/x.mp4", f.trim_end_matches('/'));
            let Some((lib, root)) = rules.resolve_course(&src.name, &probe) else {
                continue;
            };
            built += self
                .rebuild_courses(source, &src.name, &rules, lib, &root, f, None)
                .await?;
        }
        Ok(built)
    }

    /// Turns what a courses library's rules take, as already scanned (movies and shows named
    /// after lessons), into courses, and says which sources still have to be walked once to pick
    /// up the downloads next to the videos (those are not in the catalog until a scan reads them).
    pub async fn convert_course_libraries(&self) -> Result<CourseConversion> {
        let rules = {
            let mut st = self.state.lock().await;
            if st.rules.is_none() {
                let libs = self.catalog.libraries().await?;
                st.rules = Some(Arc::new(LibraryRules::from_libraries(&libs)));
            }
            st.rules.clone().expect("loaded above")
        };
        let mut out = CourseConversion::default();
        let sources = self.catalog.all_sources().await?;
        for (lib, lib_rules) in rules.course_libraries() {
            for rule in &lib_rules {
                let wanted: Vec<&tachyon_catalog::Source> = sources
                    .iter()
                    .filter(|s| rule.sources.is_empty() || rule.sources.contains(&s.name))
                    .collect();
                let prefixes: Vec<String> = if rule.path_prefixes.is_empty() {
                    vec![String::new()]
                } else {
                    rule.path_prefixes.clone()
                };
                for src in wanted {
                    for prefix in &prefixes {
                        let loose = self.catalog.files_outside_courses(src.id, prefix).await?;
                        // the rules, not just this rule, decide (a folder can be another library's)
                        let mine: Vec<&(i64, String, i64)> = loose
                            .iter()
                            .filter(|(_, p, _)| {
                                rules
                                    .resolve_course(&src.name, p)
                                    .is_some_and(|(l, _)| l == lib)
                                    && is_video_name(p.rsplit('/').next().unwrap_or(""))
                                    && !is_hidden_path(p)
                            })
                            .collect();
                        if mine.is_empty() {
                            continue;
                        }
                        let ids: Vec<i64> = mine.iter().map(|f| f.0).collect();
                        self.catalog.mark_course_files(&ids).await?;
                        out.files += ids.len() as u64;
                        if !out.sources.contains(&src.name) {
                            out.sources.push(src.name.clone());
                        }
                        // the whole folder is rebuilt (files read as course files already there too)
                        let root = mine
                            .first()
                            .and_then(|f| rules.resolve_course(&src.name, &f.1))
                            .map(|(_, r)| r)
                            .unwrap_or_default();
                        out.courses += self
                            .rebuild_courses(src.id, &src.name, &rules, lib, &root, &root, None)
                            .await? as u64;
                    }
                }
            }
        }
        Ok(out)
    }

    async fn source_id(&self, st: &mut State, name: &str) -> Result<SourceId> {
        if let Some(id) = st.sources.get(name) {
            return Ok(*id);
        }
        let row = self
            .catalog
            .source_by_name(name)
            .await?
            .ok_or_else(|| IngestError::UnknownSource(name.to_string()))?;
        st.sources.insert(name.to_string(), row.id);
        Ok(row.id)
    }

    /// Resolve titles and upsert the files of one chunk.
    async fn process_chunk(
        &self,
        st: &mut State,
        source: SourceId,
        items: &[Parsed],
    ) -> Result<IngestStats> {
        let mut stats = IngestStats::default();
        if items.is_empty() {
            return Ok(stats);
        }
        let cat = &self.catalog;

        // movies and shows
        let mut movie_reqs: HashMap<(String, i32), (&TopRef, Option<LibraryId>)> = HashMap::new();
        let mut show_reqs: HashMap<(String, i32), (&TopRef, Option<LibraryId>)> = HashMap::new();
        for p in items {
            match &p.plan {
                Plan::Movie(t) => {
                    movie_reqs
                        .entry((t.key.clone(), t.year.unwrap_or(0)))
                        .or_insert((t, p.library));
                }
                Plan::Episode(e) => {
                    show_reqs
                        .entry((e.show.key.clone(), e.show.year.unwrap_or(0)))
                        .or_insert((&e.show, p.library));
                }
                _ => {}
            }
        }
        resolve_top(cat, TitleKind::Movie, &mut st.movies, &movie_reqs, false).await?;
        resolve_top(cat, TitleKind::Show, &mut st.shows, &show_reqs, true).await?;

        // seasons
        let mut season_reqs: HashSet<(i64, i32)> = HashSet::new();
        for p in items {
            if let Plan::Episode(e) = &p.plan {
                season_reqs.insert((show_id(st, e).0, e.season));
            }
        }
        let todo: Vec<(i64, i32)> = season_reqs
            .iter()
            .filter(|k| !st.seasons.contains_key(k))
            .copied()
            .collect();
        if !todo.is_empty() {
            let keys: Vec<SeasonKey> = todo
                .iter()
                .map(|&(s, n)| SeasonKey {
                    show: TitleId(s),
                    number: n,
                })
                .collect();
            let ids = cat.upsert_seasons_batch(&keys).await?;
            for (k, id) in todo.into_iter().zip(ids) {
                st.seasons.insert(k, id);
            }
        }

        // episodes
        let mut ep_keys: Vec<EpisodeKey> = Vec::new();
        let mut ep_seen: HashSet<(i64, i32)> = HashSet::new();
        for p in items {
            if let Plan::Episode(e) = &p.plan {
                let season = st.seasons[&(show_id(st, e).0, e.season)];
                if ep_seen.insert((season.0, e.number)) {
                    ep_keys.push(EpisodeKey {
                        season,
                        number: e.number,
                        absolute_number: e.absolute,
                        name: e.name.clone(),
                        air_date: e.air_date,
                    });
                }
            }
        }
        let ep_ids = cat.upsert_episodes_batch(&ep_keys).await?;
        let episodes: HashMap<(i64, i32), TitleId> = ep_keys
            .iter()
            .zip(ep_ids)
            .map(|(k, id)| ((k.season.0, k.number), id))
            .collect();

        // files
        let mut files = Vec::with_capacity(items.len());
        for p in items {
            let title_id = match &p.plan {
                Plan::Movie(t) => Some(st.movies[&(t.key.clone(), t.year.unwrap_or(0))].id),
                Plan::Episode(e) => {
                    let season = st.seasons[&(show_id(st, e).0, e.season)];
                    Some(episodes[&(season.0, e.number)])
                }
                _ => {
                    stats.unmatched += 1;
                    None
                }
            };
            files.push(FileUpsert {
                path: p.ev.path.clone(),
                size: p.ev.size.map(|s| s as i64),
                etag: p.ev.etag.clone(),
                mtime: p.ev.mtime,
                release: p.release.clone(),
                title_id,
            });
        }
        for r in cat.upsert_files_batch(source, &files).await? {
            match r.change {
                FileChange::Added => stats.added += 1,
                FileChange::Changed => stats.changed += 1,
                FileChange::Relinked => stats.relinked += 1,
                FileChange::Unchanged => stats.unchanged += 1,
            }
        }
        Ok(stats)
    }
}

/// What [`Ingester::convert_course_libraries`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CourseConversion {
    /// Files that were movies or episodes of the old scan and are lessons now.
    pub files: u64,
    pub courses: u64,
    /// Sources to scan once so the downloads next to the videos are picked up.
    pub sources: Vec<String>,
}

/// The folder a file's course is looked for in: the one directly under the library's folder
/// (`misc/edu/Python/...` is `misc/edu/Python`); a file straight in the library's folder gives
/// that folder.
fn top_folder(root: &str, path: &str) -> String {
    let n = root.split('/').filter(|s| !s.is_empty()).count();
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segs.len() > n + 1 {
        segs[..=n].join("/")
    } else {
        root.to_owned()
    }
}

/// The library and media kind of a file when it belongs to a music, photo or book library.
fn media_of(
    rules: &LibraryRules,
    source: &str,
    path: &str,
) -> Option<(LibraryId, tachyon_media::MediaKind)> {
    let (lib, lk) = rules.resolve_kind(source, path)?;
    if is_hidden_path(path) {
        return None;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    tachyon_media::kind_for(lk.as_str(), name).map(|k| (lib, k))
}

fn show_id(st: &State, e: &EpisodeRef) -> TitleId {
    st.shows[&(e.show.key.clone(), e.show.year.unwrap_or(0))].id
}

/// Make sure every requested movie/show is in `cache`, finding or creating rows, and give
/// titles without a library the one their rules chose.
///
/// Movies match on `(key, year)` exactly. Shows are looser (`year_fallback`): a request without a
/// year reuses an existing show of that name, and a request with a year reuses a yearless one,
/// since folders and files rarely agree on whether the year is in the name.
async fn resolve_top(
    cat: &Catalog,
    kind: TitleKind,
    cache: &mut HashMap<(String, i32), Cached>,
    reqs: &HashMap<(String, i32), (&TopRef, Option<LibraryId>)>,
    year_fallback: bool,
) -> Result<()> {
    // A cached title from another library is not a hit: resolve again for this library.
    let todo: Vec<&(String, i32)> = reqs
        .iter()
        .filter(|(k, (_, lib))| match cache.get(*k) {
            Some(c) => lib.is_some() && c.library.is_some() && c.library != *lib,
            None => true,
        })
        .map(|(k, _)| k)
        .collect();
    if !todo.is_empty() {
        let mut keys: Vec<String> = todo.iter().map(|k| k.0.clone()).collect();
        keys.sort();
        keys.dedup();
        let rows = cat.find_top_level_by_match_key(kind, &keys).await?;
        let mut create: Vec<TopLevelKey> = Vec::new();
        let mut create_at: Vec<(String, i32)> = Vec::new();
        let mut deferred: Vec<(String, i32)> = Vec::new();
        for (k, y) in todo.iter().map(|t| (&t.0, t.1)) {
            let year = (y != 0).then_some(y);
            // Prefer candidates in the request's library: "One Piece" in Anime and
            // "ONE PIECE (2023)" in Shows are different shows. The year fallback (a yearless
            // folder joining a dated one, or the reverse) only applies inside one library.
            let want_lib = reqs[&(k.clone(), y)].1;
            let same_lib = |r: &&tachyon_catalog::TopLevelRow| {
                want_lib.is_none() || r.library_id.is_none() || r.library_id == want_lib
            };
            let exact =
                |r: &&tachyon_catalog::TopLevelRow| &r.match_key == k && r.year.unwrap_or(0) == y;
            let fallback = || {
                if !year_fallback {
                    None
                } else if year.is_some() {
                    rows.iter()
                        .filter(same_lib)
                        .find(|r| &r.match_key == k && r.year.is_none())
                } else {
                    rows.iter().filter(same_lib).find(|r| &r.match_key == k)
                }
            };
            if let Some(r) = rows.iter().filter(same_lib).find(exact).or_else(fallback) {
                cache.insert(
                    (k.clone(), y),
                    Cached {
                        id: r.id,
                        library: r.library_id,
                    },
                );
                continue;
            }
            // a yearless show that the same chunk also names with a year (same library) joins that one
            let same_chunk_lib = |k2: &String, y2: i32| reqs[&(k2.clone(), y2)].1 == want_lib;
            if year_fallback
                && year.is_none()
                && todo
                    .iter()
                    .any(|(k2, y2)| k2 == k && *y2 != 0 && same_chunk_lib(k2, *y2))
            {
                deferred.push((k.clone(), y));
                continue;
            }
            if let Some(r) = rows.iter().find(exact) {
                cache.insert(
                    (k.clone(), y),
                    Cached {
                        id: r.id,
                        library: r.library_id,
                    },
                );
                continue;
            }
            let (t, lib) = reqs[&(k.clone(), y)];
            create.push(TopLevelKey {
                name: t.name.clone(),
                match_key: k.clone(),
                year,
                library_id: lib,
            });
            create_at.push((k.clone(), y));
        }
        let ids = cat.resolve_top_level_batch(kind, &create).await?;
        for (at, (id, c)) in create_at.into_iter().zip(ids.into_iter().zip(&create)) {
            cache.insert(
                at,
                Cached {
                    id,
                    library: c.library_id,
                },
            );
        }
        for (k, y) in deferred {
            let lib = reqs[&(k.clone(), y)].1;
            let alias = todo
                .iter()
                .filter(|(k2, y2)| *k2 == k && *y2 != 0 && reqs[&(k2.clone(), *y2)].1 == lib)
                .map(|(_, y2)| *y2)
                .min()
                .expect("checked above");
            let c = cache[&(k.clone(), alias)];
            cache.insert((k, y), c);
        }
    }
    // library assignment for titles that have none yet
    let mut assign: HashMap<LibraryId, Vec<TitleId>> = HashMap::new();
    for (k, (_, lib)) in reqs {
        if let (Some(lib), Some(c)) = (lib, cache.get(k)) {
            if c.library.is_none() {
                assign.entry(*lib).or_default().push(c.id);
            }
        }
    }
    for (lib, mut ids) in assign {
        ids.sort();
        ids.dedup();
        cat.assign_library(&ids, lib).await?;
        for c in cache.values_mut() {
            if c.library.is_none() && ids.contains(&c.id) {
                c.library = Some(lib);
            }
        }
    }
    Ok(())
}

/// Parse a chunk of events off the async threads (the regexes are CPU work).
async fn parse_chunk(
    events: Vec<FileEvent>,
    source: String,
    rules: Arc<LibraryRules>,
) -> Vec<Parsed> {
    tokio::task::spawn_blocking(move || {
        events
            .into_iter()
            .map(|ev| {
                let release = parse(&ev.path);
                let plan = plan(&release);
                let library = rules.resolve(&source, &ev.path);
                Parsed {
                    release: release_json(&release),
                    plan,
                    library,
                    ev,
                }
            })
            .collect()
    })
    .await
    .expect("parse task does not panic")
}

/// The release as compact json: unset fields, empty lists and false flags are left out.
fn release_json(r: &tachyon_release_parser::Release) -> Value {
    let mut v = serde_json::to_value(r).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        m.retain(|_, x| {
            !(x.is_null() || x.as_array().is_some_and(Vec::is_empty) || *x == Value::Bool(false))
        });
    }
    v
}

/// Whether `path` is inside one of `dirs` (paths relative to the source root, no trailing slash).
fn under_any(path: &str, dirs: &[String]) -> bool {
    dirs.iter().any(|d| {
        path.len() > d.len() && path.starts_with(d.as_str()) && path.as_bytes()[d.len()] == b'/'
    })
}

#[cfg(test)]
mod under_tests {
    #[test]
    fn under_any_matches_whole_segments() {
        let dirs = vec!["shows/A".to_string()];
        assert!(super::under_any("shows/A/s1/e1.mkv", &dirs));
        assert!(!super::under_any("shows/AB/e1.mkv", &dirs));
        assert!(!super::under_any("shows/A", &dirs));
    }
}
