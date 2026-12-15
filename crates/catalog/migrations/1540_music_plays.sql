-- What each profile listened to, for music picks ("Jump back in", "More from", "Because you
-- listen to"). One row per track started (repeats within ten minutes count once).
CREATE TABLE music_plays (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    file_id    BIGINT      NOT NULL,
    album_id   BIGINT      NOT NULL REFERENCES music_albums (id) ON DELETE CASCADE,
    artist_id  BIGINT      NOT NULL REFERENCES music_artists (id) ON DELETE CASCADE,
    played_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX music_plays_profile_idx ON music_plays (profile_id, played_at DESC);
CREATE INDEX music_plays_album_idx ON music_plays (album_id);
