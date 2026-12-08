-- Offline downloads ("Plex Downloads"): a profile asks for a title in a quality; the server
-- makes one MP4 (or, for `original`, points at the source file) and the device fetches it.
CREATE TABLE downloads (
    id                BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    profile_id        BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id          BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    -- the source file (files is partitioned, so no foreign key)
    file_id           BIGINT      NOT NULL,
    -- what was asked for, and what is made (`original` is upgraded to `high` when the device can't play it)
    requested_quality TEXT        NOT NULL,
    quality           TEXT        NOT NULL,
    state             TEXT        NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'preparing', 'ready', 'failed')),
    progress          REAL        NOT NULL DEFAULT 0,
    size_bytes        BIGINT,
    est_bytes         BIGINT,
    duration_ms       BIGINT,
    -- file under the downloads cache; NULL for `original`
    path              TEXT,
    -- the transcode plan and the subtitle tracks to carry (see crates/api/src/downloads.rs)
    spec              JSONB       NOT NULL DEFAULT '{}'::jsonb,
    -- WebVTT sidecars: [{index, language, title, file}]
    subtitles         JSONB       NOT NULL DEFAULT '[]'::jsonb,
    error             TEXT,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    ready_at          TIMESTAMPTZ,
    -- last time the file was fetched; eviction is least recently used first
    last_fetched_at   TIMESTAMPTZ
);
CREATE INDEX downloads_profile_idx ON downloads (profile_id, created_at DESC);
CREATE INDEX downloads_queue_idx ON downloads (state, id) WHERE state IN ('queued', 'preparing');
