-- People, credits and TMDB collection details (filled by the metadata worker from TMDB).
CREATE TABLE people (
    id                    BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tmdb_id               BIGINT      NOT NULL UNIQUE,
    name                  TEXT        NOT NULL,
    -- Absolute image URL (TMDB), or null.
    photo                 TEXT,
    biography             TEXT,
    birthday              DATE,
    deathday              DATE,
    place_of_birth        TEXT,
    known_for_department  TEXT,
    -- The person's best known titles: [{tmdbId, kind, title, year, poster}]
    known_for             JSONB       NOT NULL DEFAULT '[]'::jsonb,
    -- Every credit TMDB lists: [{tmdbId, kind, title, year, poster, department, character, job}]
    filmography           JSONB       NOT NULL DEFAULT '[]'::jsonb,
    -- Null until the person's own page has been fetched.
    detail_at             TIMESTAMPTZ,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX people_name_idx ON people (lower(name));
CREATE INDEX people_pending_idx ON people (id) WHERE detail_at IS NULL;

-- Title to person. role: cast, director, writer, creator.
CREATE TABLE credits (
    id        BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    title_id  BIGINT  NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    person_id BIGINT  NOT NULL REFERENCES people (id) ON DELETE CASCADE,
    role      TEXT    NOT NULL CHECK (role IN ('cast', 'director', 'writer', 'creator')),
    character TEXT,
    job       TEXT,
    position  INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX credits_unique_idx ON credits (title_id, person_id, role, coalesce(job, ''));
CREATE INDEX credits_person_idx ON credits (person_id);
CREATE INDEX credits_title_idx ON credits (title_id, role, position);

-- A TMDB collection ("The Matrix Collection") with all its films, so films the library lacks
-- can be listed. collection_id links the Tachyon collection made for it.
CREATE TABLE tmdb_collections (
    tmdb_id       BIGINT      PRIMARY KEY,
    name          TEXT        NOT NULL,
    overview      TEXT,
    poster        TEXT,
    backdrop      TEXT,
    -- [{tmdbId, title, year, releaseDate, poster, overview}]
    parts         JSONB       NOT NULL DEFAULT '[]'::jsonb,
    collection_id BIGINT      REFERENCES collections (id) ON DELETE SET NULL,
    fetched_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Responses of the optional external sources (OMDb, fanart.tv, AniList), so a title is asked
-- about at most once per TTL.
CREATE TABLE external_cache (
    source     TEXT        NOT NULL,
    key        TEXT        NOT NULL,
    body       JSONB       NOT NULL,
    fetched_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (source, key)
);

-- Keyword chips on title pages search by keyword.
CREATE INDEX titles_keywords_idx ON titles USING gin ((metadata->'keywords'));
