-- How reliably each live channel starts: from people playing it and from a background check of
-- internet channels. `score` is a moving average of recent outcomes (1 = started, 0 = didn't).
CREATE TABLE tv_channel_health (
    channel_id  BIGINT      PRIMARY KEY REFERENCES tv_channels (id) ON DELETE CASCADE,
    score       REAL        NOT NULL,
    ok          INTEGER     NOT NULL DEFAULT 0,
    fail        INTEGER     NOT NULL DEFAULT 0,
    last_ok     TIMESTAMPTZ,
    last_fail   TIMESTAMPTZ,
    last_error  TEXT,
    checked_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX tv_channel_health_checked_idx ON tv_channel_health (checked_at);
