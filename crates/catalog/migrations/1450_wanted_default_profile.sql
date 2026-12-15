-- Titles a profile wants that the library doesn't have yet (a Top 10 title put on its list, or
-- "Notify me" on someone else's request). When one arrives it goes on the profile's watchlist
-- and the profile's account is told, and the row goes.
CREATE TABLE wanted_titles (
    profile_id  BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    media_type  TEXT        NOT NULL CHECK (media_type IN ('movie', 'tv')),
    tmdb_id     BIGINT      NOT NULL,
    title       TEXT        NOT NULL,
    year        INTEGER,
    poster      TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, media_type, tmdb_id)
);
CREATE INDEX wanted_titles_tmdb_idx ON wanted_titles (media_type, tmdb_id);

-- The profile the account's apps open in without asking "Who's watching?".
ALTER TABLE users ADD COLUMN default_profile_id BIGINT REFERENCES profiles (id) ON DELETE SET NULL;
