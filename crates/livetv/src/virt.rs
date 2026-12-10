//! Virtual channels: the built-in "Tachyon channels" tuner. The schedule lives in the channels
//! crate; this module reads it through [`Schedule`], decides what plays next ([`plan_next`]) and
//! mirrors the lineup and the guide into the normal Live TV tables, so the guide, favourites,
//! recordings and the Live TV UI treat these channels like any other.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::store::NewChannel;
use crate::xmltv::XmltvProgramme;

pub use chan_api::Airing;

/// Name of the built-in tuner.
pub const TUNER_NAME: &str = "Tachyon channels";
/// `tuner.kind` of the built-in tuner.
pub const TUNER_KIND: &str = "virtual";
/// `tuner.origin` of the built-in tuner (not editable in the admin API, not part of the config file).
pub const TUNER_ORIGIN: &str = "builtin";
/// Prefix of the `stream_url` of a virtual channel's row: `tachyon-channel://<vchannel id>`.
pub const URL_PREFIX: &str = "tachyon-channel://";

pub fn channel_url(vchannel: i64) -> String {
    format!("{URL_PREFIX}{vchannel}")
}

/// The virtual channel id behind a `tv_channels.stream_url`.
pub fn parse_channel_url(url: &str) -> Option<i64> {
    url.strip_prefix(URL_PREFIX)?.parse().ok()
}

/// The schedule functions of `tachyon-channels`, wrapped to return a `Result`.
pub mod chan_api {
    use chrono::{DateTime, Utc};
    use sqlx::PgPool;

    pub use tachyon_channels::Airing;

    /// What airs on the channel at `at` (None: a gap, or nothing planned).
    pub async fn programme_at(
        pool: &PgPool,
        channel_id: i64,
        at: DateTime<Utc>,
    ) -> anyhow::Result<Option<Airing>> {
        Ok(tachyon_channels::programme_at(pool, channel_id, at).await)
    }

    /// The airings that overlap `[from, to)`, in order.
    pub async fn upcoming(
        pool: &PgPool,
        channel_id: i64,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> anyhow::Result<Vec<Airing>> {
        Ok(tachyon_channels::upcoming(pool, channel_id, from, to).await)
    }
}

/// A virtual channel as the lineup shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct VirtualChannel {
    pub id: i64,
    pub number: i32,
    pub name: String,
    pub logo: Option<String>,
    pub group: Option<String>,
}

/// What the guide says about a title.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TitleInfo {
    /// The show for an episode, else the movie.
    pub title: String,
    /// The episode's name.
    pub subtitle: Option<String>,
    pub overview: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub is_movie: bool,
}

/// The schedule as playout and the guide see it.
#[async_trait]
pub trait Schedule: Send + Sync + 'static {
    /// Enabled, active channels (ordered by number).
    async fn channels(&self) -> anyhow::Result<Vec<VirtualChannel>>;
    async fn programme_at(&self, channel: i64, at: DateTime<Utc>)
        -> anyhow::Result<Option<Airing>>;
    async fn upcoming(
        &self,
        channel: i64,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> anyhow::Result<Vec<Airing>>;
    /// Names for the guide; titles that are not found are left out.
    async fn titles(&self, _ids: &[i64]) -> anyhow::Result<HashMap<i64, TitleInfo>> {
        Ok(HashMap::new())
    }
}

/// The schedule in Postgres.
pub struct PgSchedule {
    pool: PgPool,
}

impl PgSchedule {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl Schedule for PgSchedule {
    async fn channels(&self) -> anyhow::Result<Vec<VirtualChannel>> {
        let rows: Vec<(i64, i32, String, Option<String>, Option<String>)> =
            sqlx::query_as("SELECT id, number, name, logo, group_title FROM vchannels WHERE enabled AND active ORDER BY number").fetch_all(&self.pool).await?;
        Ok(rows
            .into_iter()
            .map(|(id, number, name, logo, group)| VirtualChannel {
                id,
                number,
                name,
                logo,
                group,
            })
            .collect())
    }

    async fn programme_at(
        &self,
        channel: i64,
        at: DateTime<Utc>,
    ) -> anyhow::Result<Option<Airing>> {
        chan_api::programme_at(&self.pool, channel, at).await
    }

    async fn upcoming(
        &self,
        channel: i64,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> anyhow::Result<Vec<Airing>> {
        chan_api::upcoming(&self.pool, channel, from, to).await
    }

    async fn titles(&self, ids: &[i64]) -> anyhow::Result<HashMap<i64, TitleInfo>> {
        type Row = (
            i64,
            String,
            String,
            Option<String>,
            Option<i32>,
            Option<i32>,
            Option<String>,
            Option<String>,
        );
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT t.id, t.kind, t.name, t.overview, t.season_number, t.episode_number, s.name, sh.name
             FROM titles t LEFT JOIN titles s ON s.id = t.parent_id LEFT JOIN titles sh ON sh.id = s.parent_id
             WHERE t.id = ANY($1)",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;
        let mut out = HashMap::new();
        for (id, kind, name, overview, season_number, episode_number, parent, grand) in rows {
            let info = if kind == "episode" {
                // episode -> season -> show (a season-less parent is the show itself)
                let show = grand.or(parent).unwrap_or_else(|| name.clone());
                TitleInfo {
                    title: show,
                    subtitle: Some(name),
                    overview,
                    season: season_number,
                    episode: episode_number,
                    is_movie: false,
                }
            } else {
                TitleInfo {
                    title: name,
                    subtitle: None,
                    overview,
                    season: None,
                    episode: None,
                    is_movie: kind == "movie",
                }
            };
            out.insert(id, info);
        }
        Ok(out)
    }
}

/// Why a slate plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlateReason {
    /// Nothing is scheduled.
    Gap,
    /// The file ended before its slot did.
    Exhausted,
    /// The schedule could not be read.
    Unknown,
}

/// What to play from a point in time.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Plan {
    Programme {
        airing: Airing,
        seek_ms: i64,
        until: DateTime<Utc>,
    },
    Slate {
        until: DateTime<Utc>,
        reason: SlateReason,
    },
}

impl Plan {
    pub fn until(&self) -> DateTime<Utc> {
        match self {
            Plan::Programme { until, .. } | Plan::Slate { until, .. } => *until,
        }
    }
}

/// How far ahead a gap's end is looked for.
const LOOKAHEAD: chrono::Duration = chrono::Duration::hours(6);

/// What plays from `at`: the airing at that moment (seeking into it), or a slate until the next
/// airing starts (or `max_slate` passes, so a changed schedule is picked up). `consumed` holds
/// the start times of airings whose file ran out early: the rest of their slot is a slate.
pub async fn plan_next(
    s: &dyn Schedule,
    channel: i64,
    at: DateTime<Utc>,
    consumed: &HashSet<DateTime<Utc>>,
    max_slate: Duration,
) -> Plan {
    let cap = at
        + chrono::Duration::from_std(max_slate).unwrap_or_else(|_| chrono::Duration::seconds(60));
    let floor = at + chrono::Duration::seconds(1);
    let slate = |until: DateTime<Utc>, reason| Plan::Slate {
        until: until.clamp(floor, cap.max(floor)),
        reason,
    };
    match s.programme_at(channel, at).await {
        Err(e) => {
            tracing::warn!(channel, "reading the schedule: {e}");
            slate(at + chrono::Duration::seconds(10), SlateReason::Unknown)
        }
        // nothing to play in this slot (title 0 and no friend's-server programme to fetch)
        Ok(Some(a)) if a.ends_at > at && a.title_id == 0 && a.remote.is_none() => {
            slate(a.ends_at, SlateReason::Gap)
        }
        Ok(Some(a)) if a.ends_at > at => {
            if consumed.contains(&a.starts_at) {
                slate(a.ends_at, SlateReason::Exhausted)
            } else {
                let seek_ms = a.offset_ms.max(0);
                let until = a.ends_at;
                Plan::Programme {
                    airing: a,
                    seek_ms,
                    until,
                }
            }
        }
        Ok(_) => match s.upcoming(channel, at, at + LOOKAHEAD).await {
            Ok(list) => {
                let next = list
                    .iter()
                    .filter(|a| a.starts_at > at)
                    .map(|a| a.starts_at)
                    .min();
                slate(next.unwrap_or(cap), SlateReason::Gap)
            }
            Err(e) => {
                tracing::warn!(channel, "reading the schedule: {e}");
                slate(at + chrono::Duration::seconds(10), SlateReason::Unknown)
            }
        },
    }
}

/// Guide rows for a channel's airings.
pub fn guide_rows(
    airings: &[Airing],
    titles: &HashMap<i64, TitleInfo>,
    channel_name: &str,
) -> Vec<XmltvProgramme> {
    airings
        .iter()
        .map(|a| {
            let t = titles.get(&a.title_id);
            let (season, episode) = t.map_or((None, None), |t| (t.season, t.episode));
            XmltvProgramme {
                channel: channel_name.to_string(),
                start: a.starts_at,
                stop: Some(a.ends_at),
                title: t
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| "Programme".into()),
                subtitle: t.and_then(|t| t.subtitle.clone()),
                description: t.and_then(|t| t.overview.clone()),
                episode_num: match (season, episode) {
                    (Some(s), Some(e)) => Some(format!("S{s:02}E{e:02}")),
                    _ => None,
                },
                season,
                episode,
                categories: if t.is_some_and(|t| t.is_movie) {
                    vec!["Movie".into()]
                } else {
                    vec![]
                },
                icon: None,
                is_new: false,
                is_premiere: false,
                previously_shown: false,
            }
        })
        .collect()
}

/// The lineup rows of the virtual tuner.
pub fn lineup_rows(channels: &[VirtualChannel]) -> Vec<NewChannel> {
    channels
        .iter()
        .map(|c| NewChannel {
            key: format!("vc{}", c.id),
            number: c.number.to_string(),
            name: c.name.clone(),
            logo: c.logo.clone(),
            stream_url: channel_url(c.id),
            hd: true,
            group_title: Some(c.group.clone().unwrap_or_else(|| TUNER_NAME.to_string())),
            guide_id: None,
            sort_order: c.number,
        })
        .collect()
}

/// How far ahead the guide is mirrored.
pub const GUIDE_HOURS: i64 = 48;

impl crate::Core {
    /// Mirrors the virtual channels and their guide into the Live TV tables.
    pub async fn sync_virtual(&self, tuner: i64) -> anyhow::Result<(usize, usize)> {
        let Some(schedule) = self.schedule.get().cloned() else {
            return Ok((0, 0));
        };
        let channels = schedule.channels().await?;
        let ids = self
            .store
            .replace_lineup(tuner, &lineup_rows(&channels))
            .await?;
        if channels.is_empty() {
            // replace_lineup keeps a non-empty lineup only; an empty one removes the rows by hand
            self.store.clear_lineup(tuner).await?;
        }
        let by_key: HashMap<&str, i64> = ids.iter().map(|(i, k)| (k.as_str(), *i)).collect();
        let (from, to) = (
            Utc::now() - chrono::Duration::hours(1),
            Utc::now() + chrono::Duration::hours(GUIDE_HOURS),
        );
        let mut programmes = 0;
        for c in &channels {
            let Some(&cid) = by_key.get(format!("vc{}", c.id).as_str()) else {
                continue;
            };
            let airings = schedule.upcoming(c.id, from, to).await?;
            let title_ids: Vec<i64> = airings
                .iter()
                .map(|a| a.title_id)
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            let titles = schedule.titles(&title_ids).await?;
            let rows = guide_rows(&airings, &titles, &c.name);
            let refs: Vec<&XmltvProgramme> = rows.iter().collect();
            programmes += self.store.replace_guide(cid, &refs).await?;
        }
        Ok((channels.len(), programmes))
    }
}

/// Runs the schedule-to-lineup sync every few minutes (it only reads the database).
pub fn spawn_sync(core: Arc<crate::Core>) {
    tokio::spawn(async move {
        loop {
            match core.store.tuners().await {
                Ok(ts) => {
                    for t in ts.into_iter().filter(|t| t.kind == TUNER_KIND && t.enabled) {
                        match core.sync_virtual(t.id).await {
                            Ok((c, p)) => tracing::debug!(
                                channels = c,
                                programmes = p,
                                "virtual channels synced"
                            ),
                            Err(e) => tracing::warn!("syncing the virtual channels: {e}"),
                        }
                    }
                }
                Err(e) => tracing::warn!("listing tuners: {e}"),
            }
            core.dvr_dirty
                .store(true, std::sync::atomic::Ordering::Relaxed);
            tokio::time::sleep(Duration::from_secs(600)).await;
        }
    });
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::Mutex;

    /// A schedule held in memory.
    #[derive(Default)]
    pub struct FakeSchedule {
        pub airings: Mutex<Vec<(i64, Airing)>>,
        pub fail: Mutex<bool>,
    }

    impl FakeSchedule {
        pub fn with(airings: Vec<(i64, Airing)>) -> Self {
            Self {
                airings: Mutex::new(airings),
                fail: Mutex::new(false),
            }
        }
    }

    pub fn airing(title: i64, start: DateTime<Utc>, end: DateTime<Utc>) -> Airing {
        Airing {
            title_id: title,
            file_id: None,
            starts_at: start,
            ends_at: end,
            offset_ms: 0,
            remote: None,
        }
    }

    #[async_trait]
    impl Schedule for FakeSchedule {
        async fn channels(&self) -> anyhow::Result<Vec<VirtualChannel>> {
            Ok(vec![VirtualChannel {
                id: 1,
                number: 7,
                name: "Seven".into(),
                logo: None,
                group: None,
            }])
        }
        async fn programme_at(
            &self,
            channel: i64,
            at: DateTime<Utc>,
        ) -> anyhow::Result<Option<Airing>> {
            if *self.fail.lock().unwrap() {
                anyhow::bail!("db down");
            }
            Ok(self
                .airings
                .lock()
                .unwrap()
                .iter()
                .find(|(c, a)| *c == channel && a.starts_at <= at && at < a.ends_at)
                .map(|(_, a)| Airing {
                    offset_ms: (at - a.starts_at).num_milliseconds(),
                    ..a.clone()
                }))
        }
        async fn upcoming(
            &self,
            channel: i64,
            from: DateTime<Utc>,
            to: DateTime<Utc>,
        ) -> anyhow::Result<Vec<Airing>> {
            let mut v: Vec<Airing> = self
                .airings
                .lock()
                .unwrap()
                .iter()
                .filter(|(c, a)| *c == channel && a.ends_at > from && a.starts_at < to)
                .map(|(_, a)| a.clone())
                .collect();
            v.sort_by_key(|a| a.starts_at);
            Ok(v)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;
    use chrono::TimeZone;

    fn t(h: u32, m: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 9, h, m, s).unwrap()
    }

    #[test]
    fn channel_urls_round_trip() {
        assert_eq!(parse_channel_url(&channel_url(42)), Some(42));
        assert_eq!(parse_channel_url("http://x/1"), None);
    }

    #[tokio::test]
    async fn plays_the_airing_at_the_moment_and_seeks_into_it() {
        let s = FakeSchedule::with(vec![
            (1, airing(10, t(20, 0, 0), t(20, 30, 0))),
            (1, airing(11, t(20, 30, 0), t(21, 0, 0))),
        ]);
        let none = HashSet::new();
        match plan_next(&s, 1, t(20, 10, 0), &none, Duration::from_secs(60)).await {
            Plan::Programme {
                airing,
                seek_ms,
                until,
            } => {
                assert_eq!(airing.title_id, 10);
                assert_eq!(seek_ms, 600_000);
                assert_eq!(until, t(20, 30, 0));
            }
            p => panic!("{p:?}"),
        }
        // exactly at the boundary the next airing starts from its beginning
        match plan_next(&s, 1, t(20, 30, 0), &none, Duration::from_secs(60)).await {
            Plan::Programme {
                airing, seek_ms, ..
            } => assert_eq!((airing.title_id, seek_ms), (11, 0)),
            p => panic!("{p:?}"),
        }
    }

    #[tokio::test]
    async fn a_gap_is_a_slate_until_the_next_airing() {
        let s = FakeSchedule::with(vec![
            (1, airing(10, t(20, 0, 0), t(20, 30, 0))),
            (1, airing(11, t(20, 31, 0), t(21, 0, 0))),
        ]);
        let none = HashSet::new();
        assert_eq!(
            plan_next(&s, 1, t(20, 30, 0), &none, Duration::from_secs(600)).await,
            Plan::Slate {
                until: t(20, 31, 0),
                reason: SlateReason::Gap
            }
        );
        // a long gap is cut at max_slate so a changed schedule is noticed
        assert_eq!(
            plan_next(&s, 1, t(20, 30, 0), &none, Duration::from_secs(20)).await,
            Plan::Slate {
                until: t(20, 30, 20),
                reason: SlateReason::Gap
            }
        );
        // nothing planned at all
        assert_eq!(
            plan_next(&s, 2, t(20, 30, 0), &none, Duration::from_secs(60)).await,
            Plan::Slate {
                until: t(20, 31, 0),
                reason: SlateReason::Gap
            }
        );
    }

    #[tokio::test]
    async fn a_file_that_ran_out_leaves_a_slate_until_the_slot_ends() {
        let s = FakeSchedule::with(vec![(1, airing(10, t(20, 0, 0), t(20, 30, 0)))]);
        let consumed: HashSet<_> = [t(20, 0, 0)].into_iter().collect();
        assert_eq!(
            plan_next(&s, 1, t(20, 20, 0), &consumed, Duration::from_secs(3600)).await,
            Plan::Slate {
                until: t(20, 30, 0),
                reason: SlateReason::Exhausted
            }
        );
    }

    #[tokio::test]
    async fn a_slot_with_nothing_to_play_is_a_slate() {
        let s = FakeSchedule::with(vec![(1, airing(0, t(20, 0, 0), t(20, 30, 0)))]);
        assert_eq!(
            plan_next(
                &s,
                1,
                t(20, 10, 0),
                &HashSet::new(),
                Duration::from_secs(3600)
            )
            .await,
            Plan::Slate {
                until: t(20, 30, 0),
                reason: SlateReason::Gap
            }
        );
    }

    #[tokio::test]
    async fn a_friend_server_programme_is_played() {
        let mut a = airing(0, t(20, 0, 0), t(20, 30, 0));
        a.remote = Some(tachyon_channels::model::RemoteRef::default());
        let s = FakeSchedule::with(vec![(1, a)]);
        assert!(matches!(
            plan_next(
                &s,
                1,
                t(20, 10, 0),
                &HashSet::new(),
                Duration::from_secs(3600)
            )
            .await,
            Plan::Programme { .. }
        ));
    }

    #[tokio::test]
    async fn a_schedule_error_is_a_short_slate() {
        let s = FakeSchedule::with(vec![(1, airing(10, t(20, 0, 0), t(20, 30, 0)))]);
        *s.fail.lock().unwrap() = true;
        assert_eq!(
            plan_next(
                &s,
                1,
                t(20, 10, 0),
                &HashSet::new(),
                Duration::from_secs(60)
            )
            .await,
            Plan::Slate {
                until: t(20, 10, 10),
                reason: SlateReason::Unknown
            }
        );
    }

    #[test]
    fn guide_rows_use_title_info() {
        let mut titles = HashMap::new();
        titles.insert(
            10,
            TitleInfo {
                title: "Show".into(),
                subtitle: Some("Pilot".into()),
                overview: Some("x".into()),
                season: Some(1),
                episode: Some(2),
                is_movie: false,
            },
        );
        let rows = guide_rows(
            &[
                airing(10, t(20, 0, 0), t(20, 30, 0)),
                airing(99, t(20, 30, 0), t(21, 0, 0)),
            ],
            &titles,
            "Seven",
        );
        assert_eq!(
            (rows[0].title.as_str(), rows[0].episode_num.as_deref()),
            ("Show", Some("S01E02"))
        );
        assert_eq!(rows[0].stop, Some(t(20, 30, 0)));
        assert_eq!(rows[1].title, "Programme");
        let lineup = lineup_rows(&[VirtualChannel {
            id: 3,
            number: 12,
            name: "Twelve".into(),
            logo: None,
            group: None,
        }]);
        assert_eq!(
            (
                lineup[0].key.as_str(),
                lineup[0].number.as_str(),
                lineup[0].stream_url.as_str()
            ),
            ("vc3", "12", "tachyon-channel://3")
        );
    }
}
