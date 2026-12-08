-- Chapters of a file, from the probe (ffprobe -show_chapters).
CREATE TABLE file_chapters (
    file_id  BIGINT  NOT NULL,
    idx      INTEGER NOT NULL,
    start_ms BIGINT  NOT NULL,
    end_ms   BIGINT  NOT NULL,
    title    TEXT,
    PRIMARY KEY (file_id, idx)
);

-- Files whose chapters have been read (a file can have none), so a lazy backfill reads each once.
CREATE TABLE chapter_checks (
    file_id    BIGINT      PRIMARY KEY,
    checked_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
