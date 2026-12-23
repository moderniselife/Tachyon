-- Files of courses libraries are marked `release.course` when they are read; a course is
-- rebuilt from the files under its folder, so they get a prefix index of their own (small:
-- only course files are in it).
CREATE INDEX files_course_path_idx ON files (source_id, path text_pattern_ops) WHERE release ? 'course';
