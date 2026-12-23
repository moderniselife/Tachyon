//! Playback errors people (and the health check) run into: the stable codes and plain words the
//! apps show (`docs/api.md`, "Playback errors"), a record of each failure, and the admin page
//! that groups the same failure across titles and channels and says whether it is a Tachyon bug
//! or a problem at the source.

use axum::http::StatusCode;

use crate::ApiError;

/// What apps say when a channel can't be played. Keep in step with `docs/api.md`.
pub const CHANNEL_UNAVAILABLE: &str = "This channel isn't available right now";
/// What apps say when the title is gone.
pub const TITLE_MISSING: &str = "This title isn't in the library any more";
/// What apps say when an admin stopped the stream and gave no message.
pub const STREAM_STOPPED: &str = "This stream was stopped by the server";
/// Shown by the apps after [`SLOW_SOURCE_AFTER_SECS`] without playback (client side only).
pub const SLOW_SOURCE: &str = "The source is slow, still trying…";
pub const SLOW_SOURCE_AFTER_SECS: u64 = 10;

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

impl ApiError {
    /// The channel can't be played now. `reason` is the technical cause (`error.data.reason`).
    pub fn channel_unavailable(reason: &str) -> Self {
        Self {
            status: StatusCode::FAILED_DEPENDENCY,
            code: "channel_unavailable",
            message: CHANNEL_UNAVAILABLE.to_owned(),
            retry_after: None,
            data: Some(serde_json::json!({ "reason": cut(reason, 300) })),
        }
    }

    /// The channel doesn't exist (any more).
    pub fn channel_gone() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "channel_unavailable",
            message: CHANNEL_UNAVAILABLE.to_owned(),
            retry_after: None,
            data: Some(serde_json::json!({ "reason": "no such channel" })),
        }
    }

    /// The title is not in the library (merged, removed, or nothing left to play).
    pub fn title_missing(reason: &str) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "title_missing",
            message: TITLE_MISSING.to_owned(),
            retry_after: None,
            data: Some(serde_json::json!({ "reason": cut(reason, 300) })),
        }
    }
}

/// A "not found" on the way to playing a title (the title, its file or the version asked for)
/// is `title_missing`; every other error stays as it is.
pub fn title_gone(e: ApiError) -> ApiError {
    if e.status == StatusCode::NOT_FOUND && e.code == "not_found" {
        ApiError::title_missing(&e.message)
    } else {
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_title_has_its_own_code_and_words() {
        let e = title_gone(ApiError::not_found("no such title"));
        assert_eq!(e.code, "title_missing");
        assert_eq!(e.status, StatusCode::NOT_FOUND);
        assert_eq!(e.message, "This title isn't in the library any more");
        assert_eq!(e.data.unwrap()["reason"], "no such title");
    }

    #[test]
    fn other_errors_are_left_alone() {
        assert_eq!(title_gone(ApiError::forbidden("no")).code, "forbidden");
        assert_eq!(
            title_gone(ApiError::bad_gateway("source down")).code,
            "bad_gateway"
        );
    }

    #[test]
    fn a_channel_that_cannot_play_says_so_in_plain_words() {
        let e = ApiError::channel_unavailable("HTTP 403 Forbidden");
        assert_eq!(e.code, "channel_unavailable");
        assert_eq!(e.message, "This channel isn't available right now");
        assert_eq!(e.data.unwrap()["reason"], "HTTP 403 Forbidden");
        assert_eq!(ApiError::channel_gone().status, StatusCode::NOT_FOUND);
    }
}
