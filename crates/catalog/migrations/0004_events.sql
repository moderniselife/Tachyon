-- Ingest log, fed by source file events (e.g. SchroDrive over NATS).
CREATE TABLE file_events (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    source_id    BIGINT      NOT NULL REFERENCES sources (id),
    path         TEXT        NOT NULL,
    event        TEXT        NOT NULL CHECK (event IN ('added', 'changed', 'removed')),
    payload      JSONB       NOT NULL DEFAULT '{}'::jsonb,
    received_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- claimed_at is a lease: a worker that claims an event and dies releases it after the lease
    claimed_at   TIMESTAMPTZ,
    processed_at TIMESTAMPTZ
);
-- The queue: only unprocessed rows are indexed, so it stays small however long the log grows.
CREATE INDEX file_events_queue_idx ON file_events (id) WHERE processed_at IS NULL;
CREATE INDEX file_events_source_path_idx ON file_events (source_id, path);
