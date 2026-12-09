-- Collections built from TMDB's "belongs to collection" look titles up by that collection's name;
-- without an index each one read every title (a few hundred collections took 25 s to list).
CREATE INDEX IF NOT EXISTS titles_collection_name_idx ON titles ((metadata->'collection'->>'name'));
CREATE INDEX IF NOT EXISTS titles_collection_text_idx ON titles ((metadata->>'collection'));
