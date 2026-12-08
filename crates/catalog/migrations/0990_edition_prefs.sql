-- The edition a profile chose for a title (e.g. "Director's Cut"; '' = the standard cut), so
-- later plays without an explicit version pick the same edition.
CREATE TABLE profile_editions (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id   BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    edition    TEXT        NOT NULL,
    chosen_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, title_id)
);
