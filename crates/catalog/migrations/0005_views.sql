-- File counts per title (directly attached files only).
CREATE VIEW title_file_counts AS
SELECT title_id,
       count(*) FILTER (WHERE state = 'available') AS available_files,
       count(*)                                    AS total_files
FROM files
WHERE title_id IS NOT NULL
GROUP BY title_id;

-- A title is playable while any of its files, or any descendant's file, is available:
-- an episode via its own files, a season via its episodes, a show via season -> episode.
-- Scans every available file; filter by id/library when joining, or use Catalog::is_playable.
CREATE VIEW playable_titles AS
WITH direct AS (
    SELECT DISTINCT title_id AS id FROM files WHERE state = 'available' AND title_id IS NOT NULL
), up1 AS (
    SELECT t.parent_id AS id FROM titles t JOIN direct d ON d.id = t.id WHERE t.parent_id IS NOT NULL
), up2 AS (
    SELECT t.parent_id AS id FROM titles t JOIN up1 u ON u.id = t.id WHERE t.parent_id IS NOT NULL
)
SELECT t.* FROM titles t
WHERE t.id IN (SELECT id FROM direct UNION SELECT id FROM up1 UNION SELECT id FROM up2);
