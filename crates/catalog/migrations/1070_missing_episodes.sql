-- Requests for individual episodes (alongside whole seasons), which parts have arrived, and a
-- daily-refreshed copy of TMDB's season and episode lists for the "missing episodes" view.
ALTER TABLE media_requests
    ADD COLUMN episodes  JSONB,
    ADD COLUMN fulfilled JSONB NOT NULL DEFAULT '[]';
CREATE TABLE tmdb_show_cache (
    tmdb_id    BIGINT      PRIMARY KEY,
    fetched_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    data       JSONB       NOT NULL
);
