-- Built-in TV channels (replace Tunarr + Syndicate): virtual channels, their planned
-- schedule, rotation state, filler lists, and import runs.

CREATE TABLE vchannels (
    id             BIGSERIAL   PRIMARY KEY,
    number         INTEGER     NOT NULL UNIQUE CHECK (number > 0),
    name           TEXT        NOT NULL,
    logo           TEXT,
    group_title    TEXT,
    -- syndicate-template: slots/pools/blocks/strips/rules; single-show: one show;
    -- manual: items placed by hand (imports); ai: template generated from `brief`.
    kind           TEXT        NOT NULL DEFAULT 'syndicate-template'
                   CHECK (kind IN ('syndicate-template', 'single-show', 'manual', 'ai')),
    template       JSONB       NOT NULL DEFAULT '{}'::jsonb,
    config         JSONB       NOT NULL DEFAULT '{}'::jsonb,
    brief          TEXT,
    -- fta: M from 19:30, MA15+ 20:30-05:00; subscription: MA15+ held until 20:30; kids: G/PG; none.
    classification TEXT        NOT NULL DEFAULT 'subscription'
                   CHECK (classification IN ('fta', 'subscription', 'kids', 'none')),
    enabled        BOOLEAN     NOT NULL DEFAULT TRUE,
    -- False while the library has nothing for the channel (it is not shown until it has).
    active         BOOLEAN     NOT NULL DEFAULT FALSE,
    filler_list_ids BIGINT[]   NOT NULL DEFAULT '{}',
    -- Imported/manual lineups may keep programmes that only a friend's Plex server has (remote refs).
    allow_friend_servers BOOLEAN NOT NULL DEFAULT FALSE,
    origin         TEXT        NOT NULL DEFAULT 'admin',
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One planned broadcast day of a channel. A provisional day is rebuilt while the library changes.
CREATE TABLE vchannel_days (
    channel_id  BIGINT      NOT NULL REFERENCES vchannels (id) ON DELETE CASCADE,
    day         DATE        NOT NULL,
    starts_at   TIMESTAMPTZ NOT NULL,
    ends_at     TIMESTAMPTZ NOT NULL,
    provisional BOOLEAN     NOT NULL DEFAULT FALSE,
    planned_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (channel_id, day)
);

CREATE TABLE vchannel_schedule (
    id          BIGSERIAL   PRIMARY KEY,
    channel_id  BIGINT      NOT NULL REFERENCES vchannels (id) ON DELETE CASCADE,
    day         DATE        NOT NULL,
    seq         INTEGER     NOT NULL,
    kind        TEXT        NOT NULL DEFAULT 'content' CHECK (kind IN ('content', 'gap')),
    starts_at   TIMESTAMPTZ NOT NULL,
    ends_at     TIMESTAMPTZ NOT NULL,
    -- the episode or movie; the file is chosen at playout when null
    title_id    BIGINT      REFERENCES titles (id) ON DELETE SET NULL,
    file_id     BIGINT,
    -- a programme on a friend's Plex server: {machineIdentifier, ratingKey, title, show, season,
    -- episode, durationMs, rating}; title_id is null. Only a shared-Plex source can play it.
    remote      JSONB,
    provisional BOOLEAN     NOT NULL DEFAULT FALSE,
    slot        TEXT,
    label       TEXT,
    FOREIGN KEY (channel_id, day) REFERENCES vchannel_days (channel_id, day) ON DELETE CASCADE
);
CREATE INDEX vchannel_schedule_time_idx ON vchannel_schedule (channel_id, starts_at);
CREATE INDEX vchannel_schedule_end_idx ON vchannel_schedule (channel_id, ends_at);

-- Shuffle queues and ordered cursors. scope 'global' holds the show queues and movie history
-- shared by every channel; 'ch:<id>' holds that channel's ordered cursors.
CREATE TABLE vchannel_rotation (
    scope      TEXT        PRIMARY KEY,
    state      JSONB       NOT NULL DEFAULT '{}'::jsonb,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE vchannel_filler_lists (
    id         BIGSERIAL   PRIMARY KEY,
    name       TEXT        NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE vchannel_filler_items (
    id          BIGSERIAL PRIMARY KEY,
    list_id     BIGINT    NOT NULL REFERENCES vchannel_filler_lists (id) ON DELETE CASCADE,
    title_id    BIGINT    REFERENCES titles (id) ON DELETE CASCADE,
    file_id     BIGINT,
    duration_ms BIGINT,
    position    INTEGER   NOT NULL DEFAULT 0
);
CREATE INDEX vchannel_filler_items_idx ON vchannel_filler_items (list_id, position);

-- Imports from Tunarr and Syndicate: one run, and one row per item that was or was not matched.
CREATE TABLE vchannel_import_runs (
    id          BIGSERIAL   PRIMARY KEY,
    source      TEXT        NOT NULL CHECK (source IN ('tunarr', 'syndicate')),
    started_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ,
    ok          BOOLEAN,
    summary     JSONB       NOT NULL DEFAULT '{}'::jsonb,
    -- items: {status: matched|friend_server|unmatched, ...}
    report      JSONB       NOT NULL DEFAULT '[]'::jsonb
);

-- Prompts and answers of the AI channel features.
CREATE TABLE vchannel_ai_audit (
    id         BIGSERIAL   PRIMARY KEY,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    action     TEXT        NOT NULL,
    channel_id BIGINT      REFERENCES vchannels (id) ON DELETE SET NULL,
    prompt     TEXT        NOT NULL,
    response   TEXT,
    ok         BOOLEAN     NOT NULL DEFAULT TRUE,
    error      TEXT
);
