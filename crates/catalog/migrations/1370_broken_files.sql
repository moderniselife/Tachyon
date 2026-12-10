-- Copies a source keeps refusing (a debrid torrent gone dead answers 503 for every file in it).
-- Failures are counted per file; three, over at least an hour, retire the copy: it is marked dead
-- with `broken_at`, so playback uses another copy and a title with none drops out of the
-- library. A re-sync leaves it dead for three days unless the file itself changes (a repaired
-- or replaced torrent), then it is tried again.
CREATE TABLE file_failures (
    file_id  BIGINT      PRIMARY KEY,
    count    INT         NOT NULL DEFAULT 1,
    first_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    reason   TEXT
);

ALTER TABLE files ADD COLUMN broken_at TIMESTAMPTZ;
