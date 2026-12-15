-- Watch together for Live TV: a party plays a live channel instead of a title; changing channel
-- moves everyone.
ALTER TABLE watch_parties ALTER COLUMN title_id DROP NOT NULL;
ALTER TABLE watch_parties ADD COLUMN channel_id BIGINT REFERENCES tv_channels (id) ON DELETE CASCADE;
ALTER TABLE watch_parties ADD CONSTRAINT watch_parties_one_thing CHECK ((title_id IS NULL) <> (channel_id IS NULL));
