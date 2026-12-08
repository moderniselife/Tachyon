-- Chapters of a file, from the probe (ffprobe -show_chapters).
CREATE TABLE file_chapters (
    file_id  BIGINT  NOT NULL,
    idx      INTEGER NOT NULL,
    start_ms BIGINT  NOT NULL,
    end_ms   BIGINT  NOT NULL,
    title    TEXT,
    PRIMARY KEY (file_id, idx)
);
