-- Accounts: sessions that can be signed out, two-factor sign-in, a security log.

-- One row per sign-in. A token names its session; a revoked or expired session's tokens stop
-- working at once (the server caches the live ones for a few seconds).
CREATE TABLE auth_sessions (
    id           TEXT        PRIMARY KEY,               -- 128-bit random, hex
    user_id      BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at   TIMESTAMPTZ NOT NULL,
    revoked_at   TIMESTAMPTZ,
    client       TEXT        NOT NULL DEFAULT '',       -- "Chrome on Windows", "Swiftfin", ...
    ip           TEXT,
    -- 'login', 'jellyfin', 'service' (the health check)
    kind         TEXT        NOT NULL DEFAULT 'login'
);
CREATE INDEX auth_sessions_user_idx ON auth_sessions (user_id) WHERE revoked_at IS NULL;

-- Two-factor sign-in (TOTP) and password history.
ALTER TABLE users
    ADD COLUMN totp_secret         TEXT,                -- base32, set while enrolling or enrolled
    ADD COLUMN totp_enabled        BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN totp_recovery       JSONB   NOT NULL DEFAULT '[]'::jsonb,  -- sha256 hashes, hex
    ADD COLUMN totp_last_step      BIGINT,              -- last accepted time step (no replays)
    ADD COLUMN password_changed_at TIMESTAMPTZ;

-- Every security-relevant event, for the admin's activity view.
CREATE TABLE auth_events (
    id         BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    user_id    BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    username   TEXT,
    event      TEXT        NOT NULL,   -- sign_in, sign_in_failed, signed_out, password_changed, ...
    ip         TEXT,
    client     TEXT,
    detail     TEXT
);
CREATE INDEX auth_events_at_idx ON auth_events (at DESC);
