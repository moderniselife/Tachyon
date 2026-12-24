-- Folders the admin chose to leave out of every library ("Leave out" on a library suggestion).
-- They stay out of the suggestions and out of the "not in any library" count. An empty
-- path_prefix means the whole source.
CREATE TABLE library_left_out (
    source      TEXT        NOT NULL,
    path_prefix TEXT        NOT NULL DEFAULT '',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (source, path_prefix)
);
