use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

/// What a viewer is told when an admin stopped their stream without writing a message.
pub const STREAM_STOPPED_DEFAULT: &str = "This stream was stopped by the server";

/// An API error: `{error: {code, message}}` with an HTTP status.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    /// Seconds to wait before trying again (sent as `Retry-After`).
    pub retry_after: Option<u64>,
    /// Machine-readable details, sent as `error.data` (e.g. the title a TMDB match clashes with).
    pub data: Option<serde_json::Value>,
}

impl ApiError {
    fn new(status: StatusCode, code: &'static str, message: &str) -> Self {
        Self {
            status,
            code,
            message: message.to_owned(),
            retry_after: None,
            data: None,
        }
    }
    pub fn bad_request(m: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", m)
    }
    pub fn unauthorized(m: &str) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthorized", m)
    }
    pub fn forbidden(m: &str) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", m)
    }
    pub fn not_found(m: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", m)
    }
    /// The profile has a PIN: switch with `POST /auth/profile`.
    pub fn pin_required() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "pin_required",
            "this profile needs its PIN",
        )
    }
    /// The PIN given for a profile was wrong (apps show "Wrong PIN"; other refusals show their own message).
    pub fn wrong_pin() -> Self {
        Self::new(StatusCode::FORBIDDEN, "wrong_pin", "wrong PIN")
    }
    /// The thing existed but is finished with (a cancelled transcode job).
    pub fn gone(m: &str) -> Self {
        Self::new(StatusCode::GONE, "gone", m)
    }
    /// A playback session no longer exists (the server restarted, or its files were removed):
    /// the player starts a new one at the same position. Not `bad_gateway`: nothing is wrong
    /// upstream, and retrying the same session can never work.
    pub fn session_ended() -> Self {
        Self::new(
            StatusCode::GONE,
            "session_ended",
            "this playback session has ended; start playing again",
        )
    }
    /// An admin ended this stream (Now Playing's Stop). `message` is what they wrote, shown to
    /// the viewer as it is; blank gives [`STREAM_STOPPED_DEFAULT`]. `data.custom` says whether the
    /// text is the admin's own.
    pub fn stream_stopped(message: &str) -> Self {
        let custom = !message.trim().is_empty();
        Self {
            data: Some(serde_json::json!({ "custom": custom })),
            ..Self::new(
                StatusCode::GONE,
                "stream_stopped",
                if custom {
                    message.trim()
                } else {
                    STREAM_STOPPED_DEFAULT
                },
            )
        }
    }
    pub fn conflict(m: &str) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", m)
    }
    pub fn busy(m: &str) -> Self {
        Self::new(StatusCode::CONFLICT, "tuner_busy", m)
    }
    pub fn unsupported(m: &str) -> Self {
        Self::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported", m)
    }
    pub fn bad_gateway(m: &str) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, "bad_gateway", m)
    }
    /// Another service (an indexer, SchroDrive, Seerr) said no. Not a 502: Cloudflare and other
    /// proxies put their own page in place of one, and the reason never reaches the person.
    pub fn outside(m: &str) -> Self {
        Self::new(StatusCode::FAILED_DEPENDENCY, "bad_gateway", m)
    }
    pub fn timeout(m: &str) -> Self {
        Self::new(StatusCode::GATEWAY_TIMEOUT, "timeout", m)
    }
    pub fn unavailable(m: &str) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", m)
    }
    /// Too many attempts: try again in `retry_after` seconds.
    pub fn too_many_requests(m: &str, retry_after: u64) -> Self {
        Self {
            retry_after: Some(retry_after),
            ..Self::new(StatusCode::TOO_MANY_REQUESTS, "too_many_requests", m)
        }
    }
    /// The TMDB title (or name) is already attached to another title of this library.
    pub fn duplicate_match(m: &str, other: i64) -> Self {
        Self {
            data: Some(serde_json::json!({ "titleId": other.to_string() })),
            ..Self::new(StatusCode::CONFLICT, "duplicate_match", m)
        }
    }
    /// The password was right; the account also needs its authenticator code (`code`).
    pub fn two_factor_required() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "two_factor_required",
            "enter the code from your authenticator app",
        )
    }
    pub fn internal(m: &str) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", m)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.status.is_server_error() {
            tracing::error!(code = self.code, "{}", self.message);
        }
        // An unexpected failure's text (database errors, file paths) stays in the server log: the
        // caller may be anyone. Deliberate 5xx answers (unavailable, bad gateway) keep theirs.
        let message = if self.code == "internal" {
            "something went wrong on the server; the details are in its log".to_owned()
        } else {
            self.message
        };
        let mut error = serde_json::json!({ "code": self.code, "message": message });
        if let Some(d) = self.data {
            error["data"] = d;
        }
        let body = serde_json::json!({ "error": error });
        let mut res = (self.status, Json(body)).into_response();
        if let Some(secs) = self.retry_after {
            res.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from(secs),
            );
        }
        res
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        if let Some(mapped) = client_db_error(&e) {
            tracing::warn!("database refused the request: {e}");
            return mapped;
        }
        tracing::error!("database: {e}");
        Self::internal("database error")
    }
}

/// Database errors that come from what the client sent (a NUL in a search, a number out of
/// range, a reference to nothing) or from a lost race, answered as such instead of a 500.
fn client_db_error(e: &sqlx::Error) -> Option<ApiError> {
    let code = e.as_database_error()?.code()?;
    Some(match code.as_ref() {
        "22021" | "22P05" => ApiError::bad_request("text can't contain a NUL character"),
        "22P02" | "22003" | "22008" | "22007" | "2201W" | "2201X" | "22001" => {
            ApiError::bad_request("a value in the request is out of range or malformed")
        }
        "23505" => ApiError::conflict("that already exists"),
        "23503" => ApiError::bad_request("the request refers to something that doesn't exist"),
        "40P01" | "40001" => {
            ApiError::unavailable("the server was busy with the same rows; try again")
        }
        _ => return None,
    })
}

impl From<tachyon_catalog::Error> for ApiError {
    fn from(e: tachyon_catalog::Error) -> Self {
        match e {
            tachyon_catalog::Error::NotFound(what) => Self::not_found(what),
            tachyon_catalog::Error::Db(e) => e.into(),
            other => {
                tracing::error!("catalog: {other}");
                Self::internal("catalog error")
            }
        }
    }
}
