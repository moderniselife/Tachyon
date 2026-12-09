-- Wrong-language copies (a German or French dub of a title whose audio should be English) and
-- their replacement. One row per movie, or per season of a show; detection (a daily SQL pass)
-- keeps them current, admins (or the automatic mode) act on them.

-- A copy that was replaced and hidden from Tachyon's catalog. The file itself is never touched;
-- `suppressed` stops a rescan of the source from bringing it back.
ALTER TABLE files ADD COLUMN suppressed BOOLEAN NOT NULL DEFAULT false;

CREATE TABLE language_items (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- the movie, or the show (with `season` set)
    title_id    BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    season      INTEGER,
    -- the flagged episodes of that season, and whether they are all it has
    episodes    INTEGER[]   NOT NULL DEFAULT '{}',
    whole       BOOLEAN     NOT NULL DEFAULT false,
    -- audio languages found (ISO 639-1)
    found       TEXT[]      NOT NULL DEFAULT '{}',
    -- the wrong-language copies this item covers (kept while it is open)
    file_ids    BIGINT[]    NOT NULL DEFAULT '{}',
    -- open: to search; review: a release is proposed; sent: with the download client;
    -- closed: replaced; ignored: an admin said leave it
    status      TEXT        NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'review', 'sent', 'closed', 'ignored')),
    -- raised by an admin on a title page: always goes to review, whatever the mode
    manual      BOOLEAN     NOT NULL DEFAULT false,
    proposal    JSONB       NOT NULL DEFAULT '[]',
    tried       JSONB       NOT NULL DEFAULT '[]',
    detail      TEXT,
    attempts    INTEGER     NOT NULL DEFAULT 0,
    next_try_at TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX language_items_uq ON language_items (title_id, (coalesce(season, -1)));
CREATE INDEX language_items_queue_idx ON language_items (status, next_try_at);
