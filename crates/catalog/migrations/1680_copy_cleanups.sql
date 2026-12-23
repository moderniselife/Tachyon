-- What the automatic local cache cleaned up, for the Copies page ("what was cleaned up recently").
-- One row per cached copy removed: what it was, how big, and why in plain words ("Watched and
-- nothing else needs it"). The server keeps the last month.
CREATE TABLE copy_cleanups (
    id       BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    title_id BIGINT      REFERENCES titles (id) ON DELETE SET NULL,
    label    TEXT        NOT NULL,
    bytes    BIGINT      NOT NULL DEFAULT 0,
    why      TEXT        NOT NULL
);
CREATE INDEX copy_cleanups_at_idx ON copy_cleanups (at DESC);
