-- Copy to local storage: files pulled from a remote source (WebDAV, debrid bridge) onto local disk.
--
-- `copy_jobs` is the queue: one row per file. The server's copy worker claims `queued` rows,
-- streams the file with one long range request into `<dest>.part`, renames it, and ingests it.
--
-- `file_shadows` hides a remote copy while its local copy exists: `file_id` is the remote file,
-- `shadowed_by` the local one. A shadow only counts while the local file is `available` (see
-- `tachyon_catalog::VERSION_SELECT`), so a deleted or missing local copy brings the remote one back
-- with no other bookkeeping. There is no foreign key to `files` (it is partitioned; see 0002).

CREATE TABLE copy_jobs (
    id           BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    batch_id     BIGINT,
    title_id     BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    src_file_id  BIGINT      NOT NULL,
    src_source   TEXT        NOT NULL,
    src_path     TEXT        NOT NULL,
    dest_source  TEXT        NOT NULL,
    dest_path    TEXT        NOT NULL,
    label        TEXT        NOT NULL DEFAULT '',
    status       TEXT        NOT NULL DEFAULT 'queued'
                 CHECK (status IN ('queued', 'running', 'paused', 'done', 'failed', 'cancelled')),
    bytes_total  BIGINT      NOT NULL DEFAULT 0,
    bytes_done   BIGINT      NOT NULL DEFAULT 0,
    attempts     INTEGER     NOT NULL DEFAULT 0,
    error        TEXT,
    -- Why a queued job is not moving ("waiting for playback to finish"), for the Copies page.
    note         TEXT,
    dest_file_id BIGINT,
    requested_by BIGINT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    started_at   TIMESTAMPTZ,
    finished_at  TIMESTAMPTZ,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
-- One live job per remote file.
CREATE UNIQUE INDEX copy_jobs_active_file_idx ON copy_jobs (src_file_id) WHERE status IN ('queued', 'running', 'paused');
CREATE INDEX copy_jobs_status_idx ON copy_jobs (status, id);
CREATE INDEX copy_jobs_title_idx ON copy_jobs (title_id);

CREATE TABLE file_shadows (
    file_id     BIGINT      PRIMARY KEY,
    shadowed_by BIGINT      NOT NULL,
    reason      TEXT        NOT NULL DEFAULT 'copied-locally',
    job_id      BIGINT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX file_shadows_by_idx ON file_shadows (shadowed_by);
