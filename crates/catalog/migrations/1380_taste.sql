-- Taste: what each profile told us it loves (first-run onboarding, Settings › Your taste, the heart
-- on title pages), and the
-- signals Discover learns from beyond watch_state: title pages opened, Discover cards opened or
-- dismissed. Per profile, never per device: the first device a profile opens asks once.

CREATE TABLE taste_profiles (
    profile_id   BIGINT      PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    -- Finished the onboarding, or chose "Skip for now"; either way it isn't asked again.
    onboarded_at TIMESTAMPTZ,
    skipped_at   TIMESTAMPTZ,
    -- Genre buckets (discover.rs GENRES): loved, and "not for me".
    genres_love  TEXT[]      NOT NULL DEFAULT '{}',
    genres_avoid TEXT[]      NOT NULL DEFAULT '{}',
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- How a profile feels about a show, movie, season or episode: love (the heart), like, or dislike.
-- Onboarding picks are loves too (source 'onboarding').
CREATE TABLE title_ratings (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id   BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    rating     SMALLINT    NOT NULL CHECK (rating IN (-1, 1, 2)),
    source     TEXT        NOT NULL DEFAULT 'button',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, title_id)
);
CREATE INDEX title_ratings_title_idx ON title_ratings (title_id);

-- view: a title page was opened; open: a Discover card was opened; dismiss: "Not interested".
CREATE TABLE title_events (
    id         BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id   BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    kind       TEXT        NOT NULL CHECK (kind IN ('view', 'open', 'dismiss')),
    source     TEXT,
    at         TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX title_events_profile_idx ON title_events (profile_id, at DESC);
CREATE INDEX title_events_title_idx ON title_events (title_id);
