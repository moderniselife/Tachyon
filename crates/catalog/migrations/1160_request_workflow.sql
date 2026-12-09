-- Seerr-style request workflow: who decided and why, in-app notifications with per-user
-- preferences, and issues (problem reports) with their comments.
ALTER TABLE media_requests
    ADD COLUMN decided_by     BIGINT REFERENCES users (id) ON DELETE SET NULL,
    ADD COLUMN decided_at     TIMESTAMPTZ,
    ADD COLUMN decline_reason TEXT;
CREATE INDEX media_requests_status_idx ON media_requests (status, created_at DESC);

CREATE TABLE notifications (
    id         BIGSERIAL   PRIMARY KEY,
    user_id    BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind       TEXT        NOT NULL,
    title      TEXT        NOT NULL,
    body       TEXT        NOT NULL DEFAULT '',
    link       TEXT,
    image      TEXT,
    data       JSONB       NOT NULL DEFAULT '{}',
    read_at    TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX notifications_user_idx ON notifications (user_id, created_at DESC);
CREATE INDEX notifications_unread_idx ON notifications (user_id) WHERE read_at IS NULL;

CREATE TABLE notification_prefs (
    user_id BIGINT PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    prefs   JSONB  NOT NULL DEFAULT '{}'
);

CREATE TABLE issues (
    id          BIGSERIAL   PRIMARY KEY,
    user_id     BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    title_id    BIGINT      REFERENCES titles (id) ON DELETE SET NULL,
    title       TEXT        NOT NULL,
    media_type  TEXT        NOT NULL DEFAULT 'movie',
    tmdb_id     BIGINT,
    season      INTEGER,
    episode     INTEGER,
    kind        TEXT        NOT NULL CHECK (kind IN ('video', 'audio', 'subtitle', 'other')),
    status      TEXT        NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved')),
    resolved_by BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    resolved_at TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX issues_status_idx ON issues (status, updated_at DESC);
CREATE INDEX issues_title_idx ON issues (title_id);
CREATE INDEX issues_user_idx ON issues (user_id, created_at DESC);

CREATE TABLE issue_comments (
    id         BIGSERIAL   PRIMARY KEY,
    issue_id   BIGINT      NOT NULL REFERENCES issues (id) ON DELETE CASCADE,
    user_id    BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    body       TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX issue_comments_issue_idx ON issue_comments (issue_id, created_at);
