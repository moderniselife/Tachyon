-- Background media analysis: trickplay thumbnail sheets and intro/credits markers.

-- One row per file (no FK: files is partitioned, see 0002). The sheets are JPEGs on disk under
-- <cache_dir>/trickplay/<file_id>/sheet-<n>.jpg.
CREATE TABLE trickplay (
    file_id     BIGINT      PRIMARY KEY,
    title_id    BIGINT      REFERENCES titles (id) ON DELETE CASCADE,
    status      TEXT        NOT NULL DEFAULT 'ready' CHECK (status IN ('ready', 'failed')),
    interval_ms INTEGER     NOT NULL,
    tile_width  INTEGER     NOT NULL,
    tile_height INTEGER     NOT NULL,
    tile_columns INTEGER     NOT NULL,
    tile_rows   INTEGER     NOT NULL,
    thumb_count INTEGER     NOT NULL,
    sheet_count INTEGER     NOT NULL,
    error       TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX trickplay_title_idx ON trickplay (title_id);

-- Intro and credits positions per episode. A row with every marker null means "analysed, found
-- nothing", so the worker does not retry it.
CREATE TABLE media_markers (
    title_id         BIGINT      PRIMARY KEY REFERENCES titles (id) ON DELETE CASCADE,
    intro_start_ms   BIGINT,
    intro_end_ms     BIGINT,
    credits_start_ms BIGINT,
    -- 'audio' (fingerprint match), 'black', 'silence' or 'manual'
    source           TEXT        NOT NULL DEFAULT 'audio',
    detected_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
