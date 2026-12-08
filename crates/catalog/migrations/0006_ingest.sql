-- Ingest matching: a normalised title key (release-parser `normalize_title`), so "Spider-Man"
-- and "Spider Man" are one title. Deliberately not unique: the natural unique index on
-- lower(name) still guards exact duplicates, and the ingester resolves the rest in one batch.
ALTER TABLE titles ADD COLUMN match_key TEXT;
UPDATE titles SET match_key = lower(name) WHERE kind IN ('movie', 'show');
CREATE INDEX titles_match_idx ON titles (kind, match_key, (coalesce(year, 0)))
    WHERE kind IN ('movie', 'show');

-- Paths of one source in a state (reconcile after a full walk) are served by UNIQUE (source_id, path).
