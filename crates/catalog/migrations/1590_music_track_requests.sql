-- A single song can be requested from an artist's or an album's page, not just whole albums.
-- `ext_id` is its MusicBrainz recording id, or "dz:<id>" for a song from Deezer's top songs.
-- `album` is the album it's on, searched for when no release of the song alone is found.
ALTER TABLE extra_requests DROP CONSTRAINT extra_requests_kind_check;
ALTER TABLE extra_requests ADD CONSTRAINT extra_requests_kind_check
    CHECK (kind IN ('album', 'artist', 'audiobook', 'ebook', 'track'));
ALTER TABLE extra_requests ADD COLUMN album TEXT;
