//! Postgres storage for channels, plans, rotation state and settings (migration `1110_channels.sql`).

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgPool, Row};

use crate::model::*;

pub const SETTINGS_KEY: &str = "channels";

#[derive(Debug)]
pub enum ChannelError {
    NotFound,
    Invalid(String),
    Conflict(String),
    Db(sqlx::Error),
}

impl std::fmt::Display for ChannelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChannelError::NotFound => write!(f, "no such channel"),
            ChannelError::Invalid(m) | ChannelError::Conflict(m) => write!(f, "{m}"),
            ChannelError::Db(e) => write!(f, "database error: {e}"),
        }
    }
}
impl std::error::Error for ChannelError {}

impl From<sqlx::Error> for ChannelError {
    fn from(e: sqlx::Error) -> Self {
        if let sqlx::Error::Database(d) = &e {
            if d.code().as_deref() == Some("23505") {
                return ChannelError::Conflict("a channel with that number already exists".into());
            }
        }
        ChannelError::Db(e)
    }
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub id: i64,
    pub number: i32,
    pub name: String,
    pub logo: Option<String>,
    pub group_title: Option<String>,
    pub kind: String,
    pub template: Value,
    pub config: Value,
    pub brief: Option<String>,
    pub classification: String,
    pub enabled: bool,
    pub active: bool,
    pub filler_list_ids: Vec<i64>,
    pub allow_friend_servers: bool,
    pub origin: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Channel {
    /// Nothing to air: a manual channel (imports) whose lineup has only flex or missing items,
    /// else an enabled channel the library has nothing for.
    pub fn is_empty(&self) -> bool {
        if self.kind == "manual" {
            !crate::model::lineup_of(&self.config)
                .iter()
                .any(|i| i.title_id.is_some() || (i.remote.is_some() && self.allow_friend_servers))
        } else {
            self.enabled && !self.active
        }
    }

    /// The channel as the planner sees it.
    pub fn spec(&self, settings: &Settings) -> ChannelSpec {
        let mut template: Template =
            serde_json::from_value(self.template.clone()).unwrap_or_default();
        if template.show.is_none() && self.kind == "single-show" {
            if let Some(s) = self.config.get("show").and_then(|v| v.as_str()) {
                template.show = Some(PoolRef::One(s.to_owned()));
            }
        }
        template.normalize(&settings.day_start);
        ChannelSpec {
            id: self.id,
            number: self.number,
            name: self.name.clone(),
            kind: self.kind.clone(),
            classification: self.classification.clone(),
            template,
            enabled: self.enabled,
            config: self.config.clone(),
            allow_friend_servers: self.allow_friend_servers,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewChannel {
    pub number: i32,
    pub name: String,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default)]
    pub group_title: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub template: Option<Value>,
    #[serde(default)]
    pub config: Option<Value>,
    #[serde(default)]
    pub brief: Option<String>,
    #[serde(default)]
    pub classification: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub filler_list_ids: Option<Vec<i64>>,
    #[serde(default)]
    pub allow_friend_servers: Option<bool>,
    #[serde(default)]
    pub origin: Option<String>,
}

/// Fields present in the body are changed; `logo`, `groupTitle` and `brief` may be set to null.
#[derive(Debug, Clone, Default)]
pub struct ChannelPatch(pub serde_json::Map<String, Value>);

const KINDS: [&str; 4] = ["syndicate-template", "single-show", "manual", "ai"];
const POLICIES: [&str; 4] = ["fta", "subscription", "kids", "none"];

fn validate(
    kind: &str,
    class: &str,
    template: &Value,
    number: i32,
    name: &str,
) -> Result<(), ChannelError> {
    if number <= 0 {
        return Err(ChannelError::Invalid("number must be positive".into()));
    }
    if name.trim().is_empty() {
        return Err(ChannelError::Invalid("name is required".into()));
    }
    if !KINDS.contains(&kind) {
        return Err(ChannelError::Invalid(format!(
            "kind must be one of {}",
            KINDS.join(", ")
        )));
    }
    if !POLICIES.contains(&class) {
        return Err(ChannelError::Invalid(format!(
            "classification must be one of {}",
            POLICIES.join(", ")
        )));
    }
    if serde_json::from_value::<Template>(template.clone()).is_err() {
        return Err(ChannelError::Invalid(
            "template is not valid (slots, pools, blocks)".into(),
        ));
    }
    Ok(())
}

pub async fn list_channels(pool: &PgPool) -> Result<Vec<Channel>, ChannelError> {
    Ok(sqlx::query_as("SELECT * FROM vchannels ORDER BY number")
        .fetch_all(pool)
        .await?)
}

pub async fn get_channel(pool: &PgPool, id: i64) -> Result<Channel, ChannelError> {
    sqlx::query_as("SELECT * FROM vchannels WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(ChannelError::NotFound)
}

pub async fn create_channel(pool: &PgPool, n: NewChannel) -> Result<Channel, ChannelError> {
    let kind = n
        .kind
        .clone()
        .unwrap_or_else(|| "syndicate-template".into());
    let class = n.classification.clone().unwrap_or_else(|| {
        if kind == "single-show" {
            "none".into()
        } else {
            "subscription".into()
        }
    });
    let template = n.template.clone().unwrap_or_else(|| json!({}));
    let mut config = n.config.clone().unwrap_or_else(|| json!({}));
    validate(&kind, &class, &template, n.number, &n.name)?;
    if kind == "single-show" {
        let has = template.get("show").is_some() || config.get("show").is_some();
        if !has {
            return Err(ChannelError::Invalid(
                "a single-show channel needs config.show (or template.show)".into(),
            ));
        }
    }
    if config.is_null() {
        config = json!({});
    }
    Ok(sqlx::query_as(
        "INSERT INTO vchannels (number, name, logo, group_title, kind, template, config, brief, classification, enabled, filler_list_ids, allow_friend_servers, origin)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) RETURNING *",
    )
    .bind(n.number)
    .bind(n.name.trim())
    .bind(&n.logo)
    .bind(&n.group_title)
    .bind(&kind)
    .bind(&template)
    .bind(&config)
    .bind(&n.brief)
    .bind(&class)
    .bind(n.enabled.unwrap_or(true))
    .bind(n.filler_list_ids.clone().unwrap_or_default())
    .bind(n.allow_friend_servers.unwrap_or(false))
    .bind(n.origin.clone().unwrap_or_else(|| "admin".into()))
    .fetch_one(pool)
    .await?)
}

pub async fn update_channel(
    pool: &PgPool,
    id: i64,
    patch: &ChannelPatch,
) -> Result<Channel, ChannelError> {
    let cur = get_channel(pool, id).await?;
    let p = &patch.0;
    let s = |k: &str| p.get(k).and_then(|v| v.as_str()).map(str::to_owned);
    let opt = |k: &str, cur: &Option<String>| -> Option<String> {
        match p.get(k) {
            Some(Value::Null) => None,
            Some(v) => v.as_str().map(str::to_owned),
            None => cur.clone(),
        }
    };
    let number = p
        .get("number")
        .and_then(|v| v.as_i64())
        .map(|n| n as i32)
        .unwrap_or(cur.number);
    let name = s("name").unwrap_or(cur.name.clone());
    let kind = s("kind").unwrap_or(cur.kind.clone());
    let class = s("classification").unwrap_or(cur.classification.clone());
    let template = p.get("template").cloned().unwrap_or(cur.template.clone());
    let config = p.get("config").cloned().unwrap_or(cur.config.clone());
    validate(&kind, &class, &template, number, &name)?;
    let enabled = p
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(cur.enabled);
    let allow = p
        .get("allowFriendServers")
        .and_then(|v| v.as_bool())
        .unwrap_or(cur.allow_friend_servers);
    let fillers: Vec<i64> = p
        .get("fillerListIds")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or(cur.filler_list_ids.clone());
    Ok(sqlx::query_as(
        "UPDATE vchannels SET number=$2, name=$3, logo=$4, group_title=$5, kind=$6, template=$7, config=$8, brief=$9, classification=$10, enabled=$11, filler_list_ids=$12, allow_friend_servers=$13, updated_at=now()
         WHERE id=$1 RETURNING *",
    )
    .bind(id)
    .bind(number)
    .bind(name.trim())
    .bind(opt("logo", &cur.logo))
    .bind(opt("groupTitle", &cur.group_title))
    .bind(&kind)
    .bind(&template)
    .bind(&config)
    .bind(opt("brief", &cur.brief))
    .bind(&class)
    .bind(enabled)
    .bind(&fillers)
    .bind(allow)
    .fetch_one(pool)
    .await?)
}

pub async fn delete_channel(pool: &PgPool, id: i64) -> Result<(), ChannelError> {
    let r = sqlx::query("DELETE FROM vchannels WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(ChannelError::NotFound);
    }
    Ok(())
}

// ------------------------------------------------------------------ settings

pub async fn load_settings(pool: &PgPool) -> Settings {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(SETTINGS_KEY)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

pub async fn save_settings(pool: &PgPool, s: &Settings) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = $2, updated_at = now()").bind(SETTINGS_KEY).bind(serde_json::to_value(s).unwrap_or_default()).execute(pool).await?;
    Ok(())
}

pub(crate) async fn load_kv(pool: &PgPool, key: &str) -> Option<Value> {
    sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(key)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

pub(crate) async fn save_kv(pool: &PgPool, key: &str, v: &Value) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = $2, updated_at = now()").bind(key).bind(v).execute(pool).await?;
    Ok(())
}

// ------------------------------------------------------------------ rotation state

pub async fn load_state(pool: &PgPool) -> Result<State, sqlx::Error> {
    let mut st = State::default();
    let rows: Vec<(String, Value)> = sqlx::query_as("SELECT scope, state FROM vchannel_rotation")
        .fetch_all(pool)
        .await?;
    for (scope, v) in rows {
        if scope == "global" {
            if let Ok(g) = serde_json::from_value::<State>(v) {
                st.queues = g.queues;
                st.movie_last = g.movie_last;
            }
        } else if let Ok(g) = serde_json::from_value::<State>(v) {
            st.cursors.extend(g.cursors);
        }
    }
    Ok(st)
}

pub async fn save_state(pool: &PgPool, st: &State) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let global = json!({ "queues": st.queues, "movie_last": st.movie_last });
    sqlx::query("INSERT INTO vchannel_rotation (scope, state) VALUES ('global', $1) ON CONFLICT (scope) DO UPDATE SET state = $1, updated_at = now()").bind(&global).execute(&mut *tx).await?;
    let mut per: std::collections::BTreeMap<String, serde_json::Map<String, Value>> =
        Default::default();
    for (k, v) in &st.cursors {
        let num = k.split('|').next().unwrap_or("0");
        per.entry(format!("ch:{num}"))
            .or_default()
            .insert(k.clone(), json!(v));
    }
    for (scope, cursors) in per {
        sqlx::query("INSERT INTO vchannel_rotation (scope, state) VALUES ($1, $2) ON CONFLICT (scope) DO UPDATE SET state = $2, updated_at = now()").bind(&scope).bind(json!({ "cursors": cursors })).execute(&mut *tx).await?;
    }
    tx.commit().await
}

// ------------------------------------------------------------------ plans

/// A stored broadcast day.
#[derive(Debug, Clone)]
pub struct StoredDay {
    pub day: NaiveDate,
    pub start_ms: i64,
    pub end_ms: i64,
    pub provisional: bool,
}

pub async fn stored_days(
    pool: &PgPool,
    channel_id: i64,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<StoredDay>, sqlx::Error> {
    let rows = sqlx::query("SELECT day, starts_at, ends_at, provisional FROM vchannel_days WHERE channel_id = $1 AND day BETWEEN $2 AND $3 ORDER BY day").bind(channel_id).bind(from).bind(to).fetch_all(pool).await?;
    Ok(rows
        .iter()
        .map(|r| StoredDay {
            day: r.get("day"),
            start_ms: r.get::<DateTime<Utc>, _>("starts_at").timestamp_millis(),
            end_ms: r.get::<DateTime<Utc>, _>("ends_at").timestamp_millis(),
            provisional: r.get("provisional"),
        })
        .collect())
}

pub(crate) const SHOW_JOIN: &str = "LEFT JOIN titles e ON e.id = s.title_id
     LEFT JOIN titles se ON se.id = e.parent_id AND se.kind = 'season'
     LEFT JOIN titles sh ON sh.kind = 'show' AND sh.id = COALESCE(se.parent_id, e.parent_id)";

/// Rebuild a stored day (for the cross-channel rules and previews).
pub async fn load_day(
    pool: &PgPool,
    channel: &ChannelSpec,
    d: &StoredDay,
) -> Result<DayPlan, sqlx::Error> {
    let q = format!(
        "SELECT s.kind, s.starts_at, s.ends_at, s.title_id, s.label, s.slot, s.remote, COALESCE(sh.name, e.name, '') AS title, (e.kind = 'episode') AS episode
         FROM vchannel_schedule s {SHOW_JOIN} WHERE s.channel_id = $1 AND s.day = $2 ORDER BY s.seq"
    );
    let rows = sqlx::query(&q)
        .bind(channel.id)
        .bind(d.day)
        .fetch_all(pool)
        .await?;
    let items = rows
        .iter()
        .map(|r| {
            let a: DateTime<Utc> = r.get("starts_at");
            let b: DateTime<Utc> = r.get("ends_at");
            let remote: Option<Value> = r.get("remote");
            let remote = remote.and_then(|v| serde_json::from_value::<RemoteRef>(v).ok());
            let title: String = r.get("title");
            Item {
                kind: if r.get::<String, _>("kind") == "gap" {
                    ItemKind::Gap
                } else {
                    ItemKind::Content
                },
                title_id: r.get::<Option<i64>, _>("title_id").unwrap_or(0),
                start_ms: a.timestamp_millis(),
                duration_ms: b.timestamp_millis() - a.timestamp_millis(),
                title: if title.is_empty() {
                    remote
                        .as_ref()
                        .map(|x| x.show.clone().unwrap_or_else(|| x.title.clone()))
                        .unwrap_or_default()
                } else {
                    title
                },
                label: r.get::<Option<String>, _>("label").unwrap_or_default(),
                level: 0,
                episode: r.get::<Option<bool>, _>("episode").unwrap_or(false),
                why: String::new(),
                slot: r.get::<Option<String>, _>("slot").unwrap_or_default(),
                remote,
            }
        })
        .collect();
    Ok(DayPlan {
        channel: channel.number,
        date: d.day,
        start_ms: d.start_ms,
        end_ms: d.end_ms,
        items,
    })
}

fn ts(ms: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp_millis(ms).unwrap_or_default()
}

/// Replace a channel's stored day.
pub async fn save_day(
    pool: &PgPool,
    channel_id: i64,
    plan: &DayPlan,
    provisional: bool,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM vchannel_days WHERE channel_id = $1 AND day = $2")
        .bind(channel_id)
        .bind(plan.date)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO vchannel_days (channel_id, day, starts_at, ends_at, provisional) VALUES ($1,$2,$3,$4,$5)").bind(channel_id).bind(plan.date).bind(ts(plan.start_ms)).bind(ts(plan.end_ms)).bind(provisional).execute(&mut *tx).await?;
    if !plan.items.is_empty() {
        let n = plan.items.len();
        let seq: Vec<i32> = (0..n as i32).collect();
        let kind: Vec<&str> = plan
            .items
            .iter()
            .map(|i| {
                if i.kind == ItemKind::Gap {
                    "gap"
                } else {
                    "content"
                }
            })
            .collect();
        let starts: Vec<DateTime<Utc>> = plan.items.iter().map(|i| ts(i.start_ms)).collect();
        let ends: Vec<DateTime<Utc>> = plan.items.iter().map(|i| ts(i.end_ms())).collect();
        let title: Vec<Option<i64>> = plan
            .items
            .iter()
            .map(|i| (i.kind == ItemKind::Content && i.title_id > 0).then_some(i.title_id))
            .collect();
        let slot: Vec<&str> = plan.items.iter().map(|i| i.slot.as_str()).collect();
        let label: Vec<String> = plan
            .items
            .iter()
            .map(|i| {
                if i.kind == ItemKind::Gap {
                    i.why.clone()
                } else if i.remote.is_some() {
                    format!("{} {}", i.title, i.label).trim().to_owned()
                } else {
                    i.label.clone()
                }
            })
            .collect();
        let remote: Vec<Option<String>> = plan
            .items
            .iter()
            .map(|i| {
                i.remote
                    .as_ref()
                    .and_then(|r| serde_json::to_string(r).ok())
            })
            .collect();
        sqlx::query(
            "INSERT INTO vchannel_schedule (channel_id, day, seq, kind, starts_at, ends_at, title_id, slot, label, remote, provisional)
             SELECT $1, $2, x.seq, x.kind, x.s, x.e, x.t, x.slot, x.label, x.remote::jsonb, $3
             FROM unnest($4::int[], $5::text[], $6::timestamptz[], $7::timestamptz[], $8::bigint[], $9::text[], $10::text[], $11::text[]) AS x(seq, kind, s, e, t, slot, label, remote)",
        )
        .bind(channel_id)
        .bind(plan.date)
        .bind(provisional)
        .bind(&seq)
        .bind(&kind)
        .bind(&starts)
        .bind(&ends)
        .bind(&title)
        .bind(&slot)
        .bind(&label)
        .bind(&remote)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// Drop planned days after `after` (replan), keeping today's.
pub async fn clear_future(
    pool: &PgPool,
    channel_ids: Option<&[i64]>,
    after: NaiveDate,
) -> Result<u64, sqlx::Error> {
    let r = match channel_ids {
        Some(ids) => {
            sqlx::query("DELETE FROM vchannel_days WHERE day > $1 AND channel_id = ANY($2)")
                .bind(after)
                .bind(ids)
                .execute(pool)
                .await?
        }
        None => {
            sqlx::query("DELETE FROM vchannel_days WHERE day > $1")
                .bind(after)
                .execute(pool)
                .await?
        }
    };
    Ok(r.rows_affected())
}

pub async fn prune_old(pool: &PgPool, before: NaiveDate) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query("DELETE FROM vchannel_days WHERE day < $1")
        .bind(before)
        .execute(pool)
        .await?
        .rows_affected())
}

pub async fn set_active(pool: &PgPool, id: i64, active: bool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE vchannels SET active = $2 WHERE id = $1 AND active <> $2")
        .bind(id)
        .bind(active)
        .execute(pool)
        .await?;
    Ok(())
}
