-- YouTube through Tachyon. A sign-in is a set of browser cookies (yt-dlp's only way in): each
-- profile can add its own, and the admin can add one that every profile without its own uses.
-- Cookies are never returned by the API. Non-secret options live in the `youtube` setting.
CREATE TABLE youtube_links (
    profile_id   BIGINT      PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    cookies      TEXT        NOT NULL,
    -- add what's played here to the account's YouTube watch history
    mark_watched BOOLEAN     NOT NULL DEFAULT true,
    checked_at   TIMESTAMPTZ,
    error        TEXT,
    linked_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE youtube_server_account (
    id         BOOLEAN     PRIMARY KEY DEFAULT true CHECK (id),
    cookies    TEXT        NOT NULL,
    checked_at TIMESTAMPTZ,
    error      TEXT,
    linked_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- What each profile played through Tachyon: Continue watching and resume.
CREATE TABLE youtube_progress (
    profile_id BIGINT           NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    video_id   TEXT             NOT NULL,
    title      TEXT             NOT NULL,
    channel    TEXT,
    channel_id TEXT,
    thumbnail  TEXT,
    duration_s DOUBLE PRECISION,
    position_s DOUBLE PRECISION NOT NULL DEFAULT 0,
    finished   BOOLEAN          NOT NULL DEFAULT false,
    updated_at TIMESTAMPTZ      NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, video_id)
);
CREATE INDEX youtube_progress_recent_idx ON youtube_progress (profile_id, updated_at DESC);
