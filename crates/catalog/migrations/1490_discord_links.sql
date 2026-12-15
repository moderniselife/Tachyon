-- A person's Discord account, linked to their Tachyon account so a support helper on Discord can
-- look up their devices, plays and reports when they ask for help.
CREATE TABLE discord_links (
    user_id    BIGINT      PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    discord_id TEXT        NOT NULL UNIQUE,
    linked_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A short code from Settings > Discord, good for ten minutes, sent to the helper to link.
CREATE TABLE discord_link_codes (
    code       TEXT        PRIMARY KEY,
    user_id    BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX discord_link_codes_user ON discord_link_codes (user_id);
