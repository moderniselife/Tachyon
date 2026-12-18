-- Importing a playlist from another service (YouTube first) into a Tachyon music playlist.
-- `playlist_imports` is one import (and the sync setting for it); `playlist_import_items` is every
-- song of the source in order, with where it stands: new (not looked up yet), queued (found, waiting
-- for the daily limit), requested, ready (in the playlist), or not found / declined / failed.
-- The queue lives here, so a restart or a playlist longer than the daily limit carries on by itself.
ALTER TABLE users ADD COLUMN playlist_import_limit INTEGER CHECK (playlist_import_limit >= 0);

CREATE TABLE playlist_imports (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id        BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    profile_id     BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    playlist_id    BIGINT      NOT NULL REFERENCES music_playlists (id) ON DELETE CASCADE,
    source         TEXT        NOT NULL CHECK (source IN ('youtube')),
    source_id      TEXT        NOT NULL,
    url            TEXT        NOT NULL,
    title          TEXT,
    -- off, add (only new songs) or mirror (add and remove so it matches the source)
    sync_mode      TEXT        NOT NULL DEFAULT 'off' CHECK (sync_mode IN ('off', 'add', 'mirror')),
    state          TEXT        NOT NULL DEFAULT 'fetching' CHECK (state IN ('fetching', 'working', 'done', 'failed')),
    error          TEXT,
    truncated      BOOLEAN     NOT NULL DEFAULT false,
    last_synced_at TIMESTAMPTZ,
    locked_until   TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX playlist_imports_once_idx ON playlist_imports (profile_id, source, source_id);
CREATE INDEX playlist_imports_user_idx ON playlist_imports (user_id, created_at DESC);
CREATE INDEX playlist_imports_work_idx ON playlist_imports (state);

CREATE TABLE playlist_import_items (
    id               BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    import_id        BIGINT      NOT NULL REFERENCES playlist_imports (id) ON DELETE CASCADE,
    position         INTEGER     NOT NULL,
    source_item      TEXT        NOT NULL,
    source_title     TEXT        NOT NULL,
    source_channel   TEXT,
    artist           TEXT,
    track            TEXT,
    mbid             TEXT,
    album            TEXT,
    cover            TEXT,
    status           TEXT        NOT NULL DEFAULT 'new'
                     CHECK (status IN ('new', 'queued', 'requested', 'ready', 'not_found', 'declined', 'failed')),
    reason           TEXT,
    file_id          BIGINT,
    playlist_item_id BIGINT      REFERENCES music_playlist_items (id) ON DELETE SET NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (import_id, source_item)
);
CREATE INDEX playlist_import_items_idx ON playlist_import_items (import_id, position);
CREATE INDEX playlist_import_items_work_idx ON playlist_import_items (status) WHERE status IN ('new', 'queued', 'requested');

-- One row per song requested by an import, for the daily limit. Kept apart from the items so
-- deleting an import doesn't hand the day's allowance back.
CREATE TABLE playlist_import_usage (
    id      BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX playlist_import_usage_idx ON playlist_import_usage (user_id, at);
