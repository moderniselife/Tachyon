use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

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
        Self { status, code, message: message.to_owned(), retry_after: None, data: None }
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
        Self::new(StatusCode::FORBIDDEN, "pin_required", "this profile needs its PIN")
    }
    /// The thing existed but is finished with (a cancelled transcode job).
    pub fn gone(m: &str) -> Self {
        Self::new(StatusCode::GONE, "gone", m)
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
    pub fn timeout(m: &str) -> Self {
        Self::new(StatusCode::GATEWAY_TIMEOUT, "timeout", m)
    }
    pub fn unavailable(m: &str) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", m)
    }
    /// Too many attempts: try again in `retry_after` seconds.
    pub fn too_many_requests(m: &str, retry_after: u64) -> Self {
        Self { retry_after: Some(retry_after), ..Self::new(StatusCode::TOO_MANY_REQUESTS, "too_many_requests", m) }
    }
    /// The TMDB title (or name) is already attached to another title of this library.
    pub fn duplicate_match(m: &str, other: i64) -> Self {
        Self { data: Some(serde_json::json!({ "titleId": other.to_string() })), ..Self::new(StatusCode::CONFLICT, "duplicate_match", m) }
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
        let mut error = serde_json::json!({ "code": self.code, "message": self.message });
        if let Some(d) = self.data {
            error["data"] = d;
        }
        let body = serde_json::json!({ "error": error });
        let mut res = (self.status, Json(body)).into_response();
        if let Some(secs) = self.retry_after {
            res.headers_mut().insert(axum::http::header::RETRY_AFTER, axum::http::HeaderValue::from(secs));
        }
        res
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!("database: {e}");
        Self::internal("database error")
    }
}

impl From<tachyon_catalog::Error> for ApiError {
    fn from(e: tachyon_catalog::Error) -> Self {
        match e {
            tachyon_catalog::Error::NotFound(what) => Self::not_found(what),
            other => {
                tracing::error!("catalog: {other}");
                Self::internal("catalog error")
            }
        }
    }
}
