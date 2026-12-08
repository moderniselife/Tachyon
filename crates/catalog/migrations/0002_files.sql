-- Globally unique file ids. The partitioned table's primary key must contain the
-- partition key (source_id), so it is (source_id, id); `id` itself stays globally unique
-- because it always comes from this sequence. Tables that refer to a file by `id` alone
-- (streams, index_entries) therefore carry no foreign key; see README.
CREATE SEQUENCE files_id_seq AS BIGINT;

CREATE TABLE files (
    id          BIGINT      NOT NULL DEFAULT nextval('files_id_seq'),
    source_id   BIGINT      NOT NULL REFERENCES sources (id),
    title_id    BIGINT      REFERENCES titles (id) ON DELETE SET NULL,
    path        TEXT        NOT NULL,
    size        BIGINT      NOT NULL,
    etag        TEXT,
    mtime       TIMESTAMPTZ,
    release     JSONB       NOT NULL DEFAULT '{}'::jsonb,
    state       TEXT        NOT NULL DEFAULT 'available'
                CHECK (state IN ('available', 'missing', 'dead')),
    probed_at   TIMESTAMPTZ,
    duration_ms BIGINT,
    container   TEXT,
    added_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (source_id, id),
    UNIQUE (source_id, path)
) PARTITION BY HASH (source_id);

ALTER SEQUENCE files_id_seq OWNED BY files.id;

DO $$
BEGIN
    FOR i IN 0..7 LOOP
        EXECUTE format(
            'CREATE TABLE files_p%s PARTITION OF files FOR VALUES WITH (MODULUS 8, REMAINDER %s)',
            i, i);
    END LOOP;
END $$;

-- Lookup of a file by id alone (child tables carry only the id).
CREATE INDEX files_id_idx ON files (id);
-- Files of a title; only available ones matter for playability.
CREATE INDEX files_title_idx ON files (title_id) WHERE title_id IS NOT NULL;
CREATE INDEX files_title_available_idx ON files (title_id)
    WHERE title_id IS NOT NULL AND state = 'available';
-- Probe queue: oldest available file that was never probed.
CREATE INDEX files_probe_queue_idx ON files (added_at, id)
    WHERE state = 'available' AND probed_at IS NULL;
-- Files that still need matching to a title.
CREATE INDEX files_unmatched_idx ON files (added_at, id) WHERE title_id IS NULL;

-- Tracks of a file. No FK to files (see above); rows are removed by Catalog::delete_file.
CREATE TABLE streams (
    file_id    BIGINT   NOT NULL,
    idx        INTEGER  NOT NULL,
    kind       TEXT     NOT NULL CHECK (kind IN ('video', 'audio', 'subtitle')),
    codec      TEXT,
    language   TEXT,
    channels   INTEGER,
    bitrate    BIGINT,
    width      INTEGER,
    height     INTEGER,
    hdr        TEXT,
    is_default BOOLEAN  NOT NULL DEFAULT false,
    PRIMARY KEY (file_id, idx)
);

-- Cached open index or start chunk for a file.
CREATE TABLE index_entries (
    file_id   BIGINT      NOT NULL,
    kind      TEXT        NOT NULL CHECK (kind IN ('open_index', 'start_chunk')),
    bytes     BIGINT      NOT NULL,
    location  TEXT        NOT NULL,
    last_used TIMESTAMPTZ NOT NULL DEFAULT now(),
    created   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (file_id, kind)
);
-- Eviction scans oldest-used first.
CREATE INDEX index_entries_last_used_idx ON index_entries (last_used);
