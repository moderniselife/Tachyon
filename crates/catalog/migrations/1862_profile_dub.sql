-- A profile's AI dubbing choice: the language it wants dubbed audio in (empty = none) and how the
-- dub is mixed with the original sound (duck = original kept quietly under the voices,
-- voice = voices only).
ALTER TABLE profiles ADD COLUMN dub_language TEXT;
ALTER TABLE profiles ADD COLUMN dub_mix TEXT NOT NULL DEFAULT 'duck' CHECK (dub_mix IN ('duck', 'voice'));
