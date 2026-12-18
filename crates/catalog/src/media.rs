//! Writes for music, photos and books, and the tag-reading queue (`media_files`).
//! Reads for the API live next to its routes; see migration `0500_media_types.sql`.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::FromRow;

use crate::catalog::Catalog;
use crate::error::Result;
use crate::model::{FileId, LibraryId, SourceId};

/// A file waiting for its tags to be read.
#[derive(Debug, Clone, FromRow)]
pub struct MediaTask {
    pub file_id: FileId,
    pub source_id: SourceId,
    pub source: String,
    pub library_id: LibraryId,
    pub kind: String,
    pub path: String,
    pub size: i64,
    pub mtime: Option<DateTime<Utc>>,
    pub attempts: i32,
}

/// A file to put on the tagging queue.
#[derive(Debug, Clone)]
pub struct MediaQueueItem {
    pub file_id: FileId,
    pub source_id: SourceId,
    pub library_id: LibraryId,
    /// `audio`, `photo`, `ebook`, `comic` or `audiobook`.
    pub kind: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaProgress {
    pub pending: i64,
    pub done: i64,
    pub failed: i64,
}

/// One tagged audio file.
#[derive(Debug, Clone, Default)]
pub struct NewTrack {
    pub file_id: i64,
    pub library_id: i64,
    pub artist: String,
    pub artist_key: String,
    pub artist_sort: String,
    pub album: String,
    pub album_key: String,
    pub album_sort: String,
    pub title: String,
    pub track_artist: Option<String>,
    pub disc: i32,
    pub track: Option<i32>,
    pub duration_ms: Option<i64>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<i32>,
    pub sample_rate: Option<i32>,
    pub channels: Option<i32>,
    pub bit_depth: Option<i32>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub compilation: bool,
    pub rg_track_gain: Option<f32>,
    pub rg_track_peak: Option<f32>,
    pub rg_album_gain: Option<f32>,
    pub rg_album_peak: Option<f32>,
    pub encoder_delay: Option<i32>,
    pub encoder_padding: Option<i32>,
    pub lyrics: Option<String>,
    pub mbid_album: Option<String>,
    pub mbid_track: Option<String>,
    /// Art key (in the artwork store) of the embedded cover; kept when the album has none yet.
    pub cover_key: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewPhoto {
    pub file_id: i64,
    pub library_id: i64,
    pub taken_at: DateTime<Utc>,
    pub taken_exif: bool,
    pub folder: String,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<i32>,
    pub f_number: Option<f32>,
    pub exposure: Option<String>,
    pub focal_length: Option<f32>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub altitude: Option<f32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub orientation: i16,
    pub exif: Value,
}

#[derive(Debug, Clone, Default)]
pub struct NewChapter {
    pub title: String,
    pub start_ms: i64,
}

/// A book (or the book an audiobook part belongs to).
#[derive(Debug, Clone, Default)]
pub struct NewBook {
    pub library_id: i64,
    /// `ebook`, `comic` or `audiobook`.
    pub kind: String,
    /// Identity in the library: the file path, or the folder of an audiobook's parts.
    pub ident: String,
    pub title: String,
    pub sort_title: String,
    pub author: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f32>,
    pub format: String,
    pub pages: Option<i32>,
    pub duration_ms: Option<i64>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub year: Option<i32>,
    pub isbn: Option<String>,
    pub description: Option<String>,
    pub art_key: Option<String>,
    pub meta: Value,
    /// Chapters of a single-file audiobook (M4B).
    pub chapters: Vec<NewChapter>,
}

#[derive(Debug, Clone, Default)]
pub struct NewPart {
    pub file_id: i64,
    pub title: Option<String>,
    pub duration_ms: Option<i64>,
    pub track: Option<i32>,
}

#[derive(Debug, Clone, FromRow)]
pub struct PartRow {
    pub file_id: i64,
    pub path: String,
    pub title: Option<String>,
    pub duration_ms: Option<i64>,
    pub track: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct PartLayout {
    pub file_id: i64,
    pub ord: i32,
    pub start_ms: i64,
}

/// A book still without a cover, for the Open Library lookup.
#[derive(Debug, Clone, FromRow)]
pub struct CoverWanted {
    pub id: i64,
    pub title: String,
    /// Artist for an album, author for a book.
    pub by: Option<String>,
}

impl Catalog {
    // ---- queue ----------------------------------------------------------------------------

    /// Put files on the tagging queue. With `force`, files already tagged go back to pending
    /// (their content changed); without, only files not queued yet are added.
    pub async fn queue_media_files(&self, items: &[MediaQueueItem], force: bool) -> Result<u64> {
        if items.is_empty() {
            return Ok(0);
        }
        let ids: Vec<i64> = items.iter().map(|i| i.file_id.0).collect();
        let sources: Vec<i64> = items.iter().map(|i| i.source_id.0).collect();
        let libs: Vec<i64> = items.iter().map(|i| i.library_id.0).collect();
        let kinds: Vec<&str> = items.iter().map(|i| i.kind.as_str()).collect();
        let paths: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
        let sql = if force {
            "INSERT INTO media_files (file_id, source_id, library_id, kind, path)
             SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::bigint[], $4::text[], $5::text[])
             ON CONFLICT (file_id) DO UPDATE SET state = 'pending', attempts = 0, error = NULL, queued_at = now(),
                 library_id = EXCLUDED.library_id, kind = EXCLUDED.kind, path = EXCLUDED.path"
        } else {
            "INSERT INTO media_files (file_id, source_id, library_id, kind, path)
             SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::bigint[], $4::text[], $5::text[])
             ON CONFLICT (file_id) DO NOTHING"
        };
        let r = sqlx::query(sql)
            .bind(&ids)
            .bind(&sources)
            .bind(&libs)
            .bind(&kinds)
            .bind(&paths)
            .execute(self.pool())
            .await?;
        Ok(r.rows_affected())
    }

    /// The next files to tag (available files only), oldest first.
    pub async fn media_pending(&self, limit: i64) -> Result<Vec<MediaTask>> {
        Ok(sqlx::query_as(
            "SELECT m.file_id, m.source_id, s.name AS source, m.library_id, m.kind, f.path, f.size, f.mtime, m.attempts
             FROM media_files m
             JOIN files f ON f.id = m.file_id AND f.source_id = m.source_id
             JOIN sources s ON s.id = m.source_id
             WHERE m.state = 'pending' AND f.state = 'available'
             ORDER BY m.queued_at, m.file_id LIMIT $1",
        )
        .bind(limit)
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn media_done(&self, file: FileId) -> Result<()> {
        sqlx::query("UPDATE media_files SET state = 'done', tagged_at = now(), error = NULL WHERE file_id = $1")
            .bind(file)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// A failed attempt: back to pending until `max_attempts`, then `failed` with the error kept.
    pub async fn media_failed(&self, file: FileId, error: &str, max_attempts: i32) -> Result<()> {
        sqlx::query(
            "UPDATE media_files SET attempts = attempts + 1, error = $2,
                 state = CASE WHEN attempts + 1 >= $3 THEN 'failed' ELSE 'pending' END,
                 queued_at = now()
             WHERE file_id = $1",
        )
        .bind(file)
        .bind(error)
        .bind(max_attempts)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn media_progress(&self) -> Result<MediaProgress> {
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT state, count(*) FROM media_files GROUP BY 1")
                .fetch_all(self.pool())
                .await?;
        let mut p = MediaProgress::default();
        for (s, n) in rows {
            match s.as_str() {
                "pending" => p.pending = n,
                "done" => p.done = n,
                _ => p.failed = n,
            }
        }
        Ok(p)
    }

    // ---- music ----------------------------------------------------------------------------

    /// Store one track with its artist and album (created on first sight), in one transaction.
    /// Returns the album id.
    pub async fn store_track(&self, t: &NewTrack) -> Result<i64> {
        let mut tx = self.pool().begin().await?;
        // Where this file was filed before, if it was read already: a re-read can move it.
        let before: Option<(i64, i64)> =
            sqlx::query_as("SELECT album_id, artist_id FROM music_tracks WHERE file_id = $1")
                .bind(t.file_id)
                .fetch_optional(&mut *tx)
                .await?;
        let artist: i64 = sqlx::query_scalar(
            "INSERT INTO music_artists (library_id, name, sort_name, match_key) VALUES ($1, $2, $3, $4)
             ON CONFLICT (library_id, match_key) DO UPDATE SET name = music_artists.name
             RETURNING id",
        )
        .bind(t.library_id)
        .bind(&t.artist)
        .bind(&t.artist_sort)
        .bind(&t.artist_key)
        .fetch_one(&mut *tx)
        .await?;
        let album: i64 = sqlx::query_scalar(
            "INSERT INTO music_albums (library_id, artist_id, title, sort_title, match_key, year, genre, compilation, mbid, art_key)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (artist_id, match_key) DO UPDATE SET
                 year = COALESCE(music_albums.year, EXCLUDED.year),
                 genre = COALESCE(music_albums.genre, EXCLUDED.genre),
                 compilation = music_albums.compilation OR EXCLUDED.compilation,
                 mbid = COALESCE(music_albums.mbid, EXCLUDED.mbid),
                 art_key = COALESCE(music_albums.art_key, EXCLUDED.art_key)
             RETURNING id",
        )
        .bind(t.library_id)
        .bind(artist)
        .bind(&t.album)
        .bind(&t.album_sort)
        .bind(&t.album_key)
        .bind(t.year)
        .bind(&t.genre)
        .bind(t.compilation)
        .bind(&t.mbid_album)
        .bind(&t.cover_key)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO music_tracks (file_id, library_id, album_id, artist_id, title, track_artist, disc, track, duration_ms, codec,
                 bitrate_kbps, sample_rate, channels, bit_depth, genre, year, rg_track_gain, rg_track_peak, rg_album_gain,
                 rg_album_peak, encoder_delay, encoder_padding, lyrics, mbid)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24)
             ON CONFLICT (file_id) DO UPDATE SET
                 library_id = EXCLUDED.library_id, album_id = EXCLUDED.album_id, artist_id = EXCLUDED.artist_id,
                 title = EXCLUDED.title, track_artist = EXCLUDED.track_artist, disc = EXCLUDED.disc, track = EXCLUDED.track,
                 duration_ms = EXCLUDED.duration_ms, codec = EXCLUDED.codec, bitrate_kbps = EXCLUDED.bitrate_kbps,
                 sample_rate = EXCLUDED.sample_rate, channels = EXCLUDED.channels, bit_depth = EXCLUDED.bit_depth,
                 genre = EXCLUDED.genre, year = EXCLUDED.year, rg_track_gain = EXCLUDED.rg_track_gain,
                 rg_track_peak = EXCLUDED.rg_track_peak, rg_album_gain = EXCLUDED.rg_album_gain,
                 rg_album_peak = EXCLUDED.rg_album_peak, encoder_delay = EXCLUDED.encoder_delay,
                 encoder_padding = EXCLUDED.encoder_padding, lyrics = EXCLUDED.lyrics, mbid = EXCLUDED.mbid",
        )
        .bind(t.file_id)
        .bind(t.library_id)
        .bind(album)
        .bind(artist)
        .bind(&t.title)
        .bind(&t.track_artist)
        .bind(t.disc)
        .bind(t.track)
        .bind(t.duration_ms)
        .bind(&t.codec)
        .bind(t.bitrate_kbps)
        .bind(t.sample_rate)
        .bind(t.channels)
        .bind(t.bit_depth)
        .bind(&t.genre)
        .bind(t.year)
        .bind(t.rg_track_gain)
        .bind(t.rg_track_peak)
        .bind(t.rg_album_gain)
        .bind(t.rg_album_peak)
        .bind(t.encoder_delay)
        .bind(t.encoder_padding)
        .bind(&t.lyrics)
        .bind(&t.mbid_track)
        .execute(&mut *tx)
        .await?;
        if let Some((old_album, old_artist)) = before.filter(|b| *b != (album, artist)) {
            // The file moved (a better name or new tags): its plays follow it, and the album and
            // artist it leaves behind go if nothing else is in them.
            sqlx::query("UPDATE music_plays SET album_id = $2, artist_id = $3 WHERE file_id = $1")
                .bind(t.file_id)
                .bind(album)
                .bind(artist)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "DELETE FROM music_albums a WHERE a.id = $1
                   AND NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.album_id = a.id)",
            )
            .bind(old_album)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "DELETE FROM music_artists ar WHERE ar.id = $1
                   AND NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.artist_id = ar.id)
                   AND NOT EXISTS (SELECT 1 FROM music_albums a WHERE a.artist_id = ar.id)",
            )
            .bind(old_artist)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(album)
    }

    /// The books library audiobooks found elsewhere (in a music library) are filed in.
    pub async fn books_library(&self) -> Result<Option<i64>> {
        Ok(
            sqlx::query_scalar("SELECT id FROM libraries WHERE kind = 'books' ORDER BY id LIMIT 1")
                .fetch_optional(self.pool())
                .await?,
        )
    }

    /// Take a file out of the music library (it turned out to be an audiobook): its track and
    /// plays go, and so do the album and artist it leaves empty.
    pub async fn drop_music_track(&self, file_id: i64) -> Result<()> {
        let mut tx = self.pool().begin().await?;
        let before: Option<(i64, i64)> = sqlx::query_as(
            "DELETE FROM music_tracks WHERE file_id = $1 RETURNING album_id, artist_id",
        )
        .bind(file_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((album, artist)) = before {
            sqlx::query("DELETE FROM music_plays WHERE file_id = $1")
                .bind(file_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM music_playlist_items WHERE file_id = $1")
                .bind(file_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "DELETE FROM music_albums a WHERE a.id = $1
                   AND NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.album_id = a.id)",
            )
            .bind(album)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "DELETE FROM music_artists ar WHERE ar.id = $1
                   AND NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.artist_id = ar.id)
                   AND NOT EXISTS (SELECT 1 FROM music_albums a WHERE a.artist_id = ar.id)",
            )
            .bind(artist)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Albums without a cover that were never looked up online.
    pub async fn albums_wanting_art(&self, limit: i64) -> Result<Vec<CoverWanted>> {
        Ok(sqlx::query_as(
            "SELECT a.id, a.title, ar.name AS by FROM music_albums a JOIN music_artists ar ON ar.id = a.artist_id
             WHERE a.art_key IS NULL AND a.art_checked_at IS NULL AND ar.match_key <> 'various artists'
               AND EXISTS (SELECT 1 FROM music_tracks t JOIN files f ON f.id = t.file_id WHERE t.album_id = a.id AND f.state = 'available')
             ORDER BY a.id LIMIT $1",
        )
        .bind(limit)
        .fetch_all(self.pool())
        .await?)
    }

    /// Record the outcome of an online art lookup (`art_key` None = nothing found; not tried again).
    pub async fn set_album_art(
        &self,
        album: i64,
        art_key: Option<&str>,
        mbid: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE music_albums SET art_key = COALESCE($2, art_key), mbid = COALESCE(mbid, $3), art_checked_at = now() WHERE id = $1",
        )
        .bind(album)
        .bind(art_key)
        .bind(mbid)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    // ---- photos ---------------------------------------------------------------------------

    pub async fn store_photo(&self, p: &NewPhoto) -> Result<()> {
        sqlx::query(
            "INSERT INTO photos (file_id, library_id, taken_at, taken_exif, folder, camera_make, camera_model, lens, iso, f_number,
                 exposure, focal_length, latitude, longitude, altitude, width, height, orientation, exif)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)
             ON CONFLICT (file_id) DO UPDATE SET
                 library_id = EXCLUDED.library_id, taken_at = EXCLUDED.taken_at, taken_exif = EXCLUDED.taken_exif,
                 folder = EXCLUDED.folder, camera_make = EXCLUDED.camera_make, camera_model = EXCLUDED.camera_model,
                 lens = EXCLUDED.lens, iso = EXCLUDED.iso, f_number = EXCLUDED.f_number, exposure = EXCLUDED.exposure,
                 focal_length = EXCLUDED.focal_length, latitude = EXCLUDED.latitude, longitude = EXCLUDED.longitude,
                 altitude = EXCLUDED.altitude, width = EXCLUDED.width, height = EXCLUDED.height,
                 orientation = EXCLUDED.orientation, exif = EXCLUDED.exif",
        )
        .bind(p.file_id)
        .bind(p.library_id)
        .bind(p.taken_at)
        .bind(p.taken_exif)
        .bind(&p.folder)
        .bind(&p.camera_make)
        .bind(&p.camera_model)
        .bind(&p.lens)
        .bind(p.iso)
        .bind(p.f_number)
        .bind(&p.exposure)
        .bind(p.focal_length)
        .bind(p.latitude)
        .bind(p.longitude)
        .bind(p.altitude)
        .bind(p.width)
        .bind(p.height)
        .bind(p.orientation)
        .bind(&p.exif)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    // ---- books ----------------------------------------------------------------------------

    async fn upsert_book(&self, tx: &mut sqlx::PgConnection, b: &NewBook) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO books (library_id, kind, ident, title, sort_title, author, series, series_index, format, pages, duration_ms,
                 language, publisher, year, isbn, description, art_key, meta)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)
             ON CONFLICT (library_id, ident) DO UPDATE SET
                 kind = EXCLUDED.kind, title = EXCLUDED.title, sort_title = EXCLUDED.sort_title, author = EXCLUDED.author,
                 series = EXCLUDED.series, series_index = EXCLUDED.series_index, format = EXCLUDED.format,
                 pages = EXCLUDED.pages, duration_ms = COALESCE(EXCLUDED.duration_ms, books.duration_ms),
                 language = EXCLUDED.language, publisher = EXCLUDED.publisher, year = EXCLUDED.year, isbn = EXCLUDED.isbn,
                 description = EXCLUDED.description, art_key = COALESCE(EXCLUDED.art_key, books.art_key),
                 meta = EXCLUDED.meta, updated_at = now()
             RETURNING id",
        )
        .bind(b.library_id)
        .bind(&b.kind)
        .bind(&b.ident)
        .bind(&b.title)
        .bind(&b.sort_title)
        .bind(&b.author)
        .bind(&b.series)
        .bind(b.series_index)
        .bind(&b.format)
        .bind(b.pages)
        .bind(b.duration_ms)
        .bind(&b.language)
        .bind(&b.publisher)
        .bind(b.year)
        .bind(&b.isbn)
        .bind(&b.description)
        .bind(&b.art_key)
        .bind(&b.meta)
        .fetch_one(tx)
        .await?)
    }

    /// Store a single-file book (EPUB, PDF, comic, M4B) and link its file. Returns the book id.
    pub async fn store_book(
        &self,
        b: &NewBook,
        file_id: i64,
        duration_ms: Option<i64>,
    ) -> Result<i64> {
        let mut tx = self.pool().begin().await?;
        let id = self.upsert_book(&mut tx, b).await?;
        sqlx::query(
            "INSERT INTO book_files (file_id, book_id, ord, duration_ms, start_ms) VALUES ($1, $2, 0, $3, 0)
             ON CONFLICT (file_id) DO UPDATE SET book_id = EXCLUDED.book_id, ord = 0, duration_ms = EXCLUDED.duration_ms, start_ms = 0",
        )
        .bind(file_id)
        .bind(id)
        .bind(duration_ms)
        .execute(&mut *tx)
        .await?;
        if !b.chapters.is_empty() {
            sqlx::query("DELETE FROM book_chapters WHERE book_id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            for (i, c) in b.chapters.iter().enumerate() {
                let end = b.chapters.get(i + 1).map(|n| n.start_ms).or(duration_ms);
                sqlx::query("INSERT INTO book_chapters (book_id, idx, title, start_ms, end_ms) VALUES ($1, $2, $3, $4, $5)")
                    .bind(id)
                    .bind(i as i32)
                    .bind(&c.title)
                    .bind(c.start_ms)
                    .bind(end)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        tx.commit().await?;
        Ok(id)
    }

    /// Store one part of a folder audiobook; the book is created on the first part.
    pub async fn store_audiobook_part(&self, b: &NewBook, part: &NewPart) -> Result<i64> {
        let mut tx = self.pool().begin().await?;
        let id = self.upsert_book(&mut tx, b).await?;
        sqlx::query(
            "INSERT INTO book_files (file_id, book_id, ord, title, duration_ms, track) VALUES ($1, $2, 0, $3, $4, $5)
             ON CONFLICT (file_id) DO UPDATE SET book_id = EXCLUDED.book_id, title = EXCLUDED.title,
                 duration_ms = EXCLUDED.duration_ms, track = EXCLUDED.track",
        )
        .bind(part.file_id)
        .bind(id)
        .bind(&part.title)
        .bind(part.duration_ms)
        .bind(part.track)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn audiobook_parts(&self, book: i64) -> Result<Vec<PartRow>> {
        Ok(sqlx::query_as(
            "SELECT bf.file_id, f.path, bf.title, bf.duration_ms, bf.track
             FROM book_files bf JOIN files f ON f.id = bf.file_id AND f.state = 'available' WHERE bf.book_id = $1",
        )
        .bind(book)
        .fetch_all(self.pool())
        .await?)
    }

    /// Fix the order and timeline of a folder audiobook's parts, with one chapter per part.
    pub async fn apply_audiobook_layout(
        &self,
        book: i64,
        parts: &[PartLayout],
        chapters: &[NewChapter],
        duration_ms: i64,
    ) -> Result<()> {
        let mut tx = self.pool().begin().await?;
        for p in parts {
            sqlx::query(
                "UPDATE book_files SET ord = $2, start_ms = $3 WHERE file_id = $1 AND book_id = $4",
            )
            .bind(p.file_id)
            .bind(p.ord)
            .bind(p.start_ms)
            .bind(book)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("DELETE FROM book_chapters WHERE book_id = $1")
            .bind(book)
            .execute(&mut *tx)
            .await?;
        for (i, c) in chapters.iter().enumerate() {
            let end = chapters
                .get(i + 1)
                .map(|n| n.start_ms)
                .unwrap_or(duration_ms);
            sqlx::query("INSERT INTO book_chapters (book_id, idx, title, start_ms, end_ms) VALUES ($1, $2, $3, $4, $5)")
                .bind(book)
                .bind(i as i32)
                .bind(&c.title)
                .bind(c.start_ms)
                .bind(end)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("UPDATE books SET duration_ms = $2, updated_at = now() WHERE id = $1")
            .bind(book)
            .bind(duration_ms)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Books (not comics) without a cover that were never looked up online.
    pub async fn books_wanting_art(&self, limit: i64) -> Result<Vec<CoverWanted>> {
        Ok(sqlx::query_as(
            "SELECT id, title, author AS by FROM books WHERE art_key IS NULL AND art_checked_at IS NULL AND kind <> 'comic'
             ORDER BY id LIMIT $1",
        )
        .bind(limit)
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn set_book_art(&self, book: i64, art_key: Option<&str>) -> Result<()> {
        sqlx::query("UPDATE books SET art_key = COALESCE($2, art_key), art_checked_at = now() WHERE id = $1")
            .bind(book)
            .bind(art_key)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// Set the cover of a book (from an embedded picture found after the book row was made).
    pub async fn set_book_cover_if_missing(&self, book: i64, art_key: &str) -> Result<()> {
        sqlx::query("UPDATE books SET art_key = COALESCE(art_key, $2) WHERE id = $1")
            .bind(book)
            .bind(art_key)
            .execute(self.pool())
            .await?;
        Ok(())
    }
}
