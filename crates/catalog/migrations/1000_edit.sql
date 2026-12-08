-- Manual metadata editing: fields an admin (or a Kodi .nfo file) has set by hand are locked, so
-- TMDB enrichment and re-matching never overwrite them. See crates/metadata/src/locks.rs for the
-- field names.
ALTER TABLE titles ADD COLUMN locked_fields TEXT[] NOT NULL DEFAULT '{}';

-- The year a title was first filed under. Ingest finds a title by (match_key, year); editing the
-- year (or fixing the match, which takes TMDB's year) must not make later files of the same
-- release create a second title, so lookups use this when set.
ALTER TABLE titles ADD COLUMN match_year INTEGER;

-- Titles that need a person's attention: no TMDB match, or a match the matcher was unsure about.
CREATE INDEX titles_review_idx ON titles (id)
    WHERE kind IN ('movie', 'show') AND tmdb_id IS NULL AND metadata ? 'enrichedAt';
