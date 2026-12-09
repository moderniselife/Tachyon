-- Hiding titles that are not in the owner's languages. Everything is materialised so browsing
-- never works it out per request: the flag is kept current by a background job (after each scan,
-- on ingest and probe, and on "Re-check now") that reads the dirty marks set below.
--
-- titles (movies and episodes):
--   lang_hidden  every available copy has audio only in languages nobody wants (rules applied);
--                seasons and shows carry it when everything playable below them is hidden
--   lang_unknown the audio language can't be told (listed for review, never hidden)
--   lang_found   the audio languages found when hidden (ISO 639-1)
--   lang_exempt  an admin said this movie or show is fine as it is (movies and shows only)
--   lang_kept    an admin chose to keep a hidden movie as it is and stop asking
--   lang_dirty   needs the rules run again
-- files:
--   lang_foreign this copy has no audio in a wanted language (stops it being the default version)

ALTER TABLE titles ADD COLUMN lang_hidden  BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE titles ADD COLUMN lang_unknown BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE titles ADD COLUMN lang_found   TEXT[]  NOT NULL DEFAULT '{}';
ALTER TABLE titles ADD COLUMN lang_exempt  BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE titles ADD COLUMN lang_kept    BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE titles ADD COLUMN lang_dirty   BOOLEAN NOT NULL DEFAULT true;
ALTER TABLE files  ADD COLUMN lang_foreign BOOLEAN NOT NULL DEFAULT false;

CREATE INDEX titles_lang_dirty_idx   ON titles (id) WHERE lang_dirty AND kind IN ('movie', 'episode');
CREATE INDEX titles_lang_hidden_idx  ON titles (kind, id) WHERE lang_hidden;
CREATE INDEX titles_lang_unknown_idx ON titles (kind, id) WHERE lang_unknown;
CREATE INDEX titles_lang_exempt_idx  ON titles (id) WHERE lang_exempt;

-- A movie or episode needs its verdict again when a copy of it appears, goes, or is probed.
CREATE OR REPLACE FUNCTION tachyon_lang_mark(ids BIGINT[]) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    IF ids IS NULL OR cardinality(ids) = 0 THEN
        RETURN;
    END IF;
    UPDATE titles SET lang_dirty = true WHERE id = ANY (ids) AND kind IN ('movie', 'episode') AND NOT lang_dirty;
END $$;

CREATE OR REPLACE FUNCTION tachyon_files_lang_ins() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM tachyon_lang_mark(ARRAY(SELECT DISTINCT title_id FROM new_rows WHERE title_id IS NOT NULL));
    RETURN NULL;
END $$;

-- Only changes that can alter a verdict count (not the worker's own lang_foreign writes).
CREATE OR REPLACE FUNCTION tachyon_files_lang_upd() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM tachyon_lang_mark(ARRAY(
        SELECT n.title_id FROM new_rows n JOIN old_rows o ON o.source_id = n.source_id AND o.id = n.id
        WHERE n.title_id IS NOT NULL
          AND (n.state, n.title_id, n.probed_at, n.suppressed, n.release) IS DISTINCT FROM (o.state, o.title_id, o.probed_at, o.suppressed, o.release)
        UNION
        SELECT o.title_id FROM new_rows n JOIN old_rows o ON o.source_id = n.source_id AND o.id = n.id
        WHERE o.title_id IS NOT NULL AND o.title_id IS DISTINCT FROM n.title_id));
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION tachyon_files_lang_del() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM tachyon_lang_mark(ARRAY(SELECT DISTINCT title_id FROM old_rows WHERE title_id IS NOT NULL));
    RETURN NULL;
END $$;

CREATE TRIGGER files_lang_ins AFTER INSERT ON files
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION tachyon_files_lang_ins();
CREATE TRIGGER files_lang_upd AFTER UPDATE ON files
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION tachyon_files_lang_upd();
CREATE TRIGGER files_lang_del AFTER DELETE ON files
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION tachyon_files_lang_del();

-- Seasons and shows: hidden when something is playable below and none of it is visible.
CREATE OR REPLACE FUNCTION tachyon_refresh_lang_hidden(leaves BIGINT[]) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    seasons BIGINT[];
    shows BIGINT[];
BEGIN
    IF leaves IS NULL OR cardinality(leaves) = 0 THEN
        RETURN;
    END IF;
    SELECT array_agg(DISTINCT parent_id) INTO seasons FROM titles WHERE id = ANY (leaves) AND kind = 'episode' AND parent_id IS NOT NULL;
    IF seasons IS NULL THEN
        RETURN;
    END IF;
    UPDATE titles t SET lang_hidden = x.h
    FROM (
        SELECT s.id, (s.playable AND NOT EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = s.id AND c.playable AND NOT c.lang_hidden)) AS h
        FROM titles s WHERE s.id = ANY (seasons)
    ) x
    WHERE t.id = x.id AND t.lang_hidden IS DISTINCT FROM x.h;
    SELECT array_agg(DISTINCT parent_id) INTO shows FROM titles WHERE id = ANY (seasons) AND parent_id IS NOT NULL;
    IF shows IS NOT NULL THEN
        UPDATE titles t SET lang_hidden = x.h
        FROM (
            SELECT sh.id, (sh.playable AND NOT EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = sh.id AND c.playable AND NOT c.lang_hidden)) AS h
            FROM titles sh WHERE sh.id = ANY (shows)
        ) x
        WHERE t.id = x.id AND t.lang_hidden IS DISTINCT FROM x.h;
    END IF;
END $$;
