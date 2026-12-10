-- Copies someone marked as being in the wrong language (from a title, season or show page). The
-- mark is on the file: a new copy that arrives later (the English version) is judged afresh.
-- No foreign key to files: it is partitioned by source, so its key is (source_id, id); a mark
-- whose file is gone simply never matches again.
CREATE TABLE lang_wrong_files (
    file_id    BIGINT PRIMARY KEY,
    marked_by  BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
