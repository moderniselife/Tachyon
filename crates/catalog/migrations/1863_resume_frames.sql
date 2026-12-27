-- The frame a person stopped at, for the Continue watching cards of films and episodes that have
-- no picture and no scrub previews (trickplay) yet. The server cuts one frame out of the file with
-- a seek when somebody stops watching (a few reads, not the whole file) and keeps it as artwork
-- (`art_key` is its key in the art cache). Once the title has previews, the frame cut from
-- those is used and these rows are deleted.
CREATE TABLE resume_frames (
    title_id    BIGINT      NOT NULL REFERENCES titles (id) ON DELETE CASCADE,
    -- where in the file the frame is from, a whole number of ten seconds
    position_ms BIGINT      NOT NULL,
    art_key     TEXT        NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (title_id, position_ms)
);
