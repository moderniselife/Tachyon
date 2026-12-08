use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

/// An error answered the way Jellyfin does: an HTTP status with an RFC 7807 problem body
/// (always JSON, never HTML, so SDK decoders get something parseable).
#[derive(Debug)]
pub struct JfError {
    pub status: StatusCode,
    pub message: String,
}

pub type JfResult<T> = Result<T, JfError>;

impl JfError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }
    pub fn bad_request(m: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, m)
    }
    /// 401, never 403: clients treat 401 as "log in again".
    pub fn unauthorized(m: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, m)
    }
    pub fn not_found(m: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, m)
    }
    pub fn internal(m: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, m)
    }
}

impl IntoResponse for JfError {
    fn into_response(self) -> Response {
        if self.status.is_server_error() {
            tracing::error!("jellyfin api: {}", self.message);
        }
        let body = serde_json::json!({
            "type": "https://tools.ietf.org/html/rfc9110#section-15",
            "title": self.message,
            "status": self.status.as_u16(),
        });
        (self.status, Json(body)).into_response()
    }
}

impl From<sqlx::Error> for JfError {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!("database: {e}");
        Self::internal("database error")
    }
}

impl From<tachyon_catalog::Error> for JfError {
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
