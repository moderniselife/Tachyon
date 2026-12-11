-- What exactly is wrong, picked from a list ("Wrong audio language", "Keeps buffering"), on top
-- of the broad kind (video, audio, subtitle, other).
ALTER TABLE issues ADD COLUMN IF NOT EXISTS problem TEXT;
