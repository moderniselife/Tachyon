-- A live channel whose source keeps failing (403, "channel not found", I/O errors, no answer) is
-- marked down for a while: left out of the lists and the guide, checked again later, and shown
-- again when a check or a play works. `fail_streak` counts upstream failures in a row,
-- `down_until` is when it comes back for another try, and `down_count` makes each stay down
-- longer than the last (1 hour, 2, 4, ... up to a day).
ALTER TABLE tv_channel_health
    ADD COLUMN fail_streak INTEGER     NOT NULL DEFAULT 0,
    ADD COLUMN down_until  TIMESTAMPTZ,
    ADD COLUMN down_count  INTEGER     NOT NULL DEFAULT 0;

-- Channels already shown as "Not working" (score 0.1 or less) whose last outcome was a failure
-- start out down for an hour; the background check then looks at them and lets the working ones
-- back. Others keep counting from zero.
UPDATE tv_channel_health
   SET fail_streak = 3, down_count = 1, down_until = now() + interval '1 hour'
 WHERE score <= 0.1 AND last_fail IS NOT NULL AND (last_ok IS NULL OR last_fail > last_ok)
   AND last_fail > now() - interval '3 days';

CREATE INDEX tv_channel_health_down_idx ON tv_channel_health (down_until) WHERE down_until IS NOT NULL;
