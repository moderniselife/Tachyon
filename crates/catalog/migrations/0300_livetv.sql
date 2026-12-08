-- Live TV and DVR (Phase 6): tuner sources, channels, the guide, recording rules and recordings.

CREATE TABLE tv_tuners (
    id               BIGSERIAL   PRIMARY KEY,
    name             TEXT        NOT NULL UNIQUE,
    kind             TEXT        NOT NULL CHECK (kind IN ('hdhomerun', 'm3u')),
    url              TEXT        NOT NULL,
    xmltv_url        TEXT,
    -- Simultaneous streams: from discover.json for HDHomeRun, else configured.
    tuner_count      INT         NOT NULL DEFAULT 1 CHECK (tuner_count > 0),
    tuner_count_set  BOOLEAN     NOT NULL DEFAULT FALSE,
    enabled          BOOLEAN     NOT NULL DEFAULT TRUE,
    -- 'config' (from the config file; read-only in the admin API) or 'admin'.
    origin           TEXT        NOT NULL DEFAULT 'admin',
    last_refresh_at  TIMESTAMPTZ,
    last_error       TEXT,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE tv_channels (
    id          BIGSERIAL PRIMARY KEY,
    tuner_id    BIGINT    NOT NULL REFERENCES tv_tuners (id) ON DELETE CASCADE,
    -- Stable id within the tuner: lineupIdentifier, tvg-id, or the channel number.
    source_key  TEXT      NOT NULL,
    number      TEXT      NOT NULL,
    name        TEXT      NOT NULL,
    logo        TEXT,
    stream_url  TEXT      NOT NULL,
    hd          BOOLEAN   NOT NULL DEFAULT FALSE,
    group_title TEXT,
    -- The XMLTV channel id the guide for this channel was matched to.
    guide_id    TEXT,
    enabled     BOOLEAN   NOT NULL DEFAULT TRUE,
    sort_order  INT       NOT NULL DEFAULT 0,
    UNIQUE (tuner_id, source_key)
);
CREATE INDEX tv_channels_order_idx ON tv_channels (sort_order, id);

CREATE TABLE tv_favorites (
    profile_id BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    channel_id BIGINT      NOT NULL REFERENCES tv_channels (id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, channel_id)
);

CREATE TABLE tv_programmes (
    id           BIGSERIAL   PRIMARY KEY,
    channel_id   BIGINT      NOT NULL REFERENCES tv_channels (id) ON DELETE CASCADE,
    start_at     TIMESTAMPTZ NOT NULL,
    stop_at      TIMESTAMPTZ NOT NULL,
    title        TEXT        NOT NULL,
    subtitle     TEXT,
    description  TEXT,
    episode_num  TEXT,
    season       INT,
    episode      INT,
    categories   TEXT[]      NOT NULL DEFAULT '{}',
    icon         TEXT,
    is_new       BOOLEAN     NOT NULL DEFAULT FALSE,
    is_premiere  BOOLEAN     NOT NULL DEFAULT FALSE,
    UNIQUE (channel_id, start_at)
);
-- The guide grid asks for "channels X, time window Y": (channel, start) answers it from the index.
CREATE INDEX tv_programmes_stop_idx ON tv_programmes (stop_at);
CREATE INDEX tv_programmes_title_idx ON tv_programmes (lower(title));

CREATE TABLE tv_rules (
    id              BIGSERIAL   PRIMARY KEY,
    kind            TEXT        NOT NULL CHECK (kind IN ('series', 'keyword')),
    title           TEXT,
    keyword         TEXT,
    channel_id      BIGINT      REFERENCES tv_channels (id) ON DELETE CASCADE,
    new_only        BOOLEAN     NOT NULL DEFAULT FALSE,
    pad_before_secs INT         NOT NULL DEFAULT 0,
    pad_after_secs  INT         NOT NULL DEFAULT 0,
    -- Keep this many recorded episodes; older ones are deleted.
    keep_last       INT,
    enabled         BOOLEAN     NOT NULL DEFAULT TRUE,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE tv_recordings (
    id              BIGSERIAL   PRIMARY KEY,
    rule_id         BIGINT      REFERENCES tv_rules (id) ON DELETE SET NULL,
    channel_id      BIGINT      REFERENCES tv_channels (id) ON DELETE SET NULL,
    programme_id    BIGINT      REFERENCES tv_programmes (id) ON DELETE SET NULL,
    -- A copy of what is being recorded: the guide moves on, the recording stays.
    channel_name    TEXT        NOT NULL DEFAULT '',
    title           TEXT        NOT NULL,
    subtitle        TEXT,
    description     TEXT,
    episode_num     TEXT,
    season          INT,
    episode         INT,
    icon            TEXT,
    is_new          BOOLEAN     NOT NULL DEFAULT FALSE,
    start_at        TIMESTAMPTZ NOT NULL,
    stop_at         TIMESTAMPTZ NOT NULL,
    pad_before_secs INT         NOT NULL DEFAULT 0,
    pad_after_secs  INT         NOT NULL DEFAULT 0,
    -- scheduled | conflict | recording | recorded | failed | cancelled
    state           TEXT        NOT NULL DEFAULT 'scheduled',
    detail          TEXT,
    file_path       TEXT,
    size_bytes      BIGINT,
    started_at      TIMESTAMPTZ,
    finished_at     TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (channel_id, start_at)
);
CREATE INDEX tv_recordings_state_idx ON tv_recordings (state, start_at);
CREATE INDEX tv_recordings_rule_idx ON tv_recordings (rule_id);
