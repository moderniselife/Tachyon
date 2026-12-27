-- "Tune your recommendations": titles a profile was asked about and didn't rate (ratings
-- themselves are hearts and user_ratings), and the occasional prompt on Home.
CREATE TABLE taste_answers (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id   BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    -- unseen: "Haven't seen it", not asked again; skip: asked again after a month.
    answer     TEXT        NOT NULL CHECK (answer IN ('unseen', 'skip')),
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, title_id)
);
CREATE INDEX taste_answers_title_idx ON taste_answers (title_id);

ALTER TABLE taste_profiles
    ADD COLUMN tune_prompt_at    TIMESTAMPTZ,
    ADD COLUMN tune_prompt_never BOOLEAN NOT NULL DEFAULT false;
