-- Watch together: a party plays one title in step for everyone in it.
CREATE TABLE watch_parties (
    code        TEXT        PRIMARY KEY,
    host_user   BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    title_id    BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    playing     BOOLEAN     NOT NULL DEFAULT false,
    position_ms BIGINT      NOT NULL DEFAULT 0,
    rate        REAL        NOT NULL DEFAULT 1,
    version     BIGINT      NOT NULL DEFAULT 1,
    changed_by  TEXT,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE watch_party_members (
    code        TEXT        NOT NULL REFERENCES watch_parties (code) ON DELETE CASCADE,
    profile_id  BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    user_id     BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    position_ms BIGINT,
    buffering   BOOLEAN     NOT NULL DEFAULT false,
    joined_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    seen_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (code, profile_id)
);
CREATE INDEX watch_party_members_profile ON watch_party_members (profile_id);
