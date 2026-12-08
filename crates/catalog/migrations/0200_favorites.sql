-- Favorites per profile (Jellyfin "IsFavorite"). Only the Jellyfin-compatible API uses it.
CREATE TABLE user_favorites (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id   BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, title_id)
);
CREATE INDEX user_favorites_title_idx ON user_favorites (title_id);
