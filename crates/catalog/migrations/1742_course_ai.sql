-- The AI's work on courses (optional: it needs an AI model set up in Settings).
--
-- course_hints say how a folder is read when its names alone do not tell:
--   root     key = folder     the folder is one course (its sub-folders are sections)
--   stray    key = file path  the file belongs to the course in value.course (a folder)
--   sections key = folder     value.sections = [{title, start}]: a flat course's sections
-- They are kept by rescans; deleting one puts the scan's own reading back.
CREATE TABLE course_hints (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    source_id   BIGINT      NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    kind        TEXT        NOT NULL CHECK (kind IN ('root', 'stray', 'sections')),
    key         TEXT        NOT NULL,
    value       JSONB       NOT NULL DEFAULT '{}'::jsonb,
    created_by  TEXT        NOT NULL DEFAULT 'ai',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (source_id, kind, key)
);

-- What the AI suggests for courses: the review queue behind the Courses tab of Review.
-- Sure suggestions are applied at once (auto); the rest wait for an admin.
--   details   proposal {title, instructor, description, category}
--   sections  proposal {sections: [{title, start}]} for a course whose folders are flat
--   merge     proposal {root, title}: sibling folders are sections of one course
--   stray     proposal {assignments: [{path, course}]}: loose files belong to courses
CREATE TABLE course_suggestions (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind        TEXT        NOT NULL CHECK (kind IN ('details', 'sections', 'merge', 'stray')),
    course_id   BIGINT      REFERENCES titles (id) ON DELETE SET NULL,
    source_id   BIGINT      NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    folder      TEXT        NOT NULL,
    proposal    JSONB       NOT NULL,
    confidence  REAL        NOT NULL,
    explanation TEXT        NOT NULL DEFAULT '',
    model       TEXT,
    status      TEXT        NOT NULL DEFAULT 'pending'
                CHECK (status IN ('pending', 'accepted', 'rejected', 'undone')),
    auto        BOOLEAN     NOT NULL DEFAULT false,
    -- what was there before an accepted suggestion, for undo
    before      JSONB       NOT NULL DEFAULT '{}'::jsonb,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    decided_at  TIMESTAMPTZ,
    decided_by  BIGINT      REFERENCES users (id) ON DELETE SET NULL
);
CREATE INDEX course_suggestions_status_idx ON course_suggestions (status, confidence DESC, id);
CREATE INDEX course_suggestions_course_idx ON course_suggestions (course_id);
