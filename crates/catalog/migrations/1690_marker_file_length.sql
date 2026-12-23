-- Which file the intro and credits positions were found in: its length. A title can have several
-- files (4K, 1080p, other releases) and their cuts differ by seconds to minutes, so positions
-- from one file are wrong in another (Skip intro came up after the intro had ended). The API only
-- gives positions to a file of the same length. NULL (hand-set markers, or unknown) fits any file.
ALTER TABLE media_markers ADD COLUMN file_duration_ms BIGINT;

-- Rows already there were found in the title's largest available file (what the analysis reads).
UPDATE media_markers m
   SET file_duration_ms = (
       SELECT f.duration_ms FROM files f
        WHERE f.title_id = m.title_id AND f.state = 'available' AND f.duration_ms IS NOT NULL
        ORDER BY f.size DESC, f.id LIMIT 1)
 WHERE m.source <> 'manual';
