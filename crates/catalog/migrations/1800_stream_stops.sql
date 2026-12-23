-- Streams an admin ended from Now Playing ("Stop" on one stream, or "Stop all streams" for
-- maintenance): who stopped what, for whom, and the message the viewer was shown. Names are copied
-- so the log survives renames and deletions. Live TV and YouTube streams have no play history, so
-- this one table covers every kind of stream.
CREATE TABLE stream_stops (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    stopped_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    admin_id     BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    admin_name   TEXT        NOT NULL,
    session_id   TEXT        NOT NULL,
    -- 'episode', 'movie', 'live' (a Live TV channel) or 'youtube'
    kind         TEXT        NOT NULL,
    title_name   TEXT        NOT NULL,
    user_name    TEXT        NOT NULL DEFAULT '',
    profile_name TEXT        NOT NULL DEFAULT '',
    client       TEXT        NOT NULL DEFAULT '',
    message      TEXT        NOT NULL DEFAULT '',
    -- stopped by "Stop all streams" rather than one by one
    all_streams  BOOLEAN     NOT NULL DEFAULT false
);
CREATE INDEX stream_stops_at_idx ON stream_stops (stopped_at DESC);
