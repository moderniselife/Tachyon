-- Live TV networks. Which network a channel belongs to is derived by rules from its name, group
-- and tuner (see the livetv crate, `networks.rs`); these tables hold only what an admin changed
-- plus the colour worked out from a network's logo.

-- One row per network that has anything to remember. `name` and `colour` are admin choices (null
-- means the derived name and the default colour). `logo_colour` is the dominant saturated colour of
-- the network's logo, kept with the logo address it was worked out from so a new logo recomputes it.
CREATE TABLE tv_networks (
    key         TEXT        PRIMARY KEY,
    name        TEXT,
    colour      TEXT        CHECK (colour IS NULL OR colour ~ '^#[0-9a-fA-F]{6}$'),
    logo_colour TEXT        CHECK (logo_colour IS NULL OR logo_colour ~ '^#[0-9a-fA-F]{6}$'),
    logo_source TEXT,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- An admin's choice of network for one channel, overriding the derived one.
CREATE TABLE tv_channel_networks (
    channel_id  BIGINT      PRIMARY KEY REFERENCES tv_channels (id) ON DELETE CASCADE,
    network_key TEXT        NOT NULL,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX tv_channel_networks_key_idx ON tv_channel_networks (network_key);
