-- Plex watch history <-> Tachyon, per profile. A profile links its own Plex account (PIN sign-in
-- at plex.tv/link); Tachyon then reads the account's watch history (kept by plex.tv, so it works
-- with no Plex server running), the watch state on every Plex server the account can reach, and
-- the account's rows in an old Plex database the admin imported; and it marks what the profile
-- finishes in Tachyon as watched on the Plex account. Tokens are never returned by the API.
CREATE TABLE plex_watch_links (
    profile_id       BIGINT      PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    token            TEXT        NOT NULL,
    plex_user_id     BIGINT,
    plex_uuid        TEXT,
    username         TEXT,
    -- mark what's finished here as watched on the Plex account
    send_to_plex     BOOLEAN     NOT NULL DEFAULT true,
    -- also send what was watched here before linking (once; cleared when done)
    send_earlier     BOOLEAN     NOT NULL DEFAULT false,
    -- watch_state rows changed after this have not been looked at for sending yet
    sent_until       TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- newest plex.tv watch history entry already read
    history_until    TIMESTAMPTZ,
    servers_at       TIMESTAMPTZ,
    sync_started_at  TIMESTAMPTZ,
    last_sync_at     TIMESTAMPTZ,
    last_sync        JSONB,
    error            TEXT,
    linked_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX plex_watch_links_user_idx ON plex_watch_links (plex_user_id);

CREATE TABLE plex_watch_pins (
    profile_id BIGINT      PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    pin_id     BIGINT      NOT NULL,
    code       TEXT        NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);

-- Plex's own ids (the last part of plex://movie/<id>, plex://episode/<id> ...) worked out once,
-- for everyone: a movie or show's tmdb/imdb/tvdb ids; an episode's show and numbers.
CREATE TABLE plex_ids (
    plex_id      TEXT        PRIMARY KEY,
    kind         TEXT        NOT NULL,
    tmdb_id      BIGINT,
    imdb_id      TEXT,
    tvdb_id      BIGINT,
    show_plex_id TEXT,
    season       INTEGER,
    episode      INTEGER,
    -- a show whose seasons and episodes are all in this table
    expanded     BOOLEAN     NOT NULL DEFAULT false,
    -- plex.tv had nothing for this id
    missing      BOOLEAN     NOT NULL DEFAULT false,
    resolved_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX plex_ids_episode_idx ON plex_ids (show_plex_id, season, episode);
CREATE INDEX plex_ids_tmdb_idx ON plex_ids (kind, tmdb_id);
CREATE INDEX plex_ids_tvdb_idx ON plex_ids (kind, tvdb_id);
CREATE INDEX plex_ids_imdb_idx ON plex_ids (kind, imdb_id);

-- What Plex is known to have watched for a profile (read from Plex, or sent to it): not sent again.
CREATE TABLE plex_watch_known (
    profile_id BIGINT NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id   BIGINT NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    PRIMARY KEY (profile_id, title_id)
);

-- Watch history entries on plex.tv that Tachyon created for something watched days ago: their
-- dates are set afterwards, slowly (plex.tv allows about six such changes a minute).
CREATE TABLE plex_watch_dates (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    plex_id    TEXT        NOT NULL,
    at         TIMESTAMPTZ NOT NULL,
    tries      INTEGER     NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, plex_id)
);

-- An old Plex Media Server database, read by the admin: its accounts, and each account's watch
-- state, kept so a profile that links later (or that the admin assigns) gets its history too.
CREATE TABLE plex_db_accounts (
    account_id  BIGINT      PRIMARY KEY,
    name        TEXT        NOT NULL DEFAULT '',
    plays       INTEGER     NOT NULL DEFAULT 0,
    in_progress INTEGER     NOT NULL DEFAULT 0,
    profile_id  BIGINT      REFERENCES profiles (id) ON DELETE SET NULL,
    applied_at  TIMESTAMPTZ,
    applied     JSONB
);

CREATE TABLE plex_db_plays (
    account_id   BIGINT      NOT NULL REFERENCES plex_db_accounts (account_id) ON DELETE CASCADE,
    plex_id      TEXT        NOT NULL,
    kind         TEXT        NOT NULL,
    show_plex_id TEXT,
    season       INTEGER,
    episode      INTEGER,
    watched      BOOLEAN     NOT NULL,
    position_ms  BIGINT      NOT NULL DEFAULT 0,
    at           TIMESTAMPTZ,
    PRIMARY KEY (account_id, plex_id)
);
