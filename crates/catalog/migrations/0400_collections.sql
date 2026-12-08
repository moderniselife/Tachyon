-- Collections ("built-in Kometa"): rule-based smart collections evaluated in SQL, hand-picked
-- manual ones, and TMDB collections ("The Matrix Collection"). Pinned ones become home rows.
CREATE TABLE collections (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name          TEXT        NOT NULL,
    description   TEXT,
    kind          TEXT        NOT NULL CHECK (kind IN ('smart', 'manual', 'tmdb')),
    -- smart and tmdb: the rules (see docs/api.md, "Collection rules")
    rules         JSONB       NOT NULL DEFAULT '{}'::jsonb,
    pinned        BOOLEAN     NOT NULL DEFAULT false,
    home_position INTEGER     NOT NULL DEFAULT 0,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX collections_home_idx ON collections (home_position, id) WHERE pinned;

-- Members of manual collections, in display order.
CREATE TABLE collection_items (
    collection_id BIGINT      NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    title_id      BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    position      INTEGER     NOT NULL DEFAULT 0,
    added_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (collection_id, title_id)
);
CREATE INDEX collection_items_title_idx ON collection_items (title_id);
