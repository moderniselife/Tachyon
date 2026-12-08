-- Title requests sent to Seerr (Overseerr/Jellyseerr-compatible) on behalf of Tachyon users.
CREATE TABLE media_requests (
    id               BIGSERIAL   PRIMARY KEY,
    user_id          BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    profile_id       BIGINT      REFERENCES profiles (id) ON DELETE SET NULL,
    media_type       TEXT        NOT NULL CHECK (media_type IN ('movie', 'tv')),
    tmdb_id          BIGINT      NOT NULL,
    title            TEXT        NOT NULL,
    year             INTEGER,
    poster_path      TEXT,
    seasons          JSONB,
    seerr_request_id BIGINT,
    status           TEXT        NOT NULL DEFAULT 'pending',
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX media_requests_user_idx ON media_requests (user_id, created_at DESC);
CREATE UNIQUE INDEX media_requests_once_idx ON media_requests (media_type, tmdb_id, user_id);
