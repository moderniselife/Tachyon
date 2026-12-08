-- Native request fulfilment (no Seerr): which backend owns a request, what happened last, the
-- releases already tried, and when to try again.
ALTER TABLE media_requests
    ADD COLUMN backend     TEXT        NOT NULL DEFAULT 'seerr',
    ADD COLUMN detail      TEXT,
    ADD COLUMN tried       JSONB       NOT NULL DEFAULT '[]',
    ADD COLUMN attempts    INTEGER     NOT NULL DEFAULT 0,
    ADD COLUMN next_try_at TIMESTAMPTZ;
CREATE INDEX media_requests_queue_idx ON media_requests (status, next_try_at) WHERE backend = 'native';
