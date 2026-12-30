-- What was changed in Admin > Server settings: who, when, old and new value. A secret is only
-- ever recorded as "changed" (no value is stored), so it cannot be read back or undone.
CREATE TABLE settings_history (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    user_id    BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    user_name  TEXT        NOT NULL,
    key        TEXT        NOT NULL,
    -- null: no value stored (a secret)
    old_value  JSONB,
    new_value  JSONB,
    secret     BOOLEAN     NOT NULL DEFAULT false,
    -- change, reset, undo or restore
    action     TEXT        NOT NULL DEFAULT 'change'
);
CREATE INDEX settings_history_key_idx ON settings_history (key, id DESC);
