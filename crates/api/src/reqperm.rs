//! Who may request, who is approved automatically, how many requests a user has left, and how a
//! request moves between statuses. This follows Seerr: admins can do everything, "manage
//! requests" approves (and is never limited), and quotas are per user with a server-wide default.
//!
//! Permissions live in `users.permissions` (JSON) next to `admin`; a missing key means the
//! default, so servers set up before this keep working: everyone may request, nobody is approved
//! automatically except admins.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::PgPool;

use crate::ApiError;

/// A limit of `limit` per `days` days. `limit == 0` means no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Quota {
    pub limit: i64,
    pub days: i64,
}

impl Quota {
    pub fn active(&self) -> bool {
        self.limit > 0 && self.days > 0
    }
}

/// The server-wide defaults (saved with the requests settings).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Defaults {
    pub movie_quota: Quota,
    pub series_quota: Quota,
    /// Admin requests are approved without anyone clicking (on by default).
    pub auto_approve_admins: bool,
    /// Requests, and the limits on them, count for the whole account instead of each profile
    /// (off by default: they belong to the profile that made them).
    pub per_account: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Perms {
    pub admin: bool,
    pub request_movies: bool,
    pub request_series: bool,
    pub auto_approve_movies: bool,
    pub auto_approve_series: bool,
    pub manage_requests: bool,
    pub report_issues: bool,
    pub manage_issues: bool,
    pub movie_quota: Quota,
    pub series_quota: Quota,
    auto_approve_admins: bool,
}

/// The permission keys a user's `requests` object may hold.
pub const BOOL_KEYS: [&str; 7] = [
    "requestMovies",
    "requestSeries",
    "autoApproveMovies",
    "autoApproveSeries",
    "manageRequests",
    "reportIssues",
    "manageIssues",
];

fn flag(v: &Value, k: &str, default: bool) -> bool {
    v.pointer(&format!("/requests/{k}"))
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

fn quota(v: &Value, k: &str, default: Quota) -> Quota {
    match v.pointer(&format!("/requests/{k}")) {
        Some(q) => serde_json::from_value(q.clone()).unwrap_or(default),
        None => default,
    }
}

impl Perms {
    pub fn from_value(perms: &Value, d: &Defaults) -> Self {
        let admin = crate::admin::is_admin(perms);
        Self {
            admin,
            request_movies: admin || flag(perms, "requestMovies", true),
            request_series: admin || flag(perms, "requestSeries", true),
            auto_approve_movies: flag(perms, "autoApproveMovies", false),
            auto_approve_series: flag(perms, "autoApproveSeries", false),
            manage_requests: admin || flag(perms, "manageRequests", false),
            report_issues: admin || flag(perms, "reportIssues", true),
            manage_issues: admin || flag(perms, "manageIssues", false),
            movie_quota: quota(perms, "movieQuota", d.movie_quota),
            series_quota: quota(perms, "seriesQuota", d.series_quota),
            auto_approve_admins: d.auto_approve_admins,
        }
    }

    pub fn can_request(&self, media_type: &str) -> bool {
        if media_type == "movie" {
            self.request_movies
        } else {
            self.request_series
        }
    }

    /// Whether a new request of this type starts out approved. Managing requests implies it; an
    /// admin's own requests follow the server-wide switch.
    pub fn auto_approves(&self, media_type: &str) -> bool {
        if self.admin {
            return self.auto_approve_admins;
        }
        self.manage_requests
            || if media_type == "movie" {
                self.auto_approve_movies
            } else {
                self.auto_approve_series
            }
    }

    /// Admins and request managers are never limited.
    pub fn quota_for(&self, media_type: &str) -> Option<Quota> {
        let q = if media_type == "movie" {
            self.movie_quota
        } else {
            self.series_quota
        };
        (!self.manage_requests && q.active()).then_some(q)
    }

    /// What the settings screens show: every flag with its effective value.
    pub fn public(&self) -> Value {
        json!({
            "requestMovies": self.request_movies, "requestSeries": self.request_series,
            "autoApproveMovies": self.auto_approve_movies || self.manage_requests, "autoApproveSeries": self.auto_approve_series || self.manage_requests,
            "manageRequests": self.manage_requests, "reportIssues": self.report_issues, "manageIssues": self.manage_issues,
        })
    }
}

/// What a request costs against a quota: movies count one, shows count seasons (Seerr counts a
/// show's seasons). A whole-show request without seasons counts as one.
pub fn cost(media_type: &str, seasons: Option<&[i32]>, episodes: &[(i32, i32)]) -> i64 {
    if media_type == "movie" {
        return 1;
    }
    let mut s: Vec<i32> = seasons.map(<[i32]>::to_vec).unwrap_or_default();
    s.extend(episodes.iter().map(|e| e.0));
    s.sort_unstable();
    s.dedup();
    (s.len() as i64).max(1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaState {
    pub limit: i64,
    pub days: i64,
    pub used: i64,
    pub remaining: i64,
    pub restricted: bool,
}

pub fn quota_state(q: Quota, used: i64) -> QuotaState {
    let remaining = (q.limit - used).max(0);
    QuotaState {
        limit: q.limit,
        days: q.days,
        used,
        remaining,
        restricted: remaining == 0,
    }
}

/// How much of the quota the user has used in the window (declined requests are given back).
pub async fn used(
    pool: &PgPool,
    user: i64,
    profile: Option<i64>,
    media_type: &str,
    days: i64,
) -> Result<i64, ApiError> {
    let rows: Vec<(Option<Value>, Option<Value>)> = sqlx::query_as(
        "SELECT seasons, episodes FROM media_requests
         WHERE user_id = $1 AND media_type = $2 AND status <> 'declined' AND created_at > now() - make_interval(days => $3::int)
           AND profile_id IS NOT NULL AND ($4::bigint IS NULL OR profile_id = $4)",
    )
    .bind(user)
    .bind(media_type)
    .bind(days.clamp(1, 3650) as i32)
    .bind(profile)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(s, e)| {
            let seasons: Option<Vec<i32>> = s.and_then(|v| serde_json::from_value(v).ok());
            let eps: Vec<crate::missing::Ep> = e
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            let eps: Vec<(i32, i32)> = eps.iter().map(|e| (e.season, e.episode)).collect();
            cost(media_type, seasons.as_deref(), &eps)
        })
        .sum())
}

/// Both quotas for the user: `{ "movie": QuotaState|null, "tv": QuotaState|null }`.
pub async fn quota_status(
    pool: &PgPool,
    user: i64,
    profile: Option<i64>,
    p: &Perms,
) -> Result<Value, ApiError> {
    let mut m = Map::new();
    for t in ["movie", "tv"] {
        m.insert(
            t.into(),
            match p.quota_for(t) {
                Some(q) => json!(quota_state(q, used(pool, user, profile, t, q.days).await?)),
                None => Value::Null,
            },
        );
    }
    Ok(Value::Object(m))
}

/// "2 of 5 requests left this week" (None when there is no limit).
pub fn quota_text(kind: &str, s: &QuotaState) -> String {
    let what = if kind == "movie" {
        "movie requests"
    } else {
        "season requests"
    };
    let when = match s.days {
        1 => "today".to_string(),
        7 => "this week".to_string(),
        30 | 31 => "this month".to_string(),
        d => format!("in {d} days"),
    };
    format!("{} of {} {what} left {when}", s.remaining, s.limit)
}

pub async fn defaults(pool: &PgPool) -> Result<Defaults, ApiError> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'requests'")
        .fetch_optional(pool)
        .await?;
    let v = v.unwrap_or(Value::Null);
    let q = |k: &str| {
        v.get(k)
            .and_then(|q| serde_json::from_value::<Quota>(q.clone()).ok())
            .unwrap_or_default()
    };
    Ok(Defaults {
        movie_quota: q("movieQuota"),
        series_quota: q("seriesQuota"),
        auto_approve_admins: v
            .get("autoApproveAdmins")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        per_account: v
            .get("perAccount")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// The profile a caller's requests are limited to: their own profile (the default), or `None`
/// when the server counts requests for the whole account.
pub async fn profile_scope(pool: &PgPool, a: &crate::Authed) -> Result<Option<i64>, ApiError> {
    Ok((!defaults(pool).await?.per_account).then_some(a.profile.0))
}

pub async fn perms_of(pool: &PgPool, user: i64) -> Result<Perms, ApiError> {
    let v = crate::admin_queries::permissions_of(pool, user)
        .await?
        .ok_or_else(|| ApiError::unauthorized("user no longer exists"))?;
    Ok(Perms::from_value(&v, &defaults(pool).await?))
}

/// Keeps a user's request permissions when their `permissions` object is rebuilt, applying the
/// `requests` object of the update (`{ requestMovies: false, movieQuota: {limit, days}, ... }`;
/// a `null` quota clears the override).
pub fn carry(
    perms: &mut Value,
    current: &Value,
    update: &Map<String, Value>,
) -> Result<(), ApiError> {
    let mut r: Map<String, Value> = current
        .get("requests")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(u) = update.get("requests") {
        let u = u
            .as_object()
            .ok_or_else(|| ApiError::bad_request("requests must be an object"))?;
        for k in BOOL_KEYS {
            if let Some(v) = u.get(k) {
                r.insert(
                    k.into(),
                    json!(v.as_bool().ok_or_else(|| ApiError::bad_request(&format!(
                        "{k} must be true or false"
                    )))?),
                );
            }
        }
        for k in ["movieQuota", "seriesQuota"] {
            match u.get(k) {
                None => {}
                Some(Value::Null) => {
                    r.remove(k);
                }
                Some(q) => {
                    let q: Quota = serde_json::from_value(q.clone()).map_err(|_| {
                        ApiError::bad_request(&format!("{k} must be {{limit, days}}"))
                    })?;
                    if q.limit < 0 || q.days < 0 || q.limit > 1000 || q.days > 3650 {
                        return Err(ApiError::bad_request(&format!(
                            "{k}: limit and days must be sensible positive numbers"
                        )));
                    }
                    r.insert(k.into(), json!(q));
                }
            }
        }
    }
    if !r.is_empty() {
        if let Some(o) = perms.as_object_mut() {
            o.insert("requests".into(), Value::Object(r));
        }
    }
    Ok(())
}

/// The editable form of a user's request permissions (raw overrides, for the admin Users page).
pub fn editable(perms: &Value, d: &Defaults) -> Value {
    let p = Perms::from_value(perms, d);
    let raw = perms.get("requests").cloned().unwrap_or_else(|| json!({}));
    json!({
        "requestMovies": flag(perms, "requestMovies", true), "requestSeries": flag(perms, "requestSeries", true),
        "autoApproveMovies": flag(perms, "autoApproveMovies", false), "autoApproveSeries": flag(perms, "autoApproveSeries", false),
        "manageRequests": flag(perms, "manageRequests", false), "reportIssues": flag(perms, "reportIssues", true), "manageIssues": flag(perms, "manageIssues", false),
        "movieQuota": raw.get("movieQuota").cloned().unwrap_or(Value::Null), "seriesQuota": raw.get("seriesQuota").cloned().unwrap_or(Value::Null),
        "effective": p.public(),
    })
}

// ---- the status lifecycle ---------------------------------------------------------------

/// What a manager can do to a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Approve,
    Decline,
    Retry,
}

impl Action {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "approve" => Self::Approve,
            "decline" => Self::Decline,
            "retry" => Self::Retry,
            _ => return None,
        })
    }
}

/// The status after an action, or why it can't be done. Seerr: pending (or declined) requests
/// are approved, pending and in-progress ones can be declined, failed or stuck ones are retried.
pub fn transition(action: Action, status: &str) -> Result<&'static str, &'static str> {
    match (action, status) {
        (_, "available") => Err("already available"),
        (Action::Approve, "pending" | "declined") => Ok("approved"),
        (Action::Approve, _) => Err("already approved"),
        (Action::Decline, "declined") => Err("already declined"),
        (Action::Decline, _) => Ok("declined"),
        (Action::Retry, "failed" | "sent" | "searching") => Ok("approved"),
        (Action::Retry, _) => Err("only failed or stuck requests can be retried"),
    }
}

/// The status shown to people: pending approval, approved, processing (searching or downloading),
/// partially available, available, declined, failed.
pub fn lifecycle(status: &str, has_parts: bool) -> &'static str {
    match status {
        "pending" => "pending",
        "approved" if has_parts => "partial",
        "approved" => "approved",
        "searching" | "sent" if has_parts => "partial",
        "searching" | "sent" => "processing",
        "available" => "available",
        "declined" => "declined",
        "failed" => "failed",
        _ => "pending",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d() -> Defaults {
        Defaults {
            auto_approve_admins: true,
            per_account: false,
            ..Default::default()
        }
    }

    #[test]
    fn defaults_allow_requests_but_not_auto_approval() {
        let p = Perms::from_value(&json!({}), &d());
        assert!(p.can_request("movie") && p.can_request("tv"));
        assert!(
            !p.auto_approves("movie") && !p.manage_requests && p.report_issues && !p.manage_issues
        );
    }

    #[test]
    fn admins_follow_the_global_switch_and_managers_always_auto_approve() {
        let admin = json!({"admin": true});
        assert!(Perms::from_value(&admin, &d()).auto_approves("tv"));
        assert!(!Perms::from_value(&admin, &Defaults::default()).auto_approves("tv"));
        let mgr = json!({"requests": {"manageRequests": true}});
        let p = Perms::from_value(&mgr, &Defaults::default());
        assert!(p.auto_approves("movie") && p.auto_approves("tv") && !p.manage_issues);
        let some = Perms::from_value(&json!({"requests": {"autoApproveMovies": true}}), &d());
        assert!(some.auto_approves("movie") && !some.auto_approves("tv"));
    }

    #[test]
    fn per_type_request_permissions() {
        let p = Perms::from_value(&json!({"requests": {"requestSeries": false}}), &d());
        assert!(p.can_request("movie") && !p.can_request("tv"));
        let admin = Perms::from_value(
            &json!({"admin": true, "requests": {"requestSeries": false}}),
            &d(),
        );
        assert!(admin.can_request("tv"), "admins can always request");
    }

    #[test]
    fn quotas_use_the_user_override_then_the_default_and_skip_managers() {
        let dd = Defaults {
            movie_quota: Quota { limit: 5, days: 7 },
            ..d()
        };
        assert_eq!(
            Perms::from_value(&json!({}), &dd).quota_for("movie"),
            Some(Quota { limit: 5, days: 7 })
        );
        assert_eq!(Perms::from_value(&json!({}), &dd).quota_for("tv"), None);
        let own = json!({"requests": {"movieQuota": {"limit": 2, "days": 1}}});
        assert_eq!(
            Perms::from_value(&own, &dd).quota_for("movie"),
            Some(Quota { limit: 2, days: 1 })
        );
        assert_eq!(
            Perms::from_value(&json!({"admin": true}), &dd).quota_for("movie"),
            None
        );
        assert_eq!(
            Perms::from_value(&json!({"requests": {"manageRequests": true}}), &dd)
                .quota_for("movie"),
            None
        );
    }

    #[test]
    fn show_requests_cost_their_seasons() {
        assert_eq!(cost("movie", None, &[]), 1);
        assert_eq!(cost("tv", Some(&[1, 2]), &[(2, 4), (3, 1)]), 3);
        assert_eq!(cost("tv", None, &[]), 1);
    }

    #[test]
    fn quota_text_reads_like_seerr() {
        let s = quota_state(Quota { limit: 5, days: 7 }, 3);
        assert_eq!((s.remaining, s.restricted), (2, false));
        assert_eq!(
            quota_text("movie", &s),
            "2 of 5 movie requests left this week"
        );
        assert!(quota_state(Quota { limit: 1, days: 30 }, 4).restricted);
    }

    #[test]
    fn transitions() {
        use Action::*;
        assert_eq!(transition(Approve, "pending"), Ok("approved"));
        assert_eq!(transition(Approve, "declined"), Ok("approved"));
        assert!(transition(Approve, "approved").is_err());
        assert_eq!(transition(Decline, "pending"), Ok("declined"));
        assert_eq!(transition(Decline, "sent"), Ok("declined"));
        assert!(transition(Decline, "declined").is_err());
        assert_eq!(transition(Retry, "failed"), Ok("approved"));
        assert_eq!(transition(Retry, "sent"), Ok("approved"));
        assert!(transition(Retry, "pending").is_err());
        assert!(transition(Approve, "available").is_err());
    }

    #[test]
    fn lifecycle_names() {
        assert_eq!(lifecycle("pending", false), "pending");
        assert_eq!(lifecycle("approved", false), "approved");
        assert_eq!(lifecycle("sent", false), "processing");
        assert_eq!(lifecycle("searching", true), "partial");
        assert_eq!(lifecycle("failed", false), "failed");
    }

    #[test]
    fn carry_keeps_and_updates_request_permissions() {
        let current = json!({"admin": false, "requests": {"requestMovies": false, "movieQuota": {"limit": 3, "days": 7}}});
        let mut next = json!({"admin": false});
        let upd = json!({"requests": {"manageRequests": true, "movieQuota": null}});
        carry(&mut next, &current, upd.as_object().unwrap()).unwrap();
        assert_eq!(
            next["requests"],
            json!({"requestMovies": false, "manageRequests": true})
        );
        let bad = json!({"requests": {"requestMovies": "yes"}});
        assert!(carry(&mut json!({}), &current, bad.as_object().unwrap()).is_err());
    }
}
