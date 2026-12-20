//! Parental limits: the most restrictive of the user's `maxRating` permission and the
//! profile's `max_rating`, as a minimum age (see `tachyon_rating_age` in migration 0800).
//! A title with no rating of its own takes its show's; a title with no rating at all is
//! hidden from limited profiles (it may be anything).

use axum::extract::{Path, State};
use axum::routing::{patch, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use sqlx::PgPool;

use crate::auth;
use crate::dto::LoginResponse;
use crate::error::ApiError;
use crate::{ApiState, Authed};

pub async fn has_pin(pool: &PgPool, profile: i64) -> Result<bool, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT pin_hash IS NOT NULL FROM profiles WHERE id = $1")
            .bind(profile)
            .fetch_optional(pool)
            .await?
            .unwrap_or(false),
    )
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/auth/profile", post(switch_profile))
        .route("/profiles", post(add_profile))
        .route("/profiles/:id", patch(rename_own_profile))
        .route("/profiles/:id/pin", put(set_pin))
        .route("/profiles/:id/rating", put(set_rating))
        .route("/profiles/:id/default", put(set_default))
}

/// Profiles one account may have.
const MAX_PROFILES: i64 = 12;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewProfile {
    name: String,
    /// A rating limit from the start (a kids profile): "G", "PG", "PG-13", ...
    #[serde(default)]
    max_rating: Option<String>,
}

/// `POST /profiles`: anyone adds a profile to their own account (from the "Who's watching?"
/// picker), except from a profile with a rating limit: a child's profile can't make an
/// unrestricted one. Answers with the account's profiles, as `/auth/me` does.
async fn add_profile(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<NewProfile>,
) -> Result<(axum::http::StatusCode, Json<LoginResponse>), ApiError> {
    let pool = state.catalog.pool();
    let name = b.name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(ApiError::bad_request(
            "A profile needs a name (40 characters at most).",
        ));
    }
    let perms = crate::admin_queries::permissions_of(pool, a.user)
        .await?
        .unwrap_or_default();
    if limit_for(pool, &perms, a.profile.0).await?.is_some() {
        return Err(ApiError::forbidden(
            "Profiles with a rating limit can't add profiles. Switch to an unrestricted profile first.",
        ));
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM profiles WHERE user_id = $1")
        .bind(a.user)
        .fetch_one(pool)
        .await?;
    if count >= MAX_PROFILES {
        return Err(ApiError::conflict(&format!(
            "This account already has {MAX_PROFILES} profiles, the most it can have."
        )));
    }
    let limit = b
        .max_rating
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty());
    if limit.is_some_and(|r| {
        rating_age(r).is_none_or(|age| age >= 18 && !r.eq_ignore_ascii_case("R18+"))
    }) {
        return Err(ApiError::bad_request(
            "That isn't a rating Tachyon knows: try G, PG, PG-13, M or R.",
        ));
    }
    let id = crate::admin_queries::insert_profile(pool, a.user, name).await?;
    if let Some(r) = limit {
        sqlx::query("UPDATE profiles SET max_rating = $2 WHERE id = $1")
            .bind(id)
            .bind(r)
            .execute(pool)
            .await?;
    }
    let (user, profiles) = state.q().user_with_profiles(a.user).await?;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(LoginResponse {
            token: a.token,
            user,
            profiles,
        }),
    ))
}

/// The colours a profile can pick (and the ones handed out by id until it does), and the icons.
pub const PROFILE_COLORS: [&str; 8] = [
    "#7C9CFF", "#5EEAD4", "#F0B35A", "#F472B6", "#A78BFA", "#F87171", "#4ADE80", "#38BDF8",
];
pub const PROFILE_ICONS: [&str; 8] = [
    "\u{1F98A}",
    "\u{1F43C}",
    "\u{1F680}",
    "\u{1F319}",
    "\u{1F525}",
    "\u{1F33F}",
    "\u{2B50}",
    "\u{1F3A7}",
];

/// A profile that never picked a colour gets one from its id, so nobody has to be touched.
pub fn default_color(profile: i64) -> String {
    PROFILE_COLORS[profile.unsigned_abs() as usize % PROFILE_COLORS.len()].to_string()
}

#[derive(Deserialize)]
struct RenameBody {
    /// Left out when only the look changes.
    name: Option<String>,
    /// One of `PROFILE_COLORS`.
    color: Option<String>,
    /// One of `PROFILE_ICONS`, or "" to go back to the first letter.
    icon: Option<String>,
}

/// `PATCH /profiles/{id}` `{ "name": "Mum", "color": "#F472B6", "icon": "..." }` (each optional):
/// rename a profile of your own account (the first one is named after the account's sign-in name
/// until someone does) and pick its colour and icon. Only the profile changes: never the account's
/// sign-in name. A rating-limited profile can rename itself but not the others.
/// Answers like `/auth/me`.
async fn rename_own_profile(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<RenameBody>,
) -> Result<Json<LoginResponse>, ApiError> {
    let pool = state.catalog.pool();
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such profile"))?;
    if !state.q().profile_belongs(id, a.user).await? {
        return Err(ApiError::not_found("no such profile"));
    }
    let name = b.name.as_deref().map(str::trim);
    if name.is_some_and(|n| n.is_empty() || n.chars().count() > 40) {
        return Err(ApiError::bad_request(
            "A profile needs a name (40 characters at most).",
        ));
    }
    if b.color
        .as_deref()
        .is_some_and(|c| !PROFILE_COLORS.contains(&c))
    {
        return Err(ApiError::bad_request("Pick one of the colours offered."));
    }
    if b.icon
        .as_deref()
        .is_some_and(|i| !i.is_empty() && !PROFILE_ICONS.contains(&i))
    {
        return Err(ApiError::bad_request("Pick one of the icons offered."));
    }
    if name.is_none() && b.color.is_none() && b.icon.is_none() {
        return Err(ApiError::bad_request("Nothing to change."));
    }
    if id != a.profile.0 {
        let perms = crate::admin_queries::permissions_of(pool, a.user)
            .await?
            .unwrap_or_default();
        if limit_for(pool, &perms, a.profile.0).await?.is_some() {
            return Err(ApiError::forbidden(
                "Profiles with a rating limit can only change themselves.",
            ));
        }
    }
    if !crate::admin_queries::edit_profile(pool, id, name, b.color.as_deref(), b.icon.as_deref())
        .await?
    {
        return Err(ApiError::not_found("no such profile"));
    }
    let (user, profiles) = state.q().user_with_profiles(a.user).await?;
    Ok(Json(LoginResponse {
        token: a.token,
        user,
        profiles,
    }))
}

#[derive(Deserialize)]
struct DefaultBody {
    default: bool,
}

/// `PUT /profiles/{id}/default` `{ "default": true }`: the account's apps open in this profile
/// without asking who's watching (`false` asks again). From an unrestricted profile only, so a
/// child's profile can't make itself the one everyone lands in. Answers like `/auth/me`.
async fn set_default(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<DefaultBody>,
) -> Result<Json<LoginResponse>, ApiError> {
    let pool = state.catalog.pool();
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such profile"))?;
    if !state.q().profile_belongs(id, a.user).await? {
        return Err(ApiError::not_found("no such profile"));
    }
    let perms = crate::admin_queries::permissions_of(pool, a.user)
        .await?
        .unwrap_or_default();
    if limit_for(pool, &perms, a.profile.0).await?.is_some() {
        return Err(ApiError::forbidden(
            "Profiles with a rating limit can't choose the default profile.",
        ));
    }
    sqlx::query(
        "UPDATE users SET default_profile_id = CASE WHEN $3 THEN $2 WHEN default_profile_id = $2 THEN NULL ELSE default_profile_id END WHERE id = $1",
    )
    .bind(a.user)
    .bind(id)
    .bind(b.default)
    .execute(pool)
    .await?;
    let (user, profiles) = state.q().user_with_profiles(a.user).await?;
    Ok(Json(LoginResponse {
        token: a.token,
        user,
        profiles,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwitchBody {
    profile_id: String,
    #[serde(default)]
    pin: Option<String>,
}

fn valid_pin(pin: &str) -> bool {
    (4..=8).contains(&pin.len()) && pin.chars().all(|c| c.is_ascii_digit())
}

/// Switch to another profile of the account, with its PIN when it has one; returns a token
/// bound to that profile.
async fn switch_profile(
    State(st): State<ApiState>,
    a: Authed,
    Json(b): Json<SwitchBody>,
) -> Result<Json<LoginResponse>, ApiError> {
    let id: i64 = b
        .profile_id
        .parse()
        .map_err(|_| ApiError::not_found("no such profile"))?;
    let row: Option<(i64, Option<String>)> =
        sqlx::query_as("SELECT user_id, pin_hash FROM profiles WHERE id = $1")
            .bind(id)
            .fetch_optional(st.catalog.pool())
            .await?;
    let Some((user, hash)) = row.filter(|r| r.0 == a.user) else {
        return Err(ApiError::not_found("no such profile"));
    };
    if let Some(hash) = hash {
        // Wrong PINs lock the profile out (per account, from any address: parallel or
        // distributed guessing gains nothing), on top of a one-second cost per miss.
        let (key, who) = (format!("account:{user}"), format!("profile:{id}"));
        let now = std::time::Instant::now();
        if let Err(wait) = st.login_limiter.check(&key, &who, now) {
            return Err(ApiError::too_many_requests(
                &format!("too many wrong PINs; try again in {wait} seconds"),
                wait,
            ));
        }
        let ok = b
            .pin
            .as_deref()
            .is_some_and(|p| auth::verify_password(p, &hash));
        if !ok {
            st.login_limiter.failure(&key, &who, now);
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            return Err(ApiError::wrong_pin());
        }
        st.login_limiter.success(&key, &who);
    }
    let (user_dto, profiles) = st.q().user_with_profiles(user).await?;
    let token = crate::accounts::switch_token(&st, &a, id);
    Ok(Json(LoginResponse {
        token,
        user: user_dto,
        profiles,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PinBody {
    pin: Option<String>,
    #[serde(default)]
    current_pin: Option<String>,
}

/// Set or clear a profile's PIN. Changing an existing PIN needs it (or an admin).
async fn set_pin(
    State(st): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<PinBody>,
) -> Result<axum::http::StatusCode, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such profile"))?;
    let pool = st.catalog.pool();
    let row: Option<(i64, Option<String>)> =
        sqlx::query_as("SELECT user_id, pin_hash FROM profiles WHERE id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let Some((user, hash)) = row.filter(|r| r.0 == a.user) else {
        return Err(ApiError::not_found("no such profile"));
    };
    let _ = user;
    let perms = crate::admin_queries::permissions_of(pool, a.user)
        .await?
        .unwrap_or_default();
    if let Some(hash) = hash {
        let unrestricted_admin =
            crate::admin::is_admin(&perms) && limit_for(pool, &perms, a.profile.0).await?.is_none();
        if !unrestricted_admin
            && !b
                .current_pin
                .as_deref()
                .is_some_and(|p| auth::verify_password(p, &hash))
        {
            return Err(ApiError::forbidden("the current PIN is needed"));
        }
    }
    let new_hash = match b.pin.as_deref() {
        None | Some("") => None,
        Some(p) if valid_pin(p) => {
            Some(auth::hash_password(p).map_err(|e| ApiError::internal(&e.to_string()))?)
        }
        Some(_) => return Err(ApiError::bad_request("a PIN is 4 to 8 digits")),
    };
    sqlx::query("UPDATE profiles SET pin_hash = $2 WHERE id = $1")
        .bind(id)
        .bind(new_hash)
        .execute(pool)
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RatingBody {
    max_rating: Option<String>,
}

/// Set a profile's rating limit: admins for any profile; account holders for their own
/// profiles, but only from a profile that has no limit itself (a child can't lift theirs).
async fn set_rating(
    State(st): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<RatingBody>,
) -> Result<axum::http::StatusCode, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such profile"))?;
    let pool = st.catalog.pool();
    let perms = crate::admin_queries::permissions_of(pool, a.user)
        .await?
        .unwrap_or_default();
    let owner: Option<i64> = sqlx::query_scalar("SELECT user_id FROM profiles WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    let Some(owner) = owner else {
        return Err(ApiError::not_found("no such profile"));
    };
    // Whoever is using a limited profile is treated as the child, even on an admin account.
    if limit_for(pool, &perms, a.profile.0).await?.is_some() {
        return Err(ApiError::forbidden(
            "only an unrestricted profile can change rating limits",
        ));
    }
    if !crate::admin::is_admin(&perms) && owner != a.user {
        return Err(ApiError::not_found("no such profile"));
    }
    let rating = b
        .max_rating
        .map(|r| r.trim().to_owned())
        .filter(|r| !r.is_empty());
    sqlx::query("UPDATE profiles SET max_rating = $2 WHERE id = $1")
        .bind(id)
        .bind(rating)
        .execute(pool)
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// The age a rating is meant for, mirroring the SQL function (for the API and tests).
pub fn rating_age(rating: &str) -> Option<i32> {
    let r = rating.trim();
    let r = match r.split_once('/') {
        Some((cc, rest)) if cc.len() == 2 && cc.chars().all(|c| c.is_ascii_alphabetic()) => rest,
        _ => r,
    };
    let r = r.trim().to_ascii_uppercase();
    if r.is_empty() {
        return None;
    }
    Some(match r.as_str() {
        "G" | "TV-Y" | "TV-G" | "C" | "P" | "E" | "U" | "UC" | "0" | "FSK 0" => 0,
        "6" | "FSK 6" => 6,
        "TV-Y7" | "TV-Y7-FV" | "7" => 7,
        "PG" | "TV-PG" => 8,
        "9" => 9,
        "10" => 10,
        "11" => 11,
        "12" | "12A" | "FSK 12" => 12,
        "PG-13" | "13" => 13,
        "TV-14" | "14" => 14,
        "M" | "MA15+" | "MA" | "AV15+" | "15" => 15,
        "16" | "FSK 16" => 16,
        "R" | "TV-MA" => 17,
        _ => 18,
    })
}

/// The caller's limit as an age, or None for no limit.
pub async fn limit_for(
    pool: &PgPool,
    perms: &serde_json::Value,
    profile: i64,
) -> Result<Option<i32>, ApiError> {
    let user = perms
        .get("maxRating")
        .and_then(|v| v.as_str())
        .and_then(rating_age);
    let prof: Option<String> = sqlx::query_scalar("SELECT max_rating FROM profiles WHERE id = $1")
        .bind(profile)
        .fetch_optional(pool)
        .await?
        .flatten();
    let prof = prof.as_deref().and_then(rating_age);
    Ok(match (user, prof) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    })
}

/// SQL for a title's effective rating age (own, else its season's show's), given aliases for
/// the title and its show.
pub fn effective_age_sql(t: &str, show: &str) -> String {
    format!("tachyon_rating_age(coalesce({t}.metadata->>'contentRating', {show}.metadata->>'contentRating'))")
}

/// The ids allowed by an age limit, in the given order.
pub async fn filter_ids(pool: &PgPool, ids: &[i64], max_age: i32) -> Result<Vec<i64>, ApiError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let ok: Vec<i64> = sqlx::query_scalar(&format!(
        "SELECT t.id FROM titles t LEFT JOIN titles s ON s.id = t.parent_id
         LEFT JOIN titles sh ON sh.id = coalesce(s.parent_id, t.parent_id)
         WHERE t.id = ANY($1) AND coalesce({}, 99) <= $2",
        effective_age_sql("t", "sh")
    ))
    .bind(ids)
    .bind(max_age)
    .fetch_all(pool)
    .await?;
    let ok: std::collections::HashSet<i64> = ok.into_iter().collect();
    Ok(ids.iter().copied().filter(|i| ok.contains(i)).collect())
}

#[cfg(test)]
mod tests {
    use super::rating_age;

    #[test]
    fn ages() {
        assert_eq!(rating_age("PG-13"), Some(13));
        assert_eq!(rating_age("au/MA15+"), Some(15));
        assert_eq!(rating_age("TV-Y7"), Some(7));
        assert_eq!(rating_age("gb/12A"), Some(12));
        assert_eq!(rating_age("Not Rated"), Some(18));
        assert_eq!(rating_age("weird"), Some(18), "unknown is treated as adult");
        assert_eq!(rating_age(""), None);
    }
}
