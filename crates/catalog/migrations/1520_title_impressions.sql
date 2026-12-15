-- What each profile was shown in rows and what it did with it, for recommendations: one running
-- total per profile and title (no log of scrolling). `exposure` counts showings weighted by how
-- visible the place was (first in a row counts fully, further along less) and fades over weeks.
CREATE TABLE title_impressions (
    profile_id  BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    title_id    BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    exposure    REAL        NOT NULL DEFAULT 0,
    shown       INT         NOT NULL DEFAULT 0,
    visible_ms  BIGINT      NOT NULL DEFAULT 0,
    focus_ms    BIGINT      NOT NULL DEFAULT 0,
    opened      INT         NOT NULL DEFAULT 0,
    last_shown  TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_opened TIMESTAMPTZ,
    PRIMARY KEY (profile_id, title_id)
);
