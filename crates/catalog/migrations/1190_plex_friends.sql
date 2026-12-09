-- Streaming from friends' Plex servers: the Plex account link lives in `settings` (key
-- `plex_account`); the servers shared with that account, the libraries picked on them and what was
-- imported from them live here. A friend server's files sit in a source of kind `plex_remote`.
ALTER TABLE sources DROP CONSTRAINT IF EXISTS sources_kind_check;
ALTER TABLE sources ADD CONSTRAINT sources_kind_check CHECK (kind IN ('http', 'local', 'plex_remote'));

CREATE TABLE plex_servers (
    machine_id     TEXT        PRIMARY KEY,
    name           TEXT        NOT NULL,
    owner_name     TEXT,
    owned          BOOLEAN     NOT NULL DEFAULT false,
    -- the admin chose this server: its libraries can be picked and it can be played from
    enabled        BOOLEAN     NOT NULL DEFAULT false,
    access_token   TEXT        NOT NULL DEFAULT '',
    connections    JSONB       NOT NULL DEFAULT '[]'::jsonb,
    base_url       TEXT,
    source_name    TEXT,
    online         BOOLEAN,
    latency_ms     INTEGER,
    checked_at     TIMESTAMPTZ,
    error          TEXT,
    items_imported INTEGER     NOT NULL DEFAULT 0,
    last_import_at TIMESTAMPTZ,
    import_error   TEXT,
    seen_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE plex_libraries (
    machine_id     TEXT        NOT NULL REFERENCES plex_servers (machine_id) ON DELETE CASCADE,
    section_key    TEXT        NOT NULL,
    title          TEXT        NOT NULL,
    kind           TEXT        NOT NULL,
    enabled        BOOLEAN     NOT NULL DEFAULT false,
    items          INTEGER     NOT NULL DEFAULT 0,
    last_import_at TIMESTAMPTZ,
    -- the last pass that listed every item (a full rescan is not run more than once a day)
    last_full_at   TIMESTAMPTZ,
    -- newest `updatedAt` seen (unix seconds): the next incremental pass asks only for newer items
    updated_cursor BIGINT      NOT NULL DEFAULT 0,
    PRIMARY KEY (machine_id, section_key)
);

CREATE TABLE plex_remote_items (
    machine_id  TEXT    NOT NULL REFERENCES plex_servers (machine_id) ON DELETE CASCADE,
    rating_key  TEXT    NOT NULL,
    section_key TEXT    NOT NULL,
    title_id    BIGINT  NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    -- no foreign key: `files` is partitioned (see 0002)
    file_id     BIGINT  NOT NULL,
    -- the title exists only because of this item (not matched to a local title)
    created     BOOLEAN NOT NULL DEFAULT false,
    seen_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (machine_id, rating_key)
);
CREATE INDEX plex_remote_items_file_idx ON plex_remote_items (file_id);
CREATE INDEX plex_remote_items_title_idx ON plex_remote_items (title_id);
