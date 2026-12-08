-- A stored "has an available file somewhere below it" flag on every title, kept current by
-- statement-level triggers on files. Browsing filters on it instead of probing files per row,
-- so a library page costs the same at any depth and any library size.

ALTER TABLE titles ADD COLUMN playable BOOLEAN NOT NULL DEFAULT false;

-- Recompute the flag for the given movies/episodes, then their seasons, then their shows.
CREATE OR REPLACE FUNCTION tachyon_refresh_playable(ids BIGINT[]) RETURNS void
LANGUAGE plpgsql AS $$
DECLARE
    seasons BIGINT[];
    shows BIGINT[];
BEGIN
    IF ids IS NULL OR cardinality(ids) = 0 THEN
        RETURN;
    END IF;
    UPDATE titles t SET playable = x.p
    FROM (
        SELECT t2.id, EXISTS (SELECT 1 FROM files f WHERE f.title_id = t2.id AND f.state = 'available') AS p
        FROM titles t2 WHERE t2.id = ANY (ids) AND t2.kind IN ('movie', 'episode')
    ) x
    WHERE t.id = x.id AND t.playable IS DISTINCT FROM x.p;

    SELECT array_agg(DISTINCT parent_id) INTO seasons FROM titles WHERE id = ANY (ids) AND parent_id IS NOT NULL;
    IF seasons IS NOT NULL THEN
        UPDATE titles t SET playable = x.p
        FROM (
            SELECT s.id, EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = s.id AND c.playable) AS p
            FROM titles s WHERE s.id = ANY (seasons)
        ) x
        WHERE t.id = x.id AND t.playable IS DISTINCT FROM x.p;
        SELECT array_agg(DISTINCT parent_id) INTO shows FROM titles WHERE id = ANY (seasons) AND parent_id IS NOT NULL;
        IF shows IS NOT NULL THEN
            UPDATE titles t SET playable = x.p
            FROM (
                SELECT sh.id, EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = sh.id AND c.playable) AS p
                FROM titles sh WHERE sh.id = ANY (shows)
            ) x
            WHERE t.id = x.id AND t.playable IS DISTINCT FROM x.p;
        END IF;
    END IF;
END $$;

CREATE OR REPLACE FUNCTION tachyon_files_playable_ins() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM tachyon_refresh_playable(ARRAY(SELECT DISTINCT title_id FROM new_rows WHERE title_id IS NOT NULL));
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION tachyon_files_playable_upd() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM tachyon_refresh_playable(ARRAY(
        SELECT title_id FROM new_rows WHERE title_id IS NOT NULL
        UNION SELECT title_id FROM old_rows WHERE title_id IS NOT NULL));
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION tachyon_files_playable_del() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM tachyon_refresh_playable(ARRAY(SELECT DISTINCT title_id FROM old_rows WHERE title_id IS NOT NULL));
    RETURN NULL;
END $$;

CREATE TRIGGER files_playable_ins AFTER INSERT ON files
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION tachyon_files_playable_ins();
CREATE TRIGGER files_playable_upd AFTER UPDATE ON files
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION tachyon_files_playable_upd();
CREATE TRIGGER files_playable_del AFTER DELETE ON files
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION tachyon_files_playable_del();

-- Backfill: leaves, then seasons, then shows.
UPDATE titles t SET playable = true
WHERE t.kind IN ('movie', 'episode') AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = t.id AND f.state = 'available');
UPDATE titles t SET playable = true
WHERE t.kind = 'season' AND EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = t.id AND c.playable);
UPDATE titles t SET playable = true
WHERE t.kind = 'show' AND EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = t.id AND c.playable);

CREATE INDEX titles_browse_added_idx ON titles (library_id, added_at DESC, id DESC)
    WHERE kind IN ('movie', 'show') AND playable;
CREATE INDEX titles_browse_sort_idx ON titles (library_id, sort_name, id)
    WHERE kind IN ('movie', 'show') AND playable;
CREATE INDEX titles_browse_year_idx ON titles (library_id, year DESC NULLS LAST, sort_name, id)
    WHERE kind IN ('movie', 'show') AND playable;
