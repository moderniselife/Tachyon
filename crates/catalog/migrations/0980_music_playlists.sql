-- Music playlists: tracks (music files) in order, per profile.
CREATE TABLE music_playlists (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    profile_id  BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    name        TEXT        NOT NULL,
    description TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX music_playlists_profile_idx ON music_playlists (profile_id, updated_at DESC);

CREATE TABLE music_playlist_items (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    playlist_id BIGINT      NOT NULL REFERENCES music_playlists (id) ON DELETE CASCADE,
    file_id     BIGINT      NOT NULL,
    position    INTEGER     NOT NULL,
    added_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX music_playlist_items_idx ON music_playlist_items (playlist_id, position, id);
