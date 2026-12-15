-- "Grown-ups only" recommendations for a profile shared with children: their cartoons in its
-- history don't count, and children's titles aren't suggested on it (they stay in the library).
ALTER TABLE profiles ADD COLUMN no_kids boolean NOT NULL DEFAULT false;
