-- Bring-your-own-LLM features: monthly usage counters per feature (budgets), cached
-- "previously on" recaps, and each profile's preferred subtitle language.
CREATE TABLE ai_usage (
    month         TEXT   NOT NULL,
    feature       TEXT   NOT NULL,
    input_tokens  BIGINT NOT NULL DEFAULT 0,
    output_tokens BIGINT NOT NULL DEFAULT 0,
    audio_seconds BIGINT NOT NULL DEFAULT 0,
    requests      BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (month, feature)
);

-- One recap per profile and episode; `input_hash` covers what the profile had watched, so
-- the recap is rewritten when that changes.
CREATE TABLE ai_recaps (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id   BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    input_hash TEXT        NOT NULL,
    text       TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, title_id)
);

-- ISO 639-1 code ("en"); null = no preference.
ALTER TABLE profiles ADD COLUMN subtitle_language TEXT;
