-- "Always show subtitles": on in the profile's preferred language for everything, fetched from
-- OpenSubtitles when a file has none.
ALTER TABLE profiles ADD COLUMN IF NOT EXISTS auto_subtitles boolean NOT NULL DEFAULT false;
