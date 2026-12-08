-- Phase 8: music, photos and books.
--
-- Libraries gain three kinds. Their files live in `files` like video (title_id stays NULL and
-- `release` carries {"media": "<kind>"}, which keeps them out of the video probe queue); what the
-- tags say lives in the kind-specific tables below. `media_files` is the tag-reading queue.

ALTER TABLE libraries DROP CONSTRAINT IF EXISTS libraries_kind_check;
ALTER TABLE libraries ADD CONSTRAINT libraries_kind_check
    CHECK (kind IN ('movies', 'shows', 'anime', 'mixed', 'music', 'photos', 'books'));

CREATE TABLE media_files (
    file_id    BIGINT      PRIMARY KEY,
    source_id  BIGINT      NOT NULL,
    library_id BIGINT      NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    kind       TEXT        NOT NULL CHECK (kind IN ('audio', 'photo', 'ebook', 'comic', 'audiobook')),
    path       TEXT        NOT NULL,
    state      TEXT        NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'done', 'failed')),
    attempts   INTEGER     NOT NULL DEFAULT 0,
    error      TEXT,
    queued_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    tagged_at  TIMESTAMPTZ
);
CREATE INDEX media_files_pending_idx ON media_files (queued_at, file_id) WHERE state = 'pending';
CREATE INDEX media_files_library_idx ON media_files (library_id, state);

-- ---- music ----------------------------------------------------------------------------

CREATE TABLE music_artists (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    library_id BIGINT      NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    name       TEXT        NOT NULL,
    sort_name  TEXT        NOT NULL,
    match_key  TEXT        NOT NULL,
    mbid       TEXT,
    art_key    TEXT,
    added_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (library_id, match_key)
);
CREATE INDEX music_artists_name_trgm_idx ON music_artists USING gin (name gin_trgm_ops);
CREATE INDEX music_artists_sort_idx ON music_artists (library_id, sort_name, id);

CREATE TABLE music_albums (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    library_id  BIGINT      NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    artist_id   BIGINT      NOT NULL REFERENCES music_artists (id) ON DELETE CASCADE,
    title       TEXT        NOT NULL,
    sort_title  TEXT        NOT NULL,
    match_key   TEXT        NOT NULL,
    year        INTEGER,
    genre       TEXT,
    compilation BOOLEAN     NOT NULL DEFAULT false,
    mbid        TEXT,
    art_key     TEXT,
    -- art lookups (MusicBrainz / Cover Art Archive) already tried without luck
    art_checked_at TIMESTAMPTZ,
    added_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (artist_id, match_key)
);
CREATE INDEX music_albums_title_trgm_idx ON music_albums USING gin (title gin_trgm_ops);
CREATE INDEX music_albums_recent_idx ON music_albums (library_id, added_at DESC, id DESC);
CREATE INDEX music_albums_sort_idx ON music_albums (library_id, sort_title, id);
CREATE INDEX music_albums_artist_idx ON music_albums (artist_id, year, id);
CREATE INDEX music_albums_art_todo_idx ON music_albums (id) WHERE art_key IS NULL AND art_checked_at IS NULL;

CREATE TABLE music_tracks (
    file_id        BIGINT      PRIMARY KEY,
    library_id     BIGINT      NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    album_id       BIGINT      NOT NULL REFERENCES music_albums (id) ON DELETE CASCADE,
    artist_id      BIGINT      NOT NULL REFERENCES music_artists (id) ON DELETE CASCADE,
    title          TEXT        NOT NULL,
    -- the artist credited on the track when it differs from the album artist
    track_artist   TEXT,
    disc           INTEGER     NOT NULL DEFAULT 1,
    track          INTEGER,
    duration_ms    BIGINT,
    codec          TEXT,
    bitrate_kbps   INTEGER,
    sample_rate    INTEGER,
    channels       INTEGER,
    bit_depth      INTEGER,
    genre          TEXT,
    year           INTEGER,
    rg_track_gain  REAL,
    rg_track_peak  REAL,
    rg_album_gain  REAL,
    rg_album_peak  REAL,
    encoder_delay  INTEGER,
    encoder_padding INTEGER,
    lyrics         TEXT,
    mbid           TEXT,
    added_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX music_tracks_album_idx ON music_tracks (album_id, disc, track, file_id);
CREATE INDEX music_tracks_artist_idx ON music_tracks (artist_id);
CREATE INDEX music_tracks_title_trgm_idx ON music_tracks USING gin (title gin_trgm_ops);

-- ---- photos ---------------------------------------------------------------------------

CREATE TABLE photos (
    file_id      BIGINT           PRIMARY KEY,
    library_id   BIGINT           NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    -- EXIF DateTimeOriginal (camera clock, taken as UTC unless OffsetTimeOriginal says otherwise);
    -- the file's mtime when the photo has none (taken_exif = false)
    taken_at     TIMESTAMPTZ      NOT NULL,
    taken_exif   BOOLEAN          NOT NULL DEFAULT false,
    folder       TEXT             NOT NULL DEFAULT '',
    camera_make  TEXT,
    camera_model TEXT,
    lens         TEXT,
    iso          INTEGER,
    f_number     REAL,
    exposure     TEXT,
    focal_length REAL,
    latitude     DOUBLE PRECISION,
    longitude    DOUBLE PRECISION,
    altitude     REAL,
    width        INTEGER,
    height       INTEGER,
    orientation  SMALLINT         NOT NULL DEFAULT 1,
    exif         JSONB            NOT NULL DEFAULT '{}'::jsonb,
    added_at     TIMESTAMPTZ      NOT NULL DEFAULT now()
);
CREATE INDEX photos_timeline_idx ON photos (library_id, taken_at DESC, file_id DESC);
CREATE INDEX photos_folder_idx ON photos (library_id, folder, taken_at, file_id);

-- ---- books ----------------------------------------------------------------------------

CREATE TABLE books (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    library_id   BIGINT      NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    kind         TEXT        NOT NULL CHECK (kind IN ('ebook', 'comic', 'audiobook')),
    -- identity within a library: the file path (single-file books) or the folder (audiobook parts)
    ident        TEXT        NOT NULL,
    title        TEXT        NOT NULL,
    sort_title   TEXT        NOT NULL,
    author       TEXT,
    series       TEXT,
    series_index REAL,
    format       TEXT        NOT NULL,
    pages        INTEGER,
    duration_ms  BIGINT,
    language     TEXT,
    publisher    TEXT,
    year         INTEGER,
    isbn         TEXT,
    description  TEXT,
    art_key      TEXT,
    art_checked_at TIMESTAMPTZ,
    -- kind specific: comics keep their page list here
    meta         JSONB       NOT NULL DEFAULT '{}'::jsonb,
    added_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (library_id, ident)
);
CREATE INDEX books_recent_idx ON books (library_id, added_at DESC, id DESC);
CREATE INDEX books_sort_idx ON books (library_id, sort_title, id);
CREATE INDEX books_series_idx ON books (library_id, series, series_index) WHERE series IS NOT NULL;
CREATE INDEX books_title_trgm_idx ON books USING gin (title gin_trgm_ops);
CREATE INDEX books_art_todo_idx ON books (id) WHERE art_key IS NULL AND art_checked_at IS NULL AND kind <> 'comic';

-- The files of a book (one for ebooks and comics, one or many for audiobooks).
CREATE TABLE book_files (
    file_id     BIGINT  PRIMARY KEY,
    book_id     BIGINT  NOT NULL REFERENCES books (id) ON DELETE CASCADE,
    ord         INTEGER NOT NULL DEFAULT 0,
    title       TEXT,
    duration_ms BIGINT,
    -- where this file starts on the audiobook's timeline
    start_ms    BIGINT  NOT NULL DEFAULT 0,
    track       INTEGER
);
CREATE INDEX book_files_book_idx ON book_files (book_id, ord);

CREATE TABLE book_chapters (
    book_id  BIGINT  NOT NULL REFERENCES books (id) ON DELETE CASCADE,
    idx      INTEGER NOT NULL,
    title    TEXT    NOT NULL,
    start_ms BIGINT  NOT NULL,
    end_ms   BIGINT,
    PRIMARY KEY (book_id, idx)
);

CREATE TABLE book_progress (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    book_id    BIGINT      NOT NULL REFERENCES books (id) ON DELETE CASCADE,
    -- ebook: an epub.js CFI; comic and PDF: the page index as text; audiobook: milliseconds as text
    position   TEXT        NOT NULL DEFAULT '',
    percent    REAL        NOT NULL DEFAULT 0 CHECK (percent >= 0 AND percent <= 1),
    finished   BOOLEAN     NOT NULL DEFAULT false,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, book_id)
);
CREATE INDEX book_progress_recent_idx ON book_progress (profile_id, updated_at DESC);
