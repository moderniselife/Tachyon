-- Courses: a library kind for video courses (Udemy downloads, "100 Days of Code", ...).
--
-- A course is stored as a show, its sections as seasons and its lessons as episodes, so playing,
-- resuming, "watched", autoplay to the next lesson, subtitles and trickplay all use the normal
-- machinery. This migration adds what a show does not have: who teaches it, its category, the
-- files that go with a lesson (PDFs, zips, code), and each person's playback speed per course.
ALTER TABLE libraries DROP CONSTRAINT IF EXISTS libraries_kind_check;
ALTER TABLE libraries ADD CONSTRAINT libraries_kind_check
    CHECK (kind IN ('movies', 'shows', 'anime', 'mixed', 'music', 'photos', 'books', 'courses'));

-- One row per course: the show title it is stored as.
CREATE TABLE course_info (
    title_id    BIGINT      PRIMARY KEY REFERENCES titles (id) ON DELETE CASCADE,
    instructor  TEXT,
    category    TEXT,
    -- the folder the course was found in (source-relative, no leading or trailing slash)
    source_id   BIGINT      REFERENCES sources (id) ON DELETE SET NULL,
    folder      TEXT,
    -- what read the course and how sure it was: {"by": "scan" | "ai", "confidence": 0.93}
    detected    JSONB       NOT NULL DEFAULT '{}'::jsonb,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX course_info_folder_uq ON course_info (source_id, folder) WHERE folder IS NOT NULL;
CREATE INDEX course_info_category_idx ON course_info (category) WHERE category IS NOT NULL;

-- Files to download that go with a course: on a lesson, on a section, or on the whole course
-- (both lesson_id and section_id empty). The file stays where it is on its source.
CREATE TABLE course_resources (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    course_id   BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    section_id  BIGINT      REFERENCES titles (id) ON DELETE CASCADE,
    lesson_id   BIGINT      REFERENCES titles (id) ON DELETE CASCADE,
    name        TEXT        NOT NULL,
    -- pdf, archive, code, document, image, subtitle, other
    kind        TEXT        NOT NULL DEFAULT 'other',
    source_id   BIGINT      NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    path        TEXT        NOT NULL,
    size        BIGINT      NOT NULL DEFAULT 0,
    added_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT course_resources_one_owner CHECK (section_id IS NULL OR lesson_id IS NULL)
);
CREATE UNIQUE INDEX course_resources_file_uq ON course_resources (course_id, source_id, path);
CREATE INDEX course_resources_lesson_idx ON course_resources (lesson_id) WHERE lesson_id IS NOT NULL;
CREATE INDEX course_resources_section_idx ON course_resources (section_id) WHERE section_id IS NOT NULL;

-- A person's settings for one course: the playback speed they chose.
CREATE TABLE course_prefs (
    profile_id  BIGINT      NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    course_id   BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    speed       REAL        NOT NULL CHECK (speed >= 0.25 AND speed <= 4),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, course_id)
);
