-- Health canary: one row per run of the built-in self-test (every 15 minutes by default).
-- `results` holds the probes ({ probes: [...], sources: [...], host: {...} }); rows older than
-- 30 days are pruned by the canary itself.
CREATE TABLE canary_runs (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    duration_ms INTEGER     NOT NULL DEFAULT 0,
    ok          BOOLEAN     NOT NULL,
    results     JSONB       NOT NULL DEFAULT '{}'::jsonb
);

CREATE INDEX canary_runs_at_idx ON canary_runs (at DESC);
