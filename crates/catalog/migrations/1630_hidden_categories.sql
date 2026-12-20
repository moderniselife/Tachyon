-- Categories a profile never wants to see (Anime, Reality...): titles in any of them are left out
-- of Home, Films, Shows and Search for that profile. Per profile, so each person on an account
-- chooses for themselves. `category_id` is a category id from crates/api/src/categories.rs.
CREATE TABLE profile_hidden_categories (
    profile_id  BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    category_id TEXT        NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, category_id)
);
