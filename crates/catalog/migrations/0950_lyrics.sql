-- Lyrics found for a track (embedded tag, sidecar .lrc or LRCLIB), and misses so lookups aren't repeated.
CREATE TABLE music_lyrics (
    file_id      BIGINT      PRIMARY KEY,
    synced       JSONB,
    plain        TEXT,
    source       TEXT,
    instrumental BOOLEAN     NOT NULL DEFAULT false,
    fetched_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
