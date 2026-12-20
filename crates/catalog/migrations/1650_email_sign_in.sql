-- An email address on an account, confirmed by a link before it is used, and the single-use links
-- that confirm it or sign the person in. Passwords stay as they are; an account made without one
-- keeps the hash '!' (which no password matches), as the canary account does.
ALTER TABLE users
    ADD COLUMN email              TEXT,
    ADD COLUMN email_confirmed_at TIMESTAMPTZ;

-- One account per confirmed address, whatever the capitals.
CREATE UNIQUE INDEX users_email_unique ON users (lower(email)) WHERE email IS NOT NULL;

CREATE TABLE email_tokens (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id    BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- 'confirm' (a new address, in `email`) or 'sign_in'
    kind       TEXT        NOT NULL CHECK (kind IN ('confirm', 'sign_in')),
    email      TEXT        NOT NULL,
    -- sha256 of the token in the link; the link itself is never stored
    token_hash TEXT        NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL,
    used_at    TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX email_tokens_user ON email_tokens (user_id, kind, created_at);
