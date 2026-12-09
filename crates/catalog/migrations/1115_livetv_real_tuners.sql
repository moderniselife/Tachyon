-- Real HDHomeRun devices: what the lineup says about each channel's streams (so playback picks
-- copy or transcode up front), copy-protected channels, and an optional device-side transcode profile.

ALTER TABLE tv_channels
    ADD COLUMN video_codec TEXT,
    ADD COLUMN audio_codec TEXT,
    ADD COLUMN drm         BOOLEAN NOT NULL DEFAULT FALSE;

-- HDHomeRun EXTEND/SCRIBE models: heavy, mobile, internet720, internet480, internet360, internet240.
ALTER TABLE tv_tuners ADD COLUMN device_transcode TEXT;

-- The directory index a tuner was created from ("Add from a folder"), so it can look for new files.
ALTER TABLE tv_tuners ADD COLUMN source_dir TEXT;
