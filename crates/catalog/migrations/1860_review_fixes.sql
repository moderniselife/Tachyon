-- Live TV channels that never once worked: left out of every list while "Hide channels that never
-- worked" is on, and back by themselves when a check gets through (see chanhealth.rs).
ALTER TABLE tv_channels ADD COLUMN never_worked BOOLEAN NOT NULL DEFAULT FALSE;

-- Files the organisation assistant couldn't make sense of. Without this every scan asked about
-- the same ones again.
CREATE TABLE ai_organise_failures (
    file_id BIGINT      PRIMARY KEY,
    tries   INT         NOT NULL DEFAULT 1,
    reason  TEXT        NOT NULL,
    last_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Lessons of courses are filed by their folders, not as films or shows.
DELETE FROM ai_proposals p USING files f
 WHERE f.source_id = p.source_id AND f.id = p.file_id AND p.status = 'pending' AND f.release ? 'course';
