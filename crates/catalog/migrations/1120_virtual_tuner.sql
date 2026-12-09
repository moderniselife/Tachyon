-- The built-in channels appear as a Live TV tuner of kind 'virtual' ("Tachyon channels").
ALTER TABLE tv_tuners DROP CONSTRAINT IF EXISTS tv_tuners_kind_check;
ALTER TABLE tv_tuners ADD CONSTRAINT tv_tuners_kind_check CHECK (kind IN ('hdhomerun', 'm3u', 'virtual'));
