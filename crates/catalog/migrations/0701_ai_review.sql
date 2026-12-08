-- The organisation assistant's review queue: what the LLM proposes for files the matcher
-- could not place or may have misplaced. Nothing changes until an admin accepts (or
-- auto-apply is on and the confidence clears the threshold).
CREATE TABLE ai_proposals (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    file_id     BIGINT      NOT NULL,
    source_id   BIGINT      NOT NULL,
    path        TEXT        NOT NULL,
    -- unmatched | misfiled | low-confidence
    reason      TEXT        NOT NULL,
    status      TEXT        NOT NULL DEFAULT 'pending'
                CHECK (status IN ('pending', 'accepted', 'rejected', 'undone')),
    -- the title the file is linked to when the proposal was made
    current_title_id BIGINT,
    -- {action: match|create|none, titleId, kind, name, year, show, season, episode, ...}
    proposal    JSONB       NOT NULL,
    confidence  REAL        NOT NULL,
    explanation TEXT        NOT NULL,
    model       TEXT,
    auto        BOOLEAN     NOT NULL DEFAULT false,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    decided_at  TIMESTAMPTZ,
    decided_by  BIGINT      REFERENCES users (id) ON DELETE SET NULL
);
CREATE INDEX ai_proposals_status_idx ON ai_proposals (status, confidence DESC, id);
CREATE INDEX ai_proposals_file_idx ON ai_proposals (file_id);

-- Every change the assistant made (or undid), with what it looked like before and after.
CREATE TABLE ai_audit (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    proposal_id BIGINT      REFERENCES ai_proposals (id) ON DELETE SET NULL,
    file_id     BIGINT      NOT NULL,
    action      TEXT        NOT NULL CHECK (action IN ('accept', 'auto-apply', 'undo')),
    before      JSONB       NOT NULL,
    after       JSONB       NOT NULL,
    actor       BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    at          TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX ai_audit_at_idx ON ai_audit (at DESC, id DESC);
