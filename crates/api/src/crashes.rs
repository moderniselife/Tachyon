//! Crash reports from the apps. When an app crashes it saves what happened (the error, where, on
//! which screen) and sends it here the next time it starts, signed in. The server writes it to its
//! log, where an admin (or the beta bot) finds it: `GET /admin/logs?q=app%20crash`. Nothing is stored
//! beyond the log, and a crash report carries no media, only the app's own error text.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::{http::StatusCode, routing::post, Json, Router};
use serde::Deserialize;

use crate::{ApiError, ApiState, Authed};

pub(crate) fn router() -> Router<ApiState> {
    Router::new().route("/clients/crashes", post(report))
}

/// At most this many reports per account an hour (an app stuck crashing on launch can't flood the log).
const PER_HOUR: usize = 20;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Crash {
    /// Which app: "xbox", "android", "ios"...
    app: String,
    version: Option<String>,
    /// The device, e.g. "Xbox Series X" or "Windows.Xbox".
    device: Option<String>,
    /// The screen it was on (a route name).
    screen: Option<String>,
    /// When it crashed, as the app saw it.
    at: Option<String>,
    /// The error, one line: "NullReferenceException: Object reference not set...".
    error: String,
    /// The stack trace and inner errors.
    details: Option<String>,
}

/// Cuts to `max` characters, on a character boundary.
fn cut(s: &str, max: usize) -> String {
    let s = s.trim();
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

fn allowed(user: i64) -> bool {
    static SEEN: OnceLock<Mutex<HashMap<i64, Vec<Instant>>>> = OnceLock::new();
    let mut seen = SEEN.get_or_init(Default::default).lock().unwrap();
    let times = seen.entry(user).or_default();
    let now = Instant::now();
    times.retain(|t| now.duration_since(*t) < Duration::from_secs(3600));
    if times.len() >= PER_HOUR {
        return false;
    }
    times.push(now);
    true
}

/// `POST /clients/crashes`: an app reports a crash; `204`. `429` after 20 in an hour.
async fn report(a: Authed, Json(c): Json<Crash>) -> Result<StatusCode, ApiError> {
    if c.error.trim().is_empty() {
        return Err(ApiError::bad_request("say what the error was"));
    }
    if !allowed(a.user) {
        return Err(ApiError::too_many_requests(
            "this app has sent a lot of crash reports: the server keeps the first 20 an hour",
            3600,
        ));
    }
    let opt = |v: &Option<String>, max| cut(v.as_deref().unwrap_or("?"), max);
    tracing::warn!(
        user = a.user,
        profile = a.profile.0,
        app = %cut(&c.app, 40),
        version = %opt(&c.version, 40),
        device = %opt(&c.device, 80),
        screen = %opt(&c.screen, 80),
        at = %opt(&c.at, 40),
        "app crash: {}\n{}",
        cut(&c.error, 500),
        opt(&c.details, 8000),
    );
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_keeps_short_text_and_ends_long_text_on_a_character() {
        assert_eq!(cut("  short  ", 10), "short");
        assert_eq!(cut("ééééé", 3), "ééé…");
    }

    #[test]
    fn twenty_an_hour_per_account() {
        let user = -4242; // an id no test account has
        assert!((0..PER_HOUR).all(|_| allowed(user)));
        assert!(!allowed(user));
        assert!(allowed(user - 1), "another account isn't held back");
    }
}
