-- Re-reading a music file under a better name moved its track to a new album but left the old
-- album (and sometimes its artist) behind, empty. Plays follow their track, then the empty
-- albums and artists go. From now on the tagger tidies up as it moves a track.
UPDATE music_plays p
   SET album_id = t.album_id, artist_id = t.artist_id
  FROM music_tracks t
 WHERE t.file_id = p.file_id
   AND (p.album_id <> t.album_id OR p.artist_id <> t.artist_id);

DELETE FROM music_albums a
 WHERE NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.album_id = a.id);

DELETE FROM music_artists ar
 WHERE NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.artist_id = ar.id)
   AND NOT EXISTS (SELECT 1 FROM music_albums a WHERE a.artist_id = ar.id);
