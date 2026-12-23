-- "Leave out" on the copies found among the files that are in no library (files already in a
-- library through another source) is remembered apart from leaving a folder out.
ALTER TABLE library_left_out ADD COLUMN copies_only BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE library_left_out DROP CONSTRAINT library_left_out_pkey;
ALTER TABLE library_left_out ADD PRIMARY KEY (source, path_prefix, copies_only);
