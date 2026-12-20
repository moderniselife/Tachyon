-- The sign-in relay (docs/design/sign-in.md, stage 3): the server's own signing key, which relay it last
-- registered its users' confirmed emails with, and emails removed here that the relay has not yet been told about.
-- Emails already confirmed need no change: the server registers every confirmed email as soon as a relay address is set.
CREATE TABLE relay_key (
    id             BOOLEAN PRIMARY KEY DEFAULT true CHECK (id),
    -- the Ed25519 seed; never shown by any route, setting or log
    seed           BYTEA       NOT NULL CHECK (octet_length(seed) = 32),
    registered_url TEXT,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE relay_removals (
    email      TEXT PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
