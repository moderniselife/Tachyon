-- Audiobooks found in a music library (tagged "Audiobook" or "Spoken Word", or kept in a folder
-- called "Audiobooks") were filed as albums, so they showed up in Music and the Audiobooks tab
-- stayed empty. The tagger now files them as audiobooks. This takes the ones already indexed out
-- of Music (tracks, plays, playlist entries, then the albums and artists left empty) and queues
-- their files to be read again, which creates the audiobooks in the books library (with no books
-- library nothing moves).  Same rule as
-- `tachyon_media::kinds::looks_like_audiobook`.
CREATE TEMP TABLE audiobook_tracks AS
SELECT t.file_id
  FROM music_tracks t
  LEFT JOIN media_files m ON m.file_id = t.file_id
 WHERE EXISTS (SELECT 1 FROM libraries WHERE kind = 'books')
   AND (lower(trim(coalesce(t.genre, ''))) ~ '(audiobook|audio book|spoken word)'
     OR lower(trim(coalesce(t.genre, ''))) = 'speech'
     OR ('/' || lower(coalesce(m.path, ''))) ~ '/audiobooks?/');

UPDATE media_files
   SET state = 'pending', attempts = 0, error = NULL, queued_at = now()
 WHERE file_id IN (SELECT file_id FROM audiobook_tracks);

DELETE FROM music_plays WHERE file_id IN (SELECT file_id FROM audiobook_tracks);
DELETE FROM music_playlist_items WHERE file_id IN (SELECT file_id FROM audiobook_tracks);
DELETE FROM music_tracks WHERE file_id IN (SELECT file_id FROM audiobook_tracks);

DELETE FROM music_albums a
 WHERE NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.album_id = a.id);

DELETE FROM music_artists ar
 WHERE NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.artist_id = ar.id)
   AND NOT EXISTS (SELECT 1 FROM music_albums a WHERE a.artist_id = ar.id);

DROP TABLE audiobook_tracks;
