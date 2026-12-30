-- Open playback sessions, so that a player that was already playing when the server restarted is
-- still known: its progress is saved and it shows in Now Playing. The server keeps sessions in
-- memory and reads a row back only for an id it doesn't hold.
CREATE TABLE play_sessions (
    id           TEXT        PRIMARY KEY,
    profile_id   BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id     BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    file_id      BIGINT,
    duration_ms  BIGINT,
    meta         JSONB       NOT NULL,
    furthest_ms  BIGINT      NOT NULL DEFAULT 0,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX play_sessions_profile ON play_sessions (profile_id, title_id);
