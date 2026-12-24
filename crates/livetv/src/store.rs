//! Postgres access: tuners, channels, the guide, rules and recordings.

use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::model::*;
use crate::xmltv::XmltvProgramme;

pub type Result<T> = std::result::Result<T, sqlx::Error>;

#[derive(Clone)]
pub struct Store {
    pub pool: PgPool,
}

/// A channel that keeps failing at its source is marked down for a while (see the API's
/// `chanhealth`): lists and the guide leave it out until it is back.
const NOT_DOWN: &str = "NOT EXISTS (SELECT 1 FROM tv_channel_health dh WHERE dh.channel_id = c.id AND dh.down_until > now())";

const PROG_COLS: &str = "p.id, p.channel_id, p.start_at, p.stop_at, p.title, p.subtitle, p.description, p.episode_num, p.categories, p.icon, \
    p.is_new, p.is_premiere, r.id AS recording_id, r.state AS recording_state";
const PROG_FROM: &str = "tv_programmes p LEFT JOIN tv_recordings r ON r.channel_id = p.channel_id AND r.start_at = p.start_at AND r.state <> 'cancelled'";
const CHANNEL_SQL: &str = "SELECT c.id, c.tuner_id, t.name AS tuner_name, c.number, c.name, c.logo, c.hd, c.group_title, c.enabled, c.stream_url, c.drm, c.video_codec, c.audio_codec, c.source_key, \
    (f.channel_id IS NOT NULL) AS favourite FROM tv_channels c JOIN tv_tuners t ON t.id = c.tuner_id \
    LEFT JOIN tv_favorites f ON f.channel_id = c.id AND f.profile_id = $1";
const TUNER_SQL: &str = "SELECT t.id, t.name, t.kind, t.url, t.xmltv_url, t.tuner_count, t.device_transcode, t.source_dir, t.enabled, t.origin, t.last_refresh_at, t.last_error, \
    (SELECT count(*) FROM tv_channels c WHERE c.tuner_id = t.id) AS channel_count, \
    (SELECT count(*) FROM tv_programmes p JOIN tv_channels c ON c.id = p.channel_id WHERE c.tuner_id = t.id AND p.stop_at > now()) AS programme_count \
    FROM tv_tuners t";

pub struct NewChannel {
    pub key: String,
    pub number: String,
    pub name: String,
    pub logo: Option<String>,
    pub stream_url: String,
    pub hd: bool,
    pub group_title: Option<String>,
    pub guide_id: Option<String>,
    pub sort_order: i32,
}

/// What a lineup says about a channel's stream.
#[derive(Debug, Clone, Default)]
pub struct ChannelHint {
    pub key: String,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub drm: bool,
}

pub struct NewRecording {
    pub rule_id: Option<i64>,
    pub channel_id: i64,
    pub programme_id: Option<i64>,
    pub channel_name: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub episode_num: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub icon: Option<String>,
    pub is_new: bool,
    pub start_at: DateTime<Utc>,
    pub stop_at: DateTime<Utc>,
    pub pad_before_secs: i32,
    pub pad_after_secs: i32,
}

pub struct NewRule {
    pub kind: String,
    pub title: Option<String>,
    pub keyword: Option<String>,
    pub channel_id: Option<i64>,
    pub new_only: bool,
    pub pad_before_secs: i32,
    pub pad_after_secs: i32,
    pub keep_last: Option<i32>,
    pub enabled: bool,
}

impl Store {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    // ---- tuners -------------------------------------------------------------------------

    pub async fn tuners(&self) -> Result<Vec<Tuner>> {
        sqlx::query_as(&format!("{TUNER_SQL} ORDER BY t.id"))
            .fetch_all(&self.pool)
            .await
    }

    /// [`Self::tuners`] without counting each tuner's upcoming programmes (a scan of the whole
    /// guide): for the apps' Live TV status, which doesn't show that number.
    pub async fn tuners_light(&self) -> Result<Vec<Tuner>> {
        let sql = TUNER_SQL.replace(
            "(SELECT count(*) FROM tv_programmes p JOIN tv_channels c ON c.id = p.channel_id WHERE c.tuner_id = t.id AND p.stop_at > now())",
            "0::bigint",
        );
        sqlx::query_as(&format!("{sql} ORDER BY t.id"))
            .fetch_all(&self.pool)
            .await
    }

    pub async fn tuner(&self, id: i64) -> Result<Option<Tuner>> {
        sqlx::query_as(&format!("{TUNER_SQL} WHERE t.id = $1"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
    }

    /// Creates or updates a tuner from the config file. A `tuner_count` of None keeps what discovery found.
    pub async fn upsert_config_tuner(&self, c: &TunerConfig) -> Result<i64> {
        let count = c.tuner_count.unwrap_or(default_count(c.kind)).max(1);
        sqlx::query_scalar(
            "INSERT INTO tv_tuners (name, kind, url, xmltv_url, tuner_count, tuner_count_set, origin, device_transcode) VALUES ($1,$2,$3,$4,$5,$6,'config',$7)
             ON CONFLICT (name) DO UPDATE SET kind = EXCLUDED.kind, url = EXCLUDED.url, xmltv_url = EXCLUDED.xmltv_url, origin = 'config',
               device_transcode = EXCLUDED.device_transcode,
               tuner_count_set = EXCLUDED.tuner_count_set,
               tuner_count = CASE WHEN EXCLUDED.tuner_count_set THEN EXCLUDED.tuner_count ELSE tv_tuners.tuner_count END
             RETURNING id",
        )
        .bind(&c.name)
        .bind(c.kind.as_str())
        .bind(&c.url)
        .bind(&c.xmltv_url)
        .bind(count)
        .bind(c.tuner_count.is_some())
        .bind(&c.device_transcode)
        .fetch_one(&self.pool)
        .await
    }

    pub async fn create_tuner(&self, c: &TunerConfig) -> Result<i64> {
        sqlx::query_scalar(
            "INSERT INTO tv_tuners (name, kind, url, xmltv_url, tuner_count, tuner_count_set, origin, device_transcode) VALUES ($1,$2,$3,$4,$5,$6,'admin',$7) RETURNING id",
        )
        .bind(&c.name)
        .bind(c.kind.as_str())
        .bind(&c.url)
        .bind(&c.xmltv_url)
        .bind(c.tuner_count.unwrap_or(default_count(c.kind)).max(1))
        .bind(c.tuner_count.is_some())
        .bind(&c.device_transcode)
        .fetch_one(&self.pool)
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_tuner(
        &self,
        id: i64,
        name: Option<&str>,
        url: Option<&str>,
        xmltv_url: Option<Option<&str>>,
        tuner_count: Option<i32>,
        enabled: Option<bool>,
    ) -> Result<bool> {
        let (set_x, x) = match xmltv_url {
            Some(v) => (true, v),
            None => (false, None),
        };
        let r = sqlx::query(
            "UPDATE tv_tuners SET name = COALESCE($2, name), url = COALESCE($3, url),
               xmltv_url = CASE WHEN $4 THEN $5 ELSE xmltv_url END,
               tuner_count = COALESCE($6, tuner_count), tuner_count_set = tuner_count_set OR $6 IS NOT NULL,
               enabled = COALESCE($7, enabled) WHERE id = $1",
        )
        .bind(id)
        .bind(name)
        .bind(url)
        .bind(set_x)
        .bind(x)
        .bind(tuner_count)
        .bind(enabled)
        .execute(&self.pool)
        .await?;
        Ok(r.rows_affected() > 0)
    }

    /// Sets (or clears, with None) a tuner's device-side transcode profile.
    pub async fn set_tuner_transcode(&self, id: i64, profile: Option<&str>) -> Result<bool> {
        Ok(
            sqlx::query("UPDATE tv_tuners SET device_transcode = $2 WHERE id = $1")
                .bind(id)
                .bind(profile)
                .execute(&self.pool)
                .await?
                .rows_affected()
                > 0,
        )
    }

    pub async fn set_tuner_source_dir(&self, id: i64, dir: Option<&str>) -> Result<bool> {
        Ok(
            sqlx::query("UPDATE tv_tuners SET source_dir = $2 WHERE id = $1")
                .bind(id)
                .bind(dir)
                .execute(&self.pool)
                .await?
                .rows_affected()
                > 0,
        )
    }

    pub async fn delete_tuner(&self, id: i64) -> Result<bool> {
        Ok(sqlx::query("DELETE FROM tv_tuners WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected()
            > 0)
    }

    /// The built-in tuner of the virtual channels: created once, enabled/disabled by the admin.
    pub async fn ensure_virtual_tuner(&self, name: &str, count: i32) -> Result<i64> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO tv_tuners (name, kind, url, tuner_count, tuner_count_set, origin) VALUES ($1, 'virtual', 'tachyon://channels', $2, TRUE, 'builtin')
             ON CONFLICT (name) DO UPDATE SET kind = 'virtual', url = 'tachyon://channels', tuner_count = EXCLUDED.tuner_count, tuner_count_set = TRUE, origin = 'builtin'
             RETURNING id",
        )
        .bind(name)
        .bind(count)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// Removes every channel of a tuner (a lineup that became empty).
    pub async fn clear_lineup(&self, tuner: i64) -> Result<u64> {
        Ok(sqlx::query("DELETE FROM tv_channels WHERE tuner_id = $1")
            .bind(tuner)
            .execute(&self.pool)
            .await?
            .rows_affected())
    }

    /// Config tuners no longer in the config file are removed.
    pub async fn remove_config_tuners_except(&self, keep: &[String]) -> Result<u64> {
        Ok(
            sqlx::query("DELETE FROM tv_tuners WHERE origin = 'config' AND name <> ALL($1)")
                .bind(keep)
                .execute(&self.pool)
                .await?
                .rows_affected(),
        )
    }

    pub async fn set_refresh_result(
        &self,
        id: i64,
        error: Option<&str>,
        discovered_count: Option<i32>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE tv_tuners SET last_refresh_at = now(), last_error = $2,
               tuner_count = CASE WHEN tuner_count_set OR $3::int IS NULL THEN tuner_count ELSE $3 END WHERE id = $1",
        )
        .bind(id)
        .bind(error)
        .bind(discovered_count)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // ---- channels -----------------------------------------------------------------------

    /// Upserts a tuner's lineup; channels that are gone from a non-empty lineup are removed.
    /// Returns (channel id, source key) for every channel of the lineup.
    pub async fn replace_lineup(
        &self,
        tuner: i64,
        channels: &[NewChannel],
    ) -> Result<Vec<(i64, String)>> {
        let mut tx = self.pool.begin().await?;
        let mut out = Vec::with_capacity(channels.len());
        for c in channels {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO tv_channels (tuner_id, source_key, number, name, logo, stream_url, hd, group_title, guide_id, sort_order)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
                 ON CONFLICT (tuner_id, source_key) DO UPDATE SET number = EXCLUDED.number, name = EXCLUDED.name, logo = EXCLUDED.logo,
                   stream_url = EXCLUDED.stream_url, hd = EXCLUDED.hd, group_title = EXCLUDED.group_title, guide_id = EXCLUDED.guide_id,
                   sort_order = EXCLUDED.sort_order
                 RETURNING id",
            )
            .bind(tuner)
            .bind(&c.key)
            .bind(&c.number)
            .bind(&c.name)
            .bind(&c.logo)
            .bind(&c.stream_url)
            .bind(c.hd)
            .bind(&c.group_title)
            .bind(&c.guide_id)
            .bind(c.sort_order)
            .fetch_one(&mut *tx)
            .await?;
            out.push((id, c.key.clone()));
        }
        if !channels.is_empty() {
            let ids: Vec<i64> = out.iter().map(|(i, _)| *i).collect();
            sqlx::query("DELETE FROM tv_channels WHERE tuner_id = $1 AND id <> ALL($2)")
                .bind(tuner)
                .bind(&ids)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(out)
    }

    /// Stores what a lineup says about each channel's streams, by source key. Channels of other
    /// kinds of tuners are never passed here, so a refresh of an M3U tuner leaves the columns null.
    pub async fn set_channel_hints(&self, tuner: i64, hints: &[ChannelHint]) -> Result<()> {
        if hints.is_empty() {
            return Ok(());
        }
        let keys: Vec<&str> = hints.iter().map(|h| h.key.as_str()).collect();
        let video: Vec<Option<&str>> = hints.iter().map(|h| h.video_codec.as_deref()).collect();
        let audio: Vec<Option<&str>> = hints.iter().map(|h| h.audio_codec.as_deref()).collect();
        let drm: Vec<bool> = hints.iter().map(|h| h.drm).collect();
        sqlx::query(
            "UPDATE tv_channels c SET video_codec = u.v, audio_codec = u.a, drm = u.d
             FROM UNNEST($2::text[], $3::text[], $4::text[], $5::bool[]) AS u(k, v, a, d) WHERE c.tuner_id = $1 AND c.source_key = u.k",
        )
        .bind(tuner)
        .bind(&keys)
        .bind(&video)
        .bind(&audio)
        .bind(&drm)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn channels(&self, profile: i64, only_enabled: bool) -> Result<Vec<Channel>> {
        let w = if only_enabled {
            format!(" WHERE c.enabled AND t.enabled AND NOT c.never_worked AND {NOT_DOWN}")
        } else {
            String::new()
        };
        sqlx::query_as(&format!(
            "{CHANNEL_SQL}{w} ORDER BY c.sort_order, c.tuner_id, c.id"
        ))
        .bind(profile)
        .fetch_all(&self.pool)
        .await
    }

    pub async fn channel(&self, profile: i64, id: i64) -> Result<Option<Channel>> {
        sqlx::query_as(&format!("{CHANNEL_SQL} WHERE c.id = $2"))
            .bind(profile)
            .bind(id)
            .fetch_optional(&self.pool)
            .await
    }

    pub async fn set_favourite(&self, profile: i64, channel: i64, on: bool) -> Result<()> {
        if on {
            sqlx::query("INSERT INTO tv_favorites (profile_id, channel_id) VALUES ($1,$2) ON CONFLICT DO NOTHING").bind(profile).bind(channel).execute(&self.pool).await?;
        } else {
            sqlx::query("DELETE FROM tv_favorites WHERE profile_id = $1 AND channel_id = $2")
                .bind(profile)
                .bind(channel)
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }

    pub async fn set_channel_enabled(&self, channel: i64, enabled: bool) -> Result<bool> {
        Ok(
            sqlx::query("UPDATE tv_channels SET enabled = $2 WHERE id = $1")
                .bind(channel)
                .bind(enabled)
                .execute(&self.pool)
                .await?
                .rows_affected()
                > 0,
        )
    }

    // ---- guide --------------------------------------------------------------------------

    /// Replaces a channel's guide from the feed: upserts the programmes (ids stay stable when
    /// nothing changed) and removes the ones in the feed's time range that are no longer in it.
    pub async fn replace_guide(&self, channel: i64, progs: &[&XmltvProgramme]) -> Result<usize> {
        let mut seen = std::collections::HashSet::new();
        let progs: Vec<&&XmltvProgramme> = progs.iter().filter(|p| seen.insert(p.start)).collect();
        if progs.is_empty() {
            return Ok(0);
        }
        let starts: Vec<DateTime<Utc>> = progs.iter().map(|p| p.start).collect();
        let stops: Vec<DateTime<Utc>> = progs.iter().map(|p| p.stop.unwrap_or(p.start)).collect();
        let text = |f: fn(&XmltvProgramme) -> Option<String>| -> Vec<Option<String>> {
            progs.iter().map(|p| f(p)).collect()
        };
        let titles: Vec<String> = progs.iter().map(|p| p.title.clone()).collect();
        let subs = text(|p| p.subtitle.clone());
        let descs = text(|p| p.description.clone());
        let eps = text(|p| p.episode_num.clone());
        let icons = text(|p| p.icon.clone());
        let seasons: Vec<Option<i32>> = progs.iter().map(|p| p.season).collect();
        let episodes: Vec<Option<i32>> = progs.iter().map(|p| p.episode).collect();
        let cats: Vec<String> = progs.iter().map(|p| p.categories.join("\u{1f}")).collect();
        let news: Vec<bool> = progs.iter().map(|p| p.is_new).collect();
        let prems: Vec<bool> = progs.iter().map(|p| p.is_premiere).collect();
        let (min, max) = (*starts.iter().min().unwrap(), *starts.iter().max().unwrap());
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO tv_programmes (channel_id, start_at, stop_at, title, subtitle, description, episode_num, season, episode, categories, icon, is_new, is_premiere)
             SELECT $1, s, e, t, sub, d, ep, se, epi, COALESCE(string_to_array(NULLIF(c, ''), E'\\x1f'), '{}'), i, n, pr
             FROM UNNEST($2::timestamptz[], $3::timestamptz[], $4::text[], $5::text[], $6::text[], $7::text[], $8::int[], $9::int[], $10::text[], $11::text[], $12::bool[], $13::bool[])
               AS u(s, e, t, sub, d, ep, se, epi, c, i, n, pr)
             ON CONFLICT (channel_id, start_at) DO UPDATE SET stop_at = EXCLUDED.stop_at, title = EXCLUDED.title, subtitle = EXCLUDED.subtitle,
               description = EXCLUDED.description, episode_num = EXCLUDED.episode_num, season = EXCLUDED.season, episode = EXCLUDED.episode,
               categories = EXCLUDED.categories, icon = EXCLUDED.icon, is_new = EXCLUDED.is_new, is_premiere = EXCLUDED.is_premiere",
        )
        .bind(channel)
        .bind(&starts)
        .bind(&stops)
        .bind(&titles)
        .bind(&subs)
        .bind(&descs)
        .bind(&eps)
        .bind(&seasons)
        .bind(&episodes)
        .bind(&cats)
        .bind(&icons)
        .bind(&news)
        .bind(&prems)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM tv_programmes WHERE channel_id = $1 AND start_at BETWEEN $2 AND $3 AND start_at <> ALL($4)")
            .bind(channel)
            .bind(min)
            .bind(max)
            .bind(&starts)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(progs.len())
    }

    /// Drops guide data that ended more than `keep_hours` ago.
    pub async fn prune_guide(&self, keep_hours: i64) -> Result<u64> {
        Ok(sqlx::query(
            "DELETE FROM tv_programmes WHERE stop_at < now() - make_interval(hours => $1::int)",
        )
        .bind(keep_hours as i32)
        .execute(&self.pool)
        .await?
        .rows_affected())
    }

    /// Programmes overlapping `[start, end)` of the given channels (all enabled ones when empty).
    pub async fn guide(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        channels: &[i64],
    ) -> Result<Vec<Programme>> {
        if channels.is_empty() {
            sqlx::query_as(&format!(
                "SELECT {PROG_COLS} FROM {PROG_FROM} JOIN tv_channels c ON c.id = p.channel_id WHERE c.enabled AND NOT c.never_worked AND {NOT_DOWN} AND p.start_at < $2 AND p.stop_at > $1 ORDER BY p.channel_id, p.start_at"
            ))
            .bind(start)
            .bind(end)
            .fetch_all(&self.pool)
            .await
        } else {
            sqlx::query_as(&format!(
                "SELECT {PROG_COLS} FROM {PROG_FROM} WHERE p.channel_id = ANY($3) AND p.start_at < $2 AND p.stop_at > $1 ORDER BY p.channel_id, p.start_at"
            ))
            .bind(start)
            .bind(end)
            .bind(channels)
            .fetch_all(&self.pool)
            .await
        }
    }

    pub async fn programme(&self, id: i64) -> Result<Option<Programme>> {
        sqlx::query_as(&format!(
            "SELECT {PROG_COLS} FROM {PROG_FROM} WHERE p.id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
    }

    /// What is on at `at` and what follows, for every enabled channel (or just `channels`).
    pub async fn now_next(&self, at: DateTime<Utc>, channels: &[i64]) -> Result<Vec<NowNext>> {
        let not_down = format!("c.enabled AND NOT c.never_worked AND {NOT_DOWN}");
        let filter = if channels.is_empty() {
            not_down.as_str()
        } else {
            "c.id = ANY($2)"
        };
        let now_sql = format!(
            "SELECT DISTINCT ON (p.channel_id) {PROG_COLS} FROM {PROG_FROM} JOIN tv_channels c ON c.id = p.channel_id
             WHERE {filter} AND p.start_at <= $1 AND p.stop_at > $1 AND p.start_at > $1 - interval '1 day' ORDER BY p.channel_id, p.start_at DESC"
        );
        let next_sql = format!(
            "SELECT DISTINCT ON (p.channel_id) {PROG_COLS} FROM {PROG_FROM} JOIN tv_channels c ON c.id = p.channel_id
             WHERE {filter} AND p.start_at > $1 AND p.start_at < $1 + interval '1 day' ORDER BY p.channel_id, p.start_at"
        );
        let mut q1 = sqlx::query_as::<_, Programme>(&now_sql).bind(at);
        let mut q2 = sqlx::query_as::<_, Programme>(&next_sql).bind(at);
        if !channels.is_empty() {
            q1 = q1.bind(channels);
            q2 = q2.bind(channels);
        }
        let (now, next) = tokio::try_join!(q1.fetch_all(&self.pool), q2.fetch_all(&self.pool))?;
        let mut map: std::collections::BTreeMap<i64, NowNext> = Default::default();
        for p in now {
            let id = p.channel_id;
            map.entry(id)
                .or_insert(NowNext {
                    channel_id: id,
                    now: None,
                    next: None,
                })
                .now = Some(p);
        }
        for p in next {
            let id = p.channel_id;
            map.entry(id)
                .or_insert(NowNext {
                    channel_id: id,
                    now: None,
                    next: None,
                })
                .next = Some(p);
        }
        Ok(map.into_values().collect())
    }

    /// Future programmes (and the one on now) of enabled channels, for rule resolution.
    pub async fn upcoming(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<UpcomingRow>> {
        sqlx::query_as(
            "SELECT p.id AS programme_id, p.channel_id, c.tuner_id, c.name AS channel_name, p.title, p.subtitle, p.description, p.episode_num, p.season, p.episode,
                    p.categories, p.icon, p.is_new, p.is_premiere, p.start_at, p.stop_at
             FROM tv_programmes p JOIN tv_channels c ON c.id = p.channel_id JOIN tv_tuners t ON t.id = c.tuner_id
             WHERE c.enabled AND NOT c.never_worked AND t.enabled AND p.stop_at > $1 AND p.start_at < $2 ORDER BY p.start_at",
        )
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await
    }

    // ---- rules --------------------------------------------------------------------------

    pub async fn rules(&self) -> Result<Vec<Rule>> {
        sqlx::query_as("SELECT * FROM tv_rules ORDER BY id")
            .fetch_all(&self.pool)
            .await
    }

    pub async fn rule(&self, id: i64) -> Result<Option<Rule>> {
        sqlx::query_as("SELECT * FROM tv_rules WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
    }

    pub async fn create_rule(&self, r: &NewRule) -> Result<Rule> {
        sqlx::query_as(
            "INSERT INTO tv_rules (kind, title, keyword, channel_id, new_only, pad_before_secs, pad_after_secs, keep_last, enabled)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING *",
        )
        .bind(&r.kind)
        .bind(&r.title)
        .bind(&r.keyword)
        .bind(r.channel_id)
        .bind(r.new_only)
        .bind(r.pad_before_secs)
        .bind(r.pad_after_secs)
        .bind(r.keep_last)
        .bind(r.enabled)
        .fetch_one(&self.pool)
        .await
    }

    pub async fn update_rule(&self, id: i64, r: &NewRule) -> Result<Option<Rule>> {
        sqlx::query_as(
            "UPDATE tv_rules SET title = $2, keyword = $3, channel_id = $4, new_only = $5, pad_before_secs = $6, pad_after_secs = $7, keep_last = $8, enabled = $9
             WHERE id = $1 RETURNING *",
        )
        .bind(id)
        .bind(&r.title)
        .bind(&r.keyword)
        .bind(r.channel_id)
        .bind(r.new_only)
        .bind(r.pad_before_secs)
        .bind(r.pad_after_secs)
        .bind(r.keep_last)
        .bind(r.enabled)
        .fetch_optional(&self.pool)
        .await
    }

    /// Deletes a rule and the recordings it scheduled that have not started; recorded ones stay.
    pub async fn delete_rule(&self, id: i64) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM tv_recordings WHERE rule_id = $1 AND state IN ('scheduled', 'conflict', 'cancelled')").bind(id).execute(&mut *tx).await?;
        let n = sqlx::query("DELETE FROM tv_rules WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(n > 0)
    }

    // ---- recordings ---------------------------------------------------------------------

    pub async fn recordings(&self, states: &[String]) -> Result<Vec<Recording>> {
        if states.is_empty() {
            sqlx::query_as("SELECT * FROM tv_recordings ORDER BY start_at DESC, id DESC LIMIT 2000")
                .fetch_all(&self.pool)
                .await
        } else {
            sqlx::query_as("SELECT * FROM tv_recordings WHERE state = ANY($1) ORDER BY start_at DESC, id DESC LIMIT 2000").bind(states).fetch_all(&self.pool).await
        }
    }

    pub async fn recording(&self, id: i64) -> Result<Option<Recording>> {
        sqlx::query_as("SELECT * FROM tv_recordings WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
    }

    /// Recordings that still need a tuner: waiting, in conflict, or running.
    pub async fn active_recordings(&self) -> Result<Vec<Recording>> {
        sqlx::query_as("SELECT * FROM tv_recordings WHERE state IN ('scheduled', 'conflict', 'recording') AND channel_id IS NOT NULL ORDER BY start_at, id").fetch_all(&self.pool).await
    }

    /// Adds a recording. A cancelled one for the same programme is revived; for `from_rule`
    /// recordings an existing row (in any state) is left alone.
    pub async fn insert_recording(
        &self,
        r: &NewRecording,
        from_rule: bool,
    ) -> Result<Option<Recording>> {
        let sql = if from_rule {
            "ON CONFLICT (channel_id, start_at) DO NOTHING"
        } else {
            "ON CONFLICT (channel_id, start_at) DO UPDATE SET
               state = CASE WHEN tv_recordings.state = 'cancelled' THEN 'scheduled' ELSE tv_recordings.state END,
               detail = CASE WHEN tv_recordings.state = 'cancelled' THEN NULL ELSE tv_recordings.detail END,
               pad_before_secs = EXCLUDED.pad_before_secs, pad_after_secs = EXCLUDED.pad_after_secs,
               rule_id = CASE WHEN tv_recordings.state = 'cancelled' THEN NULL ELSE tv_recordings.rule_id END"
        };
        sqlx::query_as(&format!(
            "INSERT INTO tv_recordings (rule_id, channel_id, programme_id, channel_name, title, subtitle, description, episode_num, season, episode, icon, is_new, start_at, stop_at, pad_before_secs, pad_after_secs)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16) {sql} RETURNING *"
        ))
        .bind(r.rule_id)
        .bind(r.channel_id)
        .bind(r.programme_id)
        .bind(&r.channel_name)
        .bind(&r.title)
        .bind(&r.subtitle)
        .bind(&r.description)
        .bind(&r.episode_num)
        .bind(r.season)
        .bind(r.episode)
        .bind(&r.icon)
        .bind(r.is_new)
        .bind(r.start_at)
        .bind(r.stop_at)
        .bind(r.pad_before_secs)
        .bind(r.pad_after_secs)
        .fetch_optional(&self.pool)
        .await
    }

    pub async fn set_recording_state(
        &self,
        id: i64,
        state: &str,
        detail: Option<&str>,
    ) -> Result<()> {
        sqlx::query("UPDATE tv_recordings SET state = $2, detail = $3 WHERE id = $1")
            .bind(id)
            .bind(state)
            .bind(detail)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn mark_recording_started(&self, id: i64, path: &str) -> Result<()> {
        sqlx::query("UPDATE tv_recordings SET state = 'recording', detail = NULL, file_path = $2, started_at = now() WHERE id = $1").bind(id).bind(path).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn mark_recording_finished(
        &self,
        id: i64,
        state: &str,
        detail: Option<&str>,
        size: Option<i64>,
    ) -> Result<()> {
        sqlx::query("UPDATE tv_recordings SET state = $2, detail = $3, size_bytes = $4, finished_at = now() WHERE id = $1").bind(id).bind(state).bind(detail).bind(size).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn delete_recording(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM tv_recordings WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Everything that exists, for rule resolution: (channel, start) keys and (title, episode) pairs.
    pub async fn recording_keys(
        &self,
    ) -> Result<Vec<(Option<i64>, DateTime<Utc>, String, Option<String>, String)>> {
        sqlx::query_as(
            "SELECT channel_id, start_at, lower(title), episode_num, state FROM tv_recordings",
        )
        .fetch_all(&self.pool)
        .await
    }

    /// Recorded episodes of a rule, newest first, for retention.
    pub async fn recorded_for_rule(&self, rule: i64) -> Result<Vec<Recording>> {
        sqlx::query_as("SELECT * FROM tv_recordings WHERE rule_id = $1 AND state = 'recorded' ORDER BY start_at DESC, id DESC").bind(rule).fetch_all(&self.pool).await
    }

    /// Old cancelled / failed rows are no longer needed to block rules.
    pub async fn prune_recordings(&self) -> Result<u64> {
        Ok(sqlx::query("DELETE FROM tv_recordings WHERE state IN ('cancelled', 'failed') AND stop_at < now() - interval '3 days'").execute(&self.pool).await?.rows_affected())
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UpcomingRow {
    pub programme_id: i64,
    pub channel_id: i64,
    pub tuner_id: i64,
    pub channel_name: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub episode_num: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub categories: Vec<String>,
    pub icon: Option<String>,
    pub is_new: bool,
    pub is_premiere: bool,
    pub start_at: DateTime<Utc>,
    pub stop_at: DateTime<Utc>,
}

pub fn default_count(kind: TunerKind) -> i32 {
    match kind {
        TunerKind::Hdhomerun => 2,
        TunerKind::M3u => 4,
        TunerKind::Virtual => 16,
    }
}

impl Store {
    /// channel id -> tuner id.
    pub async fn channel_tuners(&self) -> Result<std::collections::HashMap<i64, i64>> {
        let rows: Vec<(i64, i64)> = sqlx::query_as("SELECT id, tuner_id FROM tv_channels")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().collect())
    }
}

impl Store {
    pub async fn programme_numbers(&self, id: i64) -> Result<(Option<i32>, Option<i32>)> {
        let r: Option<(Option<i32>, Option<i32>)> =
            sqlx::query_as("SELECT season, episode FROM tv_programmes WHERE id = $1")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(r.unwrap_or((None, None)))
    }
}

impl Store {
    /// Catalog titles of ingested recording files: relative path -> title id.
    pub async fn recording_titles(
        &self,
        source: &str,
        paths: &[String],
    ) -> Result<std::collections::HashMap<String, i64>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT f.path, f.title_id FROM files f JOIN sources s ON s.id = f.source_id WHERE s.name = $1 AND f.path = ANY($2) AND f.title_id IS NOT NULL AND f.state = 'available'",
        )
        .bind(source)
        .bind(paths)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }
}
