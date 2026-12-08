-- Runtime settings edited from the admin panel (key -> json value).
CREATE TABLE settings (
    key        TEXT        PRIMARY KEY,
    value      JSONB       NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Invite codes: sign up without an admin creating the account.
CREATE TABLE invites (
    code       TEXT        PRIMARY KEY,
    created_by BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    note       TEXT,
    -- null = every library, else an array of library ids
    libraries  JSONB,
    max_uses   INTEGER     NOT NULL DEFAULT 1 CHECK (max_uses > 0),
    uses       INTEGER     NOT NULL DEFAULT 0,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One row per playback session (the built-in Tautulli). Names are copied so history
-- survives renames and deletions.
CREATE TABLE play_history (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_id    TEXT        NOT NULL,
    user_id       BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    profile_id    BIGINT      REFERENCES profiles (id) ON DELETE SET NULL,
    title_id      BIGINT      REFERENCES titles (id) ON DELETE SET NULL,
    user_name     TEXT        NOT NULL,
    profile_name  TEXT        NOT NULL,
    title_name    TEXT        NOT NULL,
    group_name    TEXT        NOT NULL,
    kind          TEXT        NOT NULL,
    started_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    ended_at      TIMESTAMPTZ,
    position_ms   BIGINT      NOT NULL DEFAULT 0,
    duration_ms   BIGINT,
    client        TEXT        NOT NULL DEFAULT '',
    ip            TEXT,
    method        TEXT        NOT NULL DEFAULT 'direct'
);
CREATE INDEX play_history_started_idx ON play_history (started_at DESC);
