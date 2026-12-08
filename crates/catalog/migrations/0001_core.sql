-- Extensions: trigram similarity for title search.
CREATE EXTENSION IF NOT EXISTS pg_trgm;

-- One row per debrid account / WebDAV server / local folder.
CREATE TABLE sources (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name           TEXT        NOT NULL UNIQUE,
    kind           TEXT        NOT NULL CHECK (kind IN ('http', 'local')),
    config         JSONB       NOT NULL DEFAULT '{}'::jsonb,
    health         TEXT        NOT NULL DEFAULT 'unknown'
                   CHECK (health IN ('unknown', 'healthy', 'degraded', 'down')),
    latency_p50_ms INTEGER,
    latency_p95_ms INTEGER,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A library (Movies, Shows, Anime). `rules` says which sources/paths feed it.
CREATE TABLE libraries (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name       TEXT        NOT NULL UNIQUE,
    kind       TEXT        NOT NULL CHECK (kind IN ('movies', 'shows', 'anime', 'mixed')),
    rules      JSONB       NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One row per movie, show, season or episode. Browsing reads only this table.
CREATE TABLE titles (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind           TEXT        NOT NULL CHECK (kind IN ('movie', 'show', 'season', 'episode')),
    parent_id      BIGINT      REFERENCES titles (id) ON DELETE CASCADE,
    library_id     BIGINT      REFERENCES libraries (id) ON DELETE SET NULL,
    tmdb_id        BIGINT,
    tvdb_id        BIGINT,
    imdb_id        TEXT,
    name           TEXT        NOT NULL,
    sort_name      TEXT        NOT NULL,
    year           INTEGER,
    season_number  INTEGER,
    episode_number INTEGER,
    absolute_number INTEGER,
    air_date       DATE,
    overview       TEXT,
    metadata       JSONB       NOT NULL DEFAULT '{}'::jsonb,
    added_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- seasons and episodes have a parent, movies and shows do not
    CONSTRAINT titles_parent_ck CHECK ((kind IN ('movie', 'show')) = (parent_id IS NULL)),
    CONSTRAINT titles_season_ck CHECK (kind <> 'season' OR season_number IS NOT NULL),
    CONSTRAINT titles_episode_ck CHECK (kind <> 'episode' OR episode_number IS NOT NULL),
    -- full-text search over name + overview ('simple' config: no language assumptions)
    search         TSVECTOR GENERATED ALWAYS AS (
                       to_tsvector('simple', name || ' ' || coalesce(overview, ''))
                   ) STORED
);

-- Identity of titles, so upserts are idempotent.
CREATE UNIQUE INDEX titles_uq_tmdb ON titles (kind, tmdb_id)
    WHERE tmdb_id IS NOT NULL AND kind IN ('movie', 'show');
CREATE UNIQUE INDEX titles_uq_natural ON titles (kind, lower(name), (coalesce(year, 0)))
    WHERE tmdb_id IS NULL AND kind IN ('movie', 'show');
CREATE UNIQUE INDEX titles_uq_season ON titles (parent_id, season_number) WHERE kind = 'season';
CREATE UNIQUE INDEX titles_uq_episode ON titles (parent_id, episode_number) WHERE kind = 'episode';

-- Lookup by external id.
CREATE INDEX titles_tmdb_idx ON titles (tmdb_id) WHERE tmdb_id IS NOT NULL;
CREATE INDEX titles_tvdb_idx ON titles (tvdb_id) WHERE tvdb_id IS NOT NULL;
CREATE INDEX titles_imdb_idx ON titles (imdb_id) WHERE imdb_id IS NOT NULL;
-- Children of a parent, in display order.
CREATE INDEX titles_children_idx ON titles (parent_id, season_number, episode_number)
    WHERE parent_id IS NOT NULL;
-- Recently added per library (top-level titles only).
CREATE INDEX titles_recent_idx ON titles (library_id, added_at DESC, id DESC)
    WHERE kind IN ('movie', 'show');
-- Search.
CREATE INDEX titles_name_trgm_idx ON titles USING gin (name gin_trgm_ops);
CREATE INDEX titles_search_idx ON titles USING gin (search);
