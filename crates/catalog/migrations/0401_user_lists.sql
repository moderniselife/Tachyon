-- Per-profile lists: watchlist, playlists, ratings and server-side play queues.
-- (Favourites live in user_favorites, 0200.)
CREATE TABLE user_watchlist (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id   BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, title_id)
);
CREATE INDEX user_watchlist_recent_idx ON user_watchlist (profile_id, created_at DESC);

CREATE TABLE user_ratings (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id   BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    -- 1..10 (half stars out of five)
    rating     SMALLINT    NOT NULL CHECK (rating BETWEEN 1 AND 10),
    rated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, title_id)
);

CREATE TABLE playlists (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    profile_id  BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    name        TEXT        NOT NULL,
    description TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX playlists_profile_idx ON playlists (profile_id, updated_at DESC);

-- Movies and episodes in order; the same title may appear twice.
CREATE TABLE playlist_items (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    playlist_id BIGINT      NOT NULL REFERENCES playlists (id) ON DELETE CASCADE,
    title_id    BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    position    INTEGER     NOT NULL,
    added_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX playlist_items_idx ON playlist_items (playlist_id, position, id);

-- "Play all" / "Shuffle": the order is fixed when the queue is made.
CREATE TABLE play_queues (
    id         TEXT        PRIMARY KEY,
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_ids  BIGINT[]    NOT NULL,
    position   INTEGER     NOT NULL DEFAULT 0,
    source     TEXT        NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX play_queues_updated_idx ON play_queues (updated_at);
