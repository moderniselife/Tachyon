//! Configurable badges ("built-in Kometa"). The rules live in the `badge_rules` setting; the
//! defaults reproduce the badges the server always had:
//!
//! 1. New Episode: an episode in the library first aired in the last 7 days (and more than a day
//!    after the show premiered).
//! 2. New Series: the show premiered in the last 60 days.
//!
//! "New" goes by air dates, never by when files reached this server.
//! 3. Binge Ready: the show has ended or was cancelled.
//! 4. Returning: the show is still on air.
//!
//! The first enabled rule that matches wins. Only shows carry a badge. Stream tags (resolution,
//! HDR, audio) on the title page are configured alongside.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::dto::{Badge, Kind};

/// codec type, codec, width, height, HDR or channel layout, as read from the stream table.
pub type StreamRow = (
    String,
    Option<String>,
    Option<i32>,
    Option<i32>,
    Option<String>,
);

/// Setting key in the `settings` table.
pub const SETTING_KEY: &str = "badge_rules";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BadgeRule {
    pub badge: Badge,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// New Episode: the latest aired episode in the library aired within this many days. New
    /// Series: the show premiered within this many days.
    #[serde(default)]
    pub within_days: Option<i64>,
    /// New Episode: the latest episode aired more than this many days after the premiere (so a
    /// brand-new series shows "New Series", not "New Episode").
    #[serde(default)]
    pub min_gap_days: Option<i64>,
    /// Binge Ready, Returning, Ended: the show's TMDB status is one of these.
    #[serde(default)]
    pub statuses: Vec<String>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagRules {
    /// "1080p", "4K"
    #[serde(default = "yes")]
    pub resolution: bool,
    /// "HDR10", "Dolby Vision"
    #[serde(default = "yes")]
    pub hdr: bool,
    /// "EAC3 5.1"
    #[serde(default = "yes")]
    pub audio: bool,
    /// Frames at least this tall are labelled "4K".
    #[serde(default = "default_4k")]
    pub min_height_4k: i32,
}

fn default_4k() -> i32 {
    2000
}

impl Default for TagRules {
    fn default() -> Self {
        Self {
            resolution: true,
            hdr: true,
            audio: true,
            min_height_4k: 2000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BadgeConfig {
    pub rules: Vec<BadgeRule>,
    #[serde(default)]
    pub tags: TagRules,
}

impl Default for BadgeConfig {
    fn default() -> Self {
        let rule = |badge, within_days, min_gap_days, statuses: &[&str]| BadgeRule {
            badge,
            enabled: true,
            within_days,
            min_gap_days,
            statuses: statuses.iter().map(|s| (*s).to_owned()).collect(),
        };
        Self {
            rules: vec![
                rule(Badge::NewEpisode, Some(7), Some(1), &[]),
                rule(Badge::NewSeries, Some(60), None, &[]),
                rule(Badge::BingeReady, None, None, &["Ended", "Canceled"]),
                rule(
                    Badge::Returning,
                    None,
                    None,
                    &["Returning Series", "Continuing"],
                ),
            ],
            tags: TagRules::default(),
        }
    }
}

/// What the library holds of a show, beyond TMDB's status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShowFacts {
    /// Every episode TMDB lists (specials aside) is here and playable.
    pub complete: bool,
    /// A next episode is announced, or one aired in the last 18 months.
    pub airing: bool,
}

impl ShowFacts {
    /// Status alone decides (the badge rules as they were before these facts).
    pub const ANY: ShowFacts = ShowFacts {
        complete: true,
        airing: true,
    };

    /// From a show's metadata and the playable regular episodes the library has.
    pub fn of(meta: &serde_json::Value, ready_episodes: i64, now: DateTime<Utc>) -> Self {
        let total = meta.get("tmdbEpisodes").and_then(serde_json::Value::as_i64);
        let date = |k: &str| {
            meta.get(k)
                .and_then(serde_json::Value::as_str)
                .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        };
        let next = date("nextAirDate");
        let last = date("lastAirDate");
        let airing =
            next.is_some() || last.is_some_and(|l| (now.date_naive() - l).num_days() <= 548);
        ShowFacts {
            complete: total.is_some_and(|t| t > 0 && ready_episodes >= t),
            airing,
        }
    }
}

impl BadgeConfig {
    /// Parse the saved setting; anything unusable falls back to the defaults.
    pub fn from_value(v: Option<&serde_json::Value>) -> Self {
        v.and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }

    /// Check an edit before saving it.
    pub fn validate(&self) -> Result<(), String> {
        for r in &self.rules {
            if r.within_days.is_some_and(|d| !(0..=3650).contains(&d))
                || r.min_gap_days.is_some_and(|d| !(0..=3650).contains(&d))
            {
                return Err("days must be between 0 and 3650".into());
            }
            match r.badge {
                Badge::NewEpisode | Badge::NewSeries if r.within_days.is_none() => {
                    return Err(format!("{:?} needs withinDays", r.badge))
                }
                Badge::BingeReady | Badge::Returning | Badge::Ended if r.statuses.is_empty() => {
                    return Err(format!("{:?} needs at least one status", r.badge))
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The badge for a card. `premiered` is the show's first air date, `latest` the air date of
    /// its newest aired episode in the library, `status` the TMDB status.
    pub fn badge(
        &self,
        kind: Kind,
        added: DateTime<Utc>,
        latest: Option<DateTime<Utc>>,
        status: Option<&str>,
        now: DateTime<Utc>,
    ) -> Option<Badge> {
        self.badge_with(kind, added, latest, status, ShowFacts::ANY, now)
    }

    /// [`BadgeConfig::badge`] with what the library holds of the show: Binge ready needs every
    /// episode here, Returning needs a show still on the air (a next episode announced, or one
    /// aired in the last 18 months), whatever TMDB's status says.
    pub fn badge_with(
        &self,
        kind: Kind,
        added: DateTime<Utc>,
        latest: Option<DateTime<Utc>>,
        status: Option<&str>,
        facts: ShowFacts,
        now: DateTime<Utc>,
    ) -> Option<Badge> {
        if kind != Kind::Show {
            return None;
        }
        for r in self.rules.iter().filter(|r| r.enabled) {
            let hit = match r.badge {
                Badge::NewEpisode => latest.is_some_and(|l| {
                    now - l < Duration::days(r.within_days.unwrap_or(7))
                        && l - added > Duration::days(r.min_gap_days.unwrap_or(1))
                }),
                Badge::NewSeries => {
                    now - added < Duration::days(r.within_days.unwrap_or(60)) && added <= now
                }
                Badge::BingeReady => {
                    facts.complete && status.is_some_and(|s| r.statuses.iter().any(|x| x == s))
                }
                Badge::Returning => {
                    facts.airing && status.is_some_and(|s| r.statuses.iter().any(|x| x == s))
                }
                Badge::Ended => status.is_some_and(|s| r.statuses.iter().any(|x| x == s)),
            };
            if hit {
                return Some(r.badge);
            }
        }
        None
    }

    /// Resolution, HDR and audio tags from a file's default streams
    /// `(kind, codec, height, channels, hdr)`.
    pub fn stream_tags(&self, streams: &[StreamRow]) -> Vec<String> {
        let mut tags = Vec::new();
        for (kind, codec, height, channels, hdr) in streams {
            match kind.as_str() {
                "video" => {
                    if let (true, Some(h)) = (self.tags.resolution, height) {
                        tags.push(if *h >= self.tags.min_height_4k {
                            "4K".to_owned()
                        } else {
                            format!("{h}p")
                        });
                    }
                    if let (true, Some(h)) = (self.tags.hdr, hdr) {
                        tags.push(h.clone());
                    }
                }
                "audio" if self.tags.audio => {
                    let c = codec.clone().unwrap_or_default().to_uppercase();
                    tags.push(match channels {
                        Some(6) => format!("{c} 5.1"),
                        Some(8) => format!("{c} 7.1"),
                        _ => c,
                    });
                }
                _ => {}
            }
        }
        tags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hard-coded logic the evaluator replaced, verbatim.
    fn old_badge_for(
        kind: Kind,
        added: DateTime<Utc>,
        latest: Option<DateTime<Utc>>,
        status: Option<&str>,
        now: DateTime<Utc>,
    ) -> Option<Badge> {
        if kind != Kind::Show {
            return None;
        }
        if let Some(l) = latest {
            if now - l < Duration::days(7) && l - added > Duration::days(1) {
                return Some(Badge::NewEpisode);
            }
        }
        if now - added < Duration::days(60) {
            return Some(Badge::NewSeries);
        }
        match status {
            Some("Ended") | Some("Canceled") => Some(Badge::BingeReady),
            Some("Returning Series") | Some("Continuing") => Some(Badge::Returning),
            _ => None,
        }
    }

    #[test]
    fn defaults_match_the_old_behaviour() {
        let cfg = BadgeConfig::default();
        let now = Utc::now();
        let statuses = [
            None,
            Some("Ended"),
            Some("Canceled"),
            Some("Returning Series"),
            Some("Continuing"),
            Some("In Production"),
        ];
        let ages = [0, 1, 2, 6, 7, 8, 13, 14, 15, 200];
        let mut checked = 0;
        for kind in [Kind::Show, Kind::Movie, Kind::Season, Kind::Episode] {
            for status in statuses {
                for added_days in ages {
                    for latest_days in std::iter::once(None).chain(ages.iter().map(|d| Some(*d))) {
                        let added = now - Duration::days(added_days) - Duration::hours(1);
                        let latest =
                            latest_days.map(|d| now - Duration::days(d) - Duration::minutes(30));
                        assert_eq!(
                            cfg.badge(kind, added, latest, status, now),
                            old_badge_for(kind, added, latest, status, now),
                            "{kind:?} {status:?} {added_days} {latest_days:?}"
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 1000);
    }

    #[test]
    fn binge_ready_needs_every_episode_and_returning_needs_a_show_on_the_air() {
        let cfg = BadgeConfig::default();
        let now = Utc::now();
        let old = now - Duration::days(400);
        let meta = serde_json::json!({ "tmdbEpisodes": 50, "lastAirDate": "2024-03-01" });
        let have_all = ShowFacts::of(&meta, 50, now);
        let have_some = ShowFacts::of(&meta, 14, now);
        assert_eq!(
            cfg.badge_with(Kind::Show, old, Some(old), Some("Ended"), have_all, now),
            Some(Badge::BingeReady)
        );
        assert_eq!(
            cfg.badge_with(Kind::Show, old, Some(old), Some("Ended"), have_some, now),
            None,
            "14 of 50 episodes is not binge ready"
        );
        assert!(
            !ShowFacts::of(&serde_json::json!({}), 50, now).complete,
            "no episode count from TMDB: not claimed"
        );
        // TMDB still says "Returning Series" for a show last aired in 2024 with nothing announced
        let stale = ShowFacts::of(&serde_json::json!({ "lastAirDate": "2024-03-01" }), 0, now);
        assert!(!stale.airing);
        assert_eq!(
            cfg.badge_with(
                Kind::Show,
                old,
                Some(old),
                Some("Returning Series"),
                stale,
                now
            ),
            None
        );
        let announced = ShowFacts::of(
            &serde_json::json!({ "lastAirDate": "2024-03-01", "nextAirDate": "2027-02-01" }),
            0,
            now,
        );
        assert_eq!(
            cfg.badge_with(
                Kind::Show,
                old,
                Some(old),
                Some("Returning Series"),
                announced,
                now
            ),
            Some(Badge::Returning)
        );
        let recent = (now - Duration::days(60))
            .date_naive()
            .format("%Y-%m-%d")
            .to_string();
        assert!(ShowFacts::of(&serde_json::json!({ "lastAirDate": recent }), 0, now).airing);
    }

    #[test]
    fn rules_are_configurable() {
        let mut cfg = BadgeConfig::default();
        let now = Utc::now();
        let old = now - Duration::days(400);
        cfg.rules[2].statuses = vec!["Ended".into()];
        assert_eq!(
            cfg.badge(Kind::Show, old, Some(old), Some("Canceled"), now),
            None,
            "Canceled no longer binge ready"
        );
        cfg.rules[1].enabled = false;
        assert_eq!(
            cfg.badge(
                Kind::Show,
                now - Duration::days(2),
                Some(now - Duration::days(2)),
                None,
                now
            ),
            None,
            "new series disabled"
        );
        cfg.rules[0].within_days = Some(30);
        assert_eq!(
            cfg.badge(Kind::Show, old, Some(now - Duration::days(20)), None, now),
            Some(Badge::NewEpisode)
        );
        // reordering: returning first
        let mut cfg = BadgeConfig::default();
        cfg.rules.reverse();
        assert_eq!(
            cfg.badge(
                Kind::Show,
                now - Duration::days(1),
                Some(now - Duration::days(1)),
                Some("Returning Series"),
                now
            ),
            Some(Badge::Returning)
        );
    }

    #[test]
    fn config_round_trips_and_validates() {
        let cfg = BadgeConfig::default();
        let v = serde_json::to_value(&cfg).unwrap();
        assert_eq!(BadgeConfig::from_value(Some(&v)), cfg);
        assert_eq!(BadgeConfig::from_value(None), cfg);
        assert_eq!(
            BadgeConfig::from_value(Some(&serde_json::json!({"nonsense": 1}))),
            cfg
        );
        assert!(cfg.validate().is_ok());
        let mut bad = cfg.clone();
        bad.rules[2].statuses.clear();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn stream_tags_follow_the_old_detail_logic() {
        let s = |k: &str, c: &str, h: Option<i32>, ch: Option<i32>, hdr: Option<&str>| {
            (
                k.to_owned(),
                Some(c.to_owned()),
                h,
                ch,
                hdr.map(str::to_owned),
            )
        };
        let streams = vec![
            s("video", "hevc", Some(2160), None, Some("HDR10")),
            s("audio", "eac3", None, Some(6), None),
            s("audio", "aac", None, Some(2), None),
        ];
        let cfg = BadgeConfig::default();
        assert_eq!(
            cfg.stream_tags(&streams),
            ["4K", "HDR10", "EAC3 5.1", "AAC"]
        );
        let mut cfg = cfg;
        cfg.tags.audio = false;
        cfg.tags.hdr = false;
        assert_eq!(cfg.stream_tags(&streams), ["4K"]);
        assert_eq!(
            BadgeConfig::default().stream_tags(&[s("video", "h264", Some(1080), None, None)]),
            ["1080p"]
        );
    }
}
