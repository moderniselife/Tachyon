-- "Not interested" on a YouTube video or a whole channel: left out of the Recommended Tachyon
-- builds for the profile.
CREATE TABLE youtube_feedback (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    kind       TEXT        NOT NULL CHECK (kind IN ('video', 'channel')),
    target     TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, kind, target)
);
