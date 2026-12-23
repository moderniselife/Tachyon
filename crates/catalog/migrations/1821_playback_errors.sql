-- Every playback failure people (and the health check) ran into, so the admin page can group the
-- same error across titles and channels and say whether it is a Tachyon bug or a source problem.
-- Kept 30 days. `message` is the technical text with addresses taken out; `code` is the API's
-- error code (docs/api.md, "Playback errors").
CREATE TABLE playback_errors (
    id           BIGSERIAL   PRIMARY KEY,
    at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    kind         TEXT        NOT NULL,  -- 'title', 'channel' or 'health' (the health check)
    subject_id   BIGINT,
    subject_name TEXT        NOT NULL DEFAULT '',
    code         TEXT        NOT NULL,
    message      TEXT        NOT NULL,
    client       TEXT        NOT NULL DEFAULT ''
);
CREATE INDEX playback_errors_at_idx ON playback_errors (at);
