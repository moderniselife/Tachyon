CREATE TABLE users (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name          TEXT        NOT NULL UNIQUE,
    password_hash TEXT        NOT NULL,
    permissions   JSONB       NOT NULL DEFAULT '{}'::jsonb,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE profiles (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id    BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name       TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, name)
);

CREATE TABLE watch_state (
    profile_id  BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id    BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    position_ms BIGINT      NOT NULL DEFAULT 0,
    played      BOOLEAN     NOT NULL DEFAULT false,
    play_count  INTEGER     NOT NULL DEFAULT 0,
    last_played TIMESTAMPTZ,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, title_id)
) PARTITION BY HASH (profile_id);

DO $$
BEGIN
    FOR i IN 0..7 LOOP
        EXECUTE format(
            'CREATE TABLE watch_state_p%s PARTITION OF watch_state FOR VALUES WITH (MODULUS 8, REMAINDER %s)',
            i, i);
    END LOOP;
END $$;

-- "Continue watching" for a profile.
CREATE INDEX watch_state_recent_idx ON watch_state (profile_id, last_played DESC);
