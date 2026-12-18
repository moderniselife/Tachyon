-- Read-only automation tokens (Home Assistant, Homebridge): an admin makes one, it opens only
-- /automation/* (what is playing now, and a live stream of play events). Only the SHA-256 of the
-- token is kept; `hint` is its last four characters, so the admin can tell tokens apart.
CREATE TABLE automation_tokens (
    id           BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name         TEXT        NOT NULL,
    token_hash   BYTEA       NOT NULL UNIQUE,
    hint         TEXT        NOT NULL,
    created_by   BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ
);
