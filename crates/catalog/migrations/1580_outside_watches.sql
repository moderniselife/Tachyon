-- What a profile watched on other services (a Netflix viewing-history download, Trakt), matched
-- to TMDB. Most of it isn't in the library; it still says what the profile likes, so it seeds
-- recommendations and keeps already-seen titles out of "to request" suggestions.
CREATE TABLE outside_watches (
    profile_id   BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    source       TEXT        NOT NULL,
    media_type   TEXT        NOT NULL CHECK (media_type IN ('movie', 'tv')),
    tmdb_id      BIGINT      NOT NULL,
    title        TEXT        NOT NULL,
    plays        INTEGER     NOT NULL DEFAULT 1,
    last_watched TIMESTAMPTZ,
    PRIMARY KEY (profile_id, source, media_type, tmdb_id)
);
CREATE INDEX outside_watches_tmdb_idx ON outside_watches (media_type, tmdb_id);
