//! The Plex account link and the friend-server options, kept in the `settings` table like the
//! other secrets (`plex_account` holds the token and is never returned by the API).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;

pub const ACCOUNT_KEY: &str = "plex_account";
pub const OPTIONS_KEY: &str = "plex_friends";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Account {
    pub token: String,
    pub username: String,
    pub linked_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// What to do with titles only a friend has.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FriendTitles {
    /// A separate "From friends" library (the default): never mixed into yours.
    #[default]
    Separate,
    /// In the library that fits (movies or shows), next to yours.
    Mixed,
    /// Not shown at all: friends' copies only appear as another way to watch titles you have.
    Hidden,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Transcode {
    /// Let the friend's server transcode when the device can't play the file as it is.
    #[default]
    Auto,
    /// Always read the file and let Tachyon convert it (uses more of your bandwidth).
    Never,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    /// Tachyon's own `X-Plex-Client-Identifier`, generated on first use.
    pub client_id: String,
    pub friend_titles: FriendTitles,
    /// Most streams at once to any one friend's server.
    pub max_streams: usize,
    pub transcode: Transcode,
    /// Whole-catalog rescans per server happen at most this often (hours; at least 24).
    pub full_rescan_hours: u32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            friend_titles: FriendTitles::Separate,
            max_streams: 2,
            transcode: Transcode::Auto,
            full_rescan_hours: 24,
        }
    }
}

pub async fn get_value(pool: &PgPool, key: &str) -> sqlx::Result<Option<Value>> {
    sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(key)
        .fetch_optional(pool)
        .await
}

pub async fn set_value(pool: &PgPool, key: &str, v: &Value) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()").bind(key).bind(v).execute(pool).await?;
    Ok(())
}

pub async fn account(pool: &PgPool) -> sqlx::Result<Option<Account>> {
    Ok(get_value(pool, ACCOUNT_KEY)
        .await?
        .and_then(|v| serde_json::from_value::<Account>(v).ok())
        .filter(|a| !a.token.is_empty()))
}

pub async fn options(pool: &PgPool) -> sqlx::Result<Options> {
    let mut o: Options = get_value(pool, OPTIONS_KEY)
        .await?
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    o.max_streams = o.max_streams.clamp(1, 20);
    o.full_rescan_hours = o.full_rescan_hours.max(24);
    Ok(o)
}

pub async fn save_options(pool: &PgPool, o: &Options) -> sqlx::Result<()> {
    set_value(
        pool,
        OPTIONS_KEY,
        &serde_json::to_value(o).expect("options serialize"),
    )
    .await
}
