-- Two kinds of local copy. `kept`: copied by hand, never cleaned up by the server. `cached`: picked
-- by the automatic local cache (a later change), cleaned up when its reason is gone.
--
-- `local_copies` is one row per file that exists on local disk because of a copy: it outlives the
-- `copy_jobs` row (the Copies page can clear finished jobs). `dest_file_id` is the local file; there
-- is no foreign key to `files` (it is partitioned, see 0002), so a deleted file leaves a row that
-- readers join away and the server tidies.
--
-- `reason` is plain words for the Copies page ("Next up for Joe"); a kept copy leaves it empty and
-- the page says "Kept by <user>". `score` ranks cached copies (low goes first when space is needed).
-- `wanted_at` is the last time the cache still wanted the copy.

ALTER TABLE copy_jobs
    ADD COLUMN kind   TEXT NOT NULL DEFAULT 'kept' CHECK (kind IN ('kept', 'cached')),
    ADD COLUMN reason TEXT NOT NULL DEFAULT '',
    ADD COLUMN score  REAL NOT NULL DEFAULT 0;

CREATE TABLE local_copies (
    dest_file_id BIGINT      PRIMARY KEY,
    title_id     BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    src_file_id  BIGINT,
    kind         TEXT        NOT NULL DEFAULT 'kept' CHECK (kind IN ('kept', 'cached')),
    reason       TEXT        NOT NULL DEFAULT '',
    score        REAL        NOT NULL DEFAULT 0,
    bytes        BIGINT      NOT NULL DEFAULT 0,
    kept_by      BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    wanted_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX local_copies_title_idx ON local_copies (title_id);
CREATE INDEX local_copies_kind_idx ON local_copies (kind, score);

-- Every copy made so far was made by hand: keep them all, so nothing that exists is ever cleaned up.
INSERT INTO local_copies (dest_file_id, title_id, src_file_id, kind, bytes, kept_by, created_at)
SELECT sh.shadowed_by, lf.title_id, sh.file_id, 'kept', lf.size,
       (SELECT u.id FROM users u WHERE u.id = j.requested_by), sh.created_at
FROM file_shadows sh
JOIN files lf ON lf.id = sh.shadowed_by
LEFT JOIN copy_jobs j ON j.id = sh.job_id
WHERE sh.reason = 'copied-locally' AND lf.title_id IS NOT NULL
ON CONFLICT DO NOTHING;
