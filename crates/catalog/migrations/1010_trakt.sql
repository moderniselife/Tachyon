-- Trakt.tv: one link per profile (OAuth device flow), a pending device code while linking,
-- and a queue of scrobbles sent by a background task (playback never waits for Trakt).
CREATE TABLE trakt_links (
    profile_id       BIGINT      PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    access_token     TEXT        NOT NULL,
    refresh_token    TEXT        NOT NULL,
    expires_at       TIMESTAMPTZ NOT NULL,
    username         TEXT,
    scrobble         BOOLEAN     NOT NULL DEFAULT true,
    sync_watchlist   BOOLEAN     NOT NULL DEFAULT false,
    -- the last scrobble sent, so progress reports don't each become a request
    last_action      TEXT,
    last_title_id    BIGINT,
    last_sent_at     TIMESTAMPTZ,
    sync_started_at  TIMESTAMPTZ,
    last_sync_at     TIMESTAMPTZ,
    last_sync        JSONB,
    error            TEXT,
    linked_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE trakt_device_codes (
    profile_id  BIGINT      PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    device_code TEXT        NOT NULL,
    user_code   TEXT        NOT NULL,
    expires_at  TIMESTAMPTZ NOT NULL,
    interval_s  INTEGER     NOT NULL DEFAULT 5
);

CREATE TABLE trakt_queue (
    id              BIGSERIAL   PRIMARY KEY,
    profile_id      BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    action          TEXT        NOT NULL CHECK (action IN ('start', 'pause', 'stop')),
    payload         JSONB       NOT NULL,
    attempts        INTEGER     NOT NULL DEFAULT 0,
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX trakt_queue_due_idx ON trakt_queue (profile_id, id);
