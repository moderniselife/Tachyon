-- The NFO check looks for movies and shows it hasn't read yet every two minutes. Almost every
-- title has been read, so this index holds only the few that haven't, and the check stops
-- walking the whole library to find them.
CREATE INDEX titles_nfo_todo_idx ON titles (added_at DESC, id DESC)
    WHERE kind IN ('movie', 'show') AND NOT (metadata ? 'nfoCheckedAt');
