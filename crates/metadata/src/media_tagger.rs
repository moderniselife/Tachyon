//! The background job that reads tags for music, photos and books.
//!
//! Ingest only lists files and queues them (`media_files`); this worker reads each file's tags
//! through the source client (byte ranges only: see `tachyon_media::RangeReader`), stores them in
//! the kind-specific tables and puts embedded cover art in the [`ArtStore`]. It is budgeted
//! (files per minute, bytes per file, a few workers) and runs only from here, so browsing the
//! catalog never waits on a source.
//!
//! A second, optional job looks missing album and book covers up online
//! ([`run_art_lookups`]; MusicBrainz and Cover Art Archive, Open Library).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use tachyon_catalog::{
    Catalog, MediaTask, NewBook, NewChapter, NewPart, NewPhoto, NewTrack, PartLayout,
};
use tachyon_media::lookup::{Lookup, LookupError};
use tachyon_media::names::{guess_book, guess_from_path, match_key, natural_cmp, sort_name};
use tachyon_media::{
    read_audio, read_comic, read_epub, read_photo, AudioMeta, RangeReader, ReadBudget,
};
use tachyon_source::{Source, SourceError};
use tokio::runtime::Handle;

use crate::art::ArtStore;

#[derive(Debug, Clone)]
pub struct TaggerConfig {
    /// Files tagged at the same time.
    pub workers: usize,
    /// Files per minute over the long run (0 = no limit).
    pub files_per_minute: u32,
    /// Bytes one file may cost to read.
    pub read_budget: u64,
    /// Attempts before a file is given up on.
    pub max_attempts: i32,
}

impl Default for TaggerConfig {
    fn default() -> Self {
        Self {
            workers: 2,
            files_per_minute: 1200,
            read_budget: 16 << 20,
            max_attempts: 3,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TagError {
    #[error("{0}")]
    Msg(String),
    #[error("catalog: {0}")]
    Catalog(#[from] tachyon_catalog::Error),
}

impl From<SourceError> for TagError {
    fn from(e: SourceError) -> Self {
        Self::Msg(e.to_string())
    }
}

const SIDECARS: &[&str] = &[
    "cover.jpg",
    "folder.jpg",
    "front.jpg",
    "cover.png",
    "folder.png",
    "cover.jpeg",
    "albumart.jpg",
];

#[derive(Clone)]
pub struct MediaTagger {
    catalog: Catalog,
    sources: Arc<HashMap<String, Arc<Source>>>,
    art: ArtStore,
    cfg: TaggerConfig,
    /// Folders already searched for a cover image this run.
    sidecars: Arc<Mutex<HashSet<(String, String)>>>,
    /// Folder audiobooks are laid out one part at a time.
    parts: Arc<tokio::sync::Mutex<()>>,
}

fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn ext_of(path: &str) -> String {
    tachyon_media::kinds::extension(file_name(path)).unwrap_or_default()
}

fn nonempty(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

impl MediaTagger {
    pub fn new(
        catalog: Catalog,
        sources: HashMap<String, Arc<Source>>,
        art: ArtStore,
        cfg: TaggerConfig,
    ) -> Self {
        Self {
            catalog,
            sources: Arc::new(sources),
            art,
            cfg,
            sidecars: Default::default(),
            parts: Default::default(),
        }
    }

    /// Tags up to `limit` queued files; returns how many were handled (tagged or failed).
    pub async fn run_once(&self, limit: i64) -> Result<usize, TagError> {
        let tasks = self.catalog.media_pending(limit).await?;
        let n = tasks.len();
        futures::stream::iter(tasks)
            .for_each_concurrent(self.cfg.workers.max(1), |task| async move {
                let id = task.file_id;
                match self.process(&task).await {
                    Ok(()) => {
                        if let Err(e) = self.catalog.media_done(id).await {
                            tracing::warn!(file = id.0, "marking tagged failed: {e}");
                        }
                    }
                    Err(e) => {
                        tracing::warn!(path = %task.path, "tagging failed: {e}");
                        let _ = self
                            .catalog
                            .media_failed(id, &e.to_string(), self.cfg.max_attempts)
                            .await;
                    }
                }
            })
            .await;
        Ok(n)
    }

    /// Works through the queue forever, at most `files_per_minute` files a minute.
    pub async fn run_forever(self) {
        let per_minute = self.cfg.files_per_minute;
        // small batches so the pace stays smooth and a shutdown never loses much
        let batch: i64 = if per_minute == 0 {
            50
        } else {
            i64::from(per_minute.clamp(1, 50))
        };
        loop {
            let started = tokio::time::Instant::now();
            let n = match self.run_once(batch).await {
                Ok(n) => n,
                Err(e) => {
                    tracing::warn!("media tagger: {e}");
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    continue;
                }
            };
            if n == 0 {
                tokio::time::sleep(Duration::from_secs(20)).await;
                continue;
            }
            if per_minute > 0 {
                let want = Duration::from_secs_f64(n as f64 * 60.0 / f64::from(per_minute));
                if let Some(rest) = want.checked_sub(started.elapsed()) {
                    tokio::time::sleep(rest).await;
                }
            }
        }
    }

    fn source(&self, name: &str) -> Result<Arc<Source>, TagError> {
        self.sources
            .get(name)
            .cloned()
            .ok_or_else(|| TagError::Msg(format!("source {name} is not configured")))
    }

    /// Runs a tag reader over the file on a blocking thread.
    async fn with_reader<T: Send + 'static>(
        &self,
        task: &MediaTask,
        f: impl FnOnce(&mut RangeReader) -> T + Send + 'static,
    ) -> Result<T, TagError> {
        let src = self.source(&task.source)?;
        let (path, size, budget, handle) = (
            task.path.clone(),
            task.size.max(0) as u64,
            ReadBudget::new(self.cfg.read_budget),
            Handle::current(),
        );
        tokio::task::spawn_blocking(move || {
            let mut r = RangeReader::new(src, &path, size, budget, handle);
            f(&mut r)
        })
        .await
        .map_err(|e| TagError::Msg(e.to_string()))
    }

    async fn process(&self, task: &MediaTask) -> Result<(), TagError> {
        match task.kind.as_str() {
            "audio" => self.music(task).await,
            "photo" => self.photo(task).await,
            "ebook" => self.ebook(task).await,
            "comic" => self.comic(task).await,
            "audiobook" => self.audiobook(task).await,
            other => Err(TagError::Msg(format!("unknown media kind {other}"))),
        }
    }

    async fn store_cover(&self, bytes: Option<&[u8]>) -> Option<String> {
        let b = bytes.filter(|b| !b.is_empty())?;
        self.art.put(b).await.ok()
    }

    // ---- music ----------------------------------------------------------------------------

    async fn music(&self, task: &MediaTask) -> Result<(), TagError> {
        let meta = match self.with_reader(task, |r| read_audio(r)).await? {
            Ok(m) => m,
            Err(e) => {
                // still list the file, from what its path says; lofty could not read it
                tracing::debug!(path = %task.path, "no tags: {e}");
                AudioMeta {
                    codec: ext_of(&task.path),
                    ..Default::default()
                }
            }
        };
        if tachyon_media::kinds::looks_like_audiobook(meta.genre.as_deref(), &task.path) {
            // spoken books belong with the audiobooks (in a books library, where the apps look
            // for them), not among the albums; with no books library they stay where they are
            if let Some(lib) = self.catalog.books_library().await? {
                self.catalog.drop_music_track(task.file_id.0).await?;
                return self.audiobook_in(task, lib).await;
            }
        }
        let g = guess_from_path(&task.path);
        let title = nonempty(meta.title.as_deref()).unwrap_or_else(|| g.title.clone());
        let album = nonempty(meta.album.as_deref())
            .or_else(|| g.album.clone())
            .unwrap_or_else(|| "Unknown Album".into());
        let artist = nonempty(meta.album_artist.as_deref())
            .or_else(|| meta.compilation.then(|| "Various Artists".to_string()))
            .or_else(|| nonempty(meta.artist.as_deref()))
            .or_else(|| g.artist.clone())
            .unwrap_or_else(|| "Unknown Artist".into());
        let track_artist =
            nonempty(meta.artist.as_deref()).filter(|a| match_key(a) != match_key(&artist));
        let cover_key = self
            .store_cover(meta.cover.as_ref().map(|c| c.bytes.as_slice()))
            .await;
        let t = NewTrack {
            file_id: task.file_id.0,
            library_id: task.library_id.0,
            artist_key: match_key(&artist),
            artist_sort: sort_name(&artist),
            artist,
            album_key: match_key(&album),
            album_sort: sort_name(&album),
            album,
            title,
            track_artist,
            disc: meta.disc.or(g.disc).unwrap_or(1).max(1) as i32,
            track: meta.track.or(g.track).map(|n| n as i32),
            duration_ms: meta.duration_ms.map(|d| d as i64),
            codec: Some(meta.codec.clone()).filter(|c| !c.is_empty()),
            bitrate_kbps: meta.bitrate_kbps.map(|v| v as i32),
            sample_rate: meta.sample_rate.map(|v| v as i32),
            channels: meta.channels.map(i32::from),
            bit_depth: meta.bit_depth.map(i32::from),
            genre: meta.genre.clone(),
            year: meta.year,
            compilation: meta.compilation,
            rg_track_gain: meta.rg_track_gain,
            rg_track_peak: meta.rg_track_peak,
            rg_album_gain: meta.rg_album_gain,
            rg_album_peak: meta.rg_album_peak,
            encoder_delay: meta.encoder_delay.map(|v| v as i32),
            encoder_padding: meta.encoder_padding.map(|v| v as i32),
            lyrics: meta.lyrics.clone(),
            mbid_album: meta.mbid_release.clone(),
            mbid_track: meta.mbid_track.clone(),
            cover_key: cover_key.clone(),
        };
        let album_id = self.catalog.store_track(&t).await?;
        if cover_key.is_none() {
            self.folder_art(task, album_id).await;
        }
        Ok(())
    }

    /// `cover.jpg` and friends next to the track, for an album that still has no art.
    async fn folder_art(&self, task: &MediaTask, album: i64) {
        let dir = parent_dir(&task.path).to_string();
        if !self
            .sidecars
            .lock()
            .unwrap()
            .insert((task.source.clone(), dir.clone()))
        {
            return;
        }
        let has: Option<Option<String>> =
            sqlx::query_scalar("SELECT art_key FROM music_albums WHERE id = $1")
                .bind(album)
                .fetch_optional(self.catalog.pool())
                .await
                .ok()
                .flatten();
        if has.flatten().is_some() {
            return;
        }
        let Ok(src) = self.source(&task.source) else {
            return;
        };
        for name in SIDECARS {
            let path = if dir.is_empty() {
                (*name).to_string()
            } else {
                format!("{dir}/{name}")
            };
            match src.read(&path, 0, 12 << 20).await {
                Ok(b) if !b.is_empty() => {
                    if let Some(key) = self.store_cover(Some(&b)).await {
                        let _ = sqlx::query(
                            "UPDATE music_albums SET art_key = COALESCE(art_key, $2) WHERE id = $1",
                        )
                        .bind(album)
                        .bind(&key)
                        .execute(self.catalog.pool())
                        .await;
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    // ---- photos ---------------------------------------------------------------------------

    async fn photo(&self, task: &MediaTask) -> Result<(), TagError> {
        let meta = match self.with_reader(task, |r| read_photo(r)).await? {
            Ok(m) => m,
            Err(e) => {
                tracing::debug!(path = %task.path, "no exif: {e}");
                tachyon_media::PhotoMeta {
                    orientation: 1,
                    ..Default::default()
                }
            }
        };
        let taken = meta
            .taken_at
            .or(task.mtime)
            .unwrap_or_else(chrono::Utc::now);
        self.catalog
            .store_photo(&NewPhoto {
                file_id: task.file_id.0,
                library_id: task.library_id.0,
                taken_at: taken,
                taken_exif: meta.taken_at.is_some(),
                folder: parent_dir(&task.path).to_string(),
                camera_make: meta.camera_make,
                camera_model: meta.camera_model,
                lens: meta.lens,
                iso: meta.iso.map(|v| v as i32),
                f_number: meta.f_number,
                exposure: meta.exposure,
                focal_length: meta.focal_length,
                latitude: meta.latitude,
                longitude: meta.longitude,
                altitude: meta.altitude,
                width: meta.width.map(|v| v as i32),
                height: meta.height.map(|v| v as i32),
                orientation: i16::from(meta.orientation),
                exif: meta.extra,
            })
            .await?;
        Ok(())
    }

    // ---- books ----------------------------------------------------------------------------

    async fn ebook(&self, task: &MediaTask) -> Result<(), TagError> {
        let (guess_title, guess_author) = guess_book(&task.path);
        let mut book = NewBook {
            library_id: task.library_id.0,
            kind: "ebook".into(),
            ident: task.path.clone(),
            title: guess_title.clone(),
            author: guess_author,
            format: ext_of(&task.path),
            meta: serde_json::json!({}),
            ..Default::default()
        };
        if book.format == "epub" {
            match self.with_reader(task, |r| read_epub(r)).await? {
                Ok(m) => {
                    if let Some(t) = nonempty(m.title.as_deref()) {
                        book.title = t;
                    }
                    if !m.authors.is_empty() {
                        book.author = Some(m.authors.join(", "));
                    }
                    book.series = m.series;
                    book.series_index = m.series_index;
                    book.language = m.language;
                    book.publisher = m.publisher;
                    book.year = m.year;
                    book.isbn = m.isbn;
                    book.description = m.description;
                    book.art_key = self.store_cover(m.cover.as_deref()).await;
                }
                Err(e) => tracing::debug!(path = %task.path, "epub unreadable: {e}"),
            }
        }
        book.sort_title = sort_name(&book.title);
        self.catalog.store_book(&book, task.file_id.0, None).await?;
        Ok(())
    }

    async fn comic(&self, task: &MediaTask) -> Result<(), TagError> {
        let (guess_title, _) = guess_book(&task.path);
        let stem = file_name(&task.path)
            .rsplit_once('.')
            .map_or(file_name(&task.path), |(s, _)| s)
            .to_string();
        let mut book = NewBook {
            library_id: task.library_id.0,
            kind: "comic".into(),
            ident: task.path.clone(),
            title: guess_title,
            format: ext_of(&task.path),
            meta: serde_json::json!({}),
            ..Default::default()
        };
        // "Saga/Saga 012.cbz": the folder is the series, the trailing number the issue
        let folder = parent_dir(&task.path);
        if !folder.is_empty() {
            book.series = Some(file_name(folder).to_string());
        }
        book.series_index = trailing_number(&stem);
        if book.format == "cbz" {
            match self.with_reader(task, |r| read_comic(r)).await? {
                Ok(m) => {
                    if let Some(t) = nonempty(m.title.as_deref()) {
                        book.title = t;
                    }
                    if m.series.is_some() {
                        book.series = m.series;
                        book.series_index = m.number.or(book.series_index);
                    }
                    book.author = m.writer;
                    book.year = m.year;
                    book.publisher = m.publisher;
                    book.language = m.language;
                    book.description = m.summary;
                    book.pages = Some(m.pages.len() as i32);
                    let pages: Vec<&String> = m.pages.iter().take(5000).collect();
                    book.meta = serde_json::json!({ "pages": pages });
                    book.art_key = self.store_cover(m.cover.as_deref()).await;
                }
                Err(e) => tracing::debug!(path = %task.path, "cbz unreadable: {e}"),
            }
        }
        book.sort_title = sort_name(&book.title);
        self.catalog.store_book(&book, task.file_id.0, None).await?;
        Ok(())
    }

    async fn audiobook(&self, task: &MediaTask) -> Result<(), TagError> {
        self.audiobook_in(task, task.library_id.0).await
    }

    /// Files an audiobook (a single M4B, or one part of a folder) in books library `library`.
    async fn audiobook_in(&self, task: &MediaTask, library: i64) -> Result<(), TagError> {
        let ext = ext_of(&task.path);
        let single = tachyon_media::kinds::AUDIOBOOK_EXTENSIONS.contains(&ext.as_str());
        let size = task.size.max(0) as u64;
        let (meta, chapters) = self
            .with_reader(task, move |r| {
                let meta = read_audio(&mut *r);
                let chapters = if single {
                    tachyon_media::mp4chapters::read_chapters(r, size)
                } else {
                    Vec::new()
                };
                (meta, chapters)
            })
            .await?;
        let meta = meta.unwrap_or_else(|e| {
            tracing::debug!(path = %task.path, "no tags: {e}");
            AudioMeta {
                codec: ext.clone(),
                ..Default::default()
            }
        });
        let (name_title, name_author) = guess_book(&task.path);
        let cover = self
            .store_cover(meta.cover.as_ref().map(|c| c.bytes.as_slice()))
            .await;
        let author = nonempty(meta.album_artist.as_deref())
            .or_else(|| nonempty(meta.artist.as_deref()))
            .or(name_author);

        if single {
            let title = nonempty(meta.album.as_deref())
                .or_else(|| nonempty(meta.title.as_deref()))
                .unwrap_or(name_title);
            let dur = meta.duration_ms.map(|d| d as i64);
            let book = NewBook {
                library_id: library,
                kind: "audiobook".into(),
                ident: task.path.clone(),
                sort_title: sort_name(&title),
                title,
                author,
                format: ext,
                duration_ms: dur,
                year: meta.year,
                description: None,
                art_key: cover,
                meta: serde_json::json!({}),
                chapters: chapters
                    .into_iter()
                    .map(|c| NewChapter {
                        title: c.title,
                        start_ms: c.start_ms as i64,
                    })
                    .collect(),
                ..Default::default()
            };
            self.catalog.store_book(&book, task.file_id.0, dur).await?;
            return Ok(());
        }

        // a part of a folder audiobook
        let folder = parent_dir(&task.path);
        let ident = if folder.is_empty() {
            task.path.clone()
        } else {
            folder.to_string()
        };
        let g = guess_from_path(&task.path);
        // a release folder ("Author-Book_Title-Unabridged-MP3") names both the book and its author
        let (folder_author, folder_title, _) = if folder.is_empty() {
            (None, name_title.clone(), None)
        } else {
            tachyon_media::names::tidy_release(file_name(folder))
        };
        let author = author.or(folder_author);
        let title = nonempty(meta.album.as_deref()).unwrap_or(folder_title);
        let book = NewBook {
            library_id: library,
            kind: "audiobook".into(),
            ident,
            sort_title: sort_name(&title),
            title,
            author,
            format: ext,
            year: meta.year,
            art_key: cover,
            meta: serde_json::json!({}),
            ..Default::default()
        };
        let part = NewPart {
            file_id: task.file_id.0,
            title: Some(nonempty(meta.title.as_deref()).unwrap_or_else(|| g.title.clone())),
            duration_ms: meta.duration_ms.map(|d| d as i64),
            track: meta.track.or(g.track).map(|n| n as i32),
        };
        let _one_at_a_time = self.parts.lock().await;
        let id = self.catalog.store_audiobook_part(&book, &part).await?;
        self.layout_audiobook(id).await?;
        Ok(())
    }

    /// Orders a folder audiobook's parts (track number, then natural file name) and gives each a
    /// start on the book's timeline and a chapter.
    async fn layout_audiobook(&self, book: i64) -> Result<(), TagError> {
        let mut parts = self.catalog.audiobook_parts(book).await?;
        parts.sort_by(|a, b| match (a.track, b.track) {
            (Some(x), Some(y)) if x != y => x.cmp(&y),
            _ => natural_cmp(&a.path, &b.path),
        });
        let (mut at, mut layout, mut chapters) = (0i64, Vec::new(), Vec::new());
        for (i, p) in parts.iter().enumerate() {
            layout.push(PartLayout {
                file_id: p.file_id,
                ord: i as i32,
                start_ms: at,
            });
            chapters.push(NewChapter {
                title: p.title.clone().unwrap_or_else(|| format!("Part {}", i + 1)),
                start_ms: at,
            });
            at += p.duration_ms.unwrap_or(0);
        }
        self.catalog
            .apply_audiobook_layout(book, &layout, &chapters, at)
            .await?;
        Ok(())
    }
}

/// The number a name ends with: "Saga 012" -> 12, "Issue 3.5" -> 3.5.
fn trailing_number(s: &str) -> Option<f32> {
    let t = s.trim_end();
    let start = t
        .rfind(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map_or(0, |i| i + 1);
    t[start..].trim_matches('.').parse().ok()
}

/// Looks covers up online for albums and books that have none (once each). Returns how many
/// were found. `Err(Offline)` means stop and try much later.
pub async fn run_art_lookups(
    catalog: &Catalog,
    art: &ArtStore,
    lookup: &Lookup,
    limit: i64,
) -> Result<usize, LookupError> {
    let mut found = 0;
    let db = |e: tachyon_catalog::Error| LookupError::Other(e.to_string());
    for a in catalog.albums_wanting_art(limit).await.map_err(db)? {
        let Some(artist) = a.by.as_deref() else {
            continue;
        };
        match lookup.album_cover(artist, &a.title).await {
            Ok(Some((mbid, bytes))) => match art.put(&bytes).await {
                Ok(key) => {
                    catalog
                        .set_album_art(a.id, Some(&key), Some(&mbid))
                        .await
                        .map_err(db)?;
                    found += 1;
                }
                Err(_) => catalog
                    .set_album_art(a.id, None, Some(&mbid))
                    .await
                    .map_err(db)?,
            },
            Ok(None) => catalog.set_album_art(a.id, None, None).await.map_err(db)?,
            Err(e @ LookupError::Offline(_)) => return Err(e),
            Err(e) => {
                tracing::debug!("album art lookup: {e}");
                catalog.set_album_art(a.id, None, None).await.map_err(db)?;
            }
        }
    }
    for b in catalog.books_wanting_art(limit).await.map_err(db)? {
        match lookup.book_cover(&b.title, b.by.as_deref()).await {
            Ok(Some(bytes)) => match art.put(&bytes).await {
                Ok(key) => {
                    catalog.set_book_art(b.id, Some(&key)).await.map_err(db)?;
                    found += 1;
                }
                Err(_) => catalog.set_book_art(b.id, None).await.map_err(db)?,
            },
            Ok(None) => catalog.set_book_art(b.id, None).await.map_err(db)?,
            Err(e @ LookupError::Offline(_)) => return Err(e),
            Err(e) => {
                tracing::debug!("book cover lookup: {e}");
                catalog.set_book_art(b.id, None).await.map_err(db)?;
            }
        }
    }
    Ok(found)
}

/// Runs [`run_art_lookups`] forever: a few per round, sleeping a long while when offline.
pub async fn lookup_forever(catalog: Catalog, art: ArtStore, lookup: Lookup) {
    loop {
        match run_art_lookups(&catalog, &art, &lookup, 5).await {
            Ok(_) => tokio::time::sleep(Duration::from_secs(30)).await,
            Err(LookupError::Offline(e)) => {
                tracing::info!("online art lookups paused (offline): {e}");
                tokio::time::sleep(Duration::from_secs(1800)).await;
            }
            Err(e) => {
                tracing::warn!("online art lookups: {e}");
                tokio::time::sleep(Duration::from_secs(300)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailing_numbers() {
        assert_eq!(trailing_number("Saga 012"), Some(12.0));
        assert_eq!(trailing_number("Issue 3.5"), Some(3.5));
        assert_eq!(trailing_number("Saga"), None);
    }
}
