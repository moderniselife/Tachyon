-- The AI match assistant works continuously, so what it costs is counted (millionths of a
-- dollar, from the model's token prices) against a monthly spending cap, and what it has
-- matched is remembered (a merged title is gone, so its match cannot be counted afterwards).
ALTER TABLE ai_usage ADD COLUMN cost_micro BIGINT NOT NULL DEFAULT 0;

CREATE TABLE ai_match_progress (
    id          INT         PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    matched     BIGINT      NOT NULL DEFAULT 0,
    merged      BIGINT      NOT NULL DEFAULT 0,
    proposals   BIGINT      NOT NULL DEFAULT 0,
    since       TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_run_at TIMESTAMPTZ,
    last_result TEXT
);
INSERT INTO ai_match_progress (id) VALUES (1);
