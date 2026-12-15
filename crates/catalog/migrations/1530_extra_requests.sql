-- Requests for things that aren't films or shows: music (an album, or every studio album of an
-- artist, optionally watching it for new ones) and, later, audiobooks and e-books. `ext_id` is the
-- outside catalogue's id: a MusicBrainz release group or artist. An artist request's albums are
-- rows of their own with `parent_id` set.
CREATE TABLE extra_requests (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind        TEXT        NOT NULL CHECK (kind IN ('album', 'artist', 'audiobook', 'ebook')),
    ext_id      TEXT        NOT NULL,
    title       TEXT        NOT NULL,
    creator     TEXT,
    year        INTEGER,
    cover       TEXT,
    watch       BOOLEAN     NOT NULL DEFAULT false,
    parent_id   BIGINT      REFERENCES extra_requests (id) ON DELETE CASCADE,
    user_id     BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    profile_id  BIGINT,
    status      TEXT        NOT NULL DEFAULT 'pending'
                CHECK (status IN ('pending', 'approved', 'searching', 'sent', 'available', 'declined', 'failed')),
    detail      TEXT,
    tried       JSONB       NOT NULL DEFAULT '[]',
    attempts    INTEGER     NOT NULL DEFAULT 0,
    next_try_at TIMESTAMPTZ,
    checked_at  TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX extra_requests_once_idx ON extra_requests (kind, ext_id, user_id, (coalesce(profile_id, 0)));
CREATE INDEX extra_requests_work_idx ON extra_requests (status, next_try_at);
CREATE INDEX extra_requests_parent_idx ON extra_requests (parent_id);
