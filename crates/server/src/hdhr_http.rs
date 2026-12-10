//! HDHomeRun-compatible endpoints for the built-in channels (off unless
//! `channels_hdhr_enabled`), under `/hdhr/<device key>/`: `discover.json`, `lineup.json`,
//! `lineup_status.json`, `xmltv.xml` and `auto/v<number>` (the channel as MPEG-TS). The key in
//! the URL is the credential, because Plex DVR cannot send headers.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use tachyon_livetv::hdhr_out::{self, HdhrIdentity};
use tachyon_livetv::{LiveTv, LiveTvError};

#[derive(Clone)]
struct Hdhr {
    tv: Arc<LiveTv>,
    key: Arc<String>,
}

pub fn routes(tv: Arc<LiveTv>, key: String) -> Router {
    Router::new()
        .route("/hdhr/:key/discover.json", get(discover))
        .route("/hdhr/:key/lineup.json", get(lineup))
        .route("/hdhr/:key/lineup_status.json", get(lineup_status))
        .route("/hdhr/:key/xmltv.xml", get(xmltv))
        .route("/hdhr/:key/auto/:chan", get(stream))
        .with_state(Hdhr {
            tv,
            key: Arc::new(key),
        })
}

fn authed(h: &Hdhr, key: &str) -> Result<(), Response> {
    if hdhr_out::key_matches(key, &h.key) {
        Ok(())
    } else {
        Err(StatusCode::NOT_FOUND.into_response())
    }
}

/// `http://host:port/hdhr/<key>` as the client reached us.
fn base_url(headers: &HeaderMap, key: &str) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost");
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .filter(|s| *s == "https" || *s == "http")
        .unwrap_or("http");
    format!("{scheme}://{host}/hdhr/{key}")
}

fn identity(h: &Hdhr, headers: &HeaderMap, key: &str) -> HdhrIdentity {
    HdhrIdentity {
        base_url: base_url(headers, key),
        device_id: hdhr_out::device_id(&h.key),
        friendly_name: "Tachyon channels".into(),
        tuner_count: 4,
    }
}

fn error(e: LiveTvError) -> Response {
    let code = match &e {
        LiveTvError::NotFound(_) => StatusCode::NOT_FOUND,
        LiveTvError::Busy(_) => StatusCode::SERVICE_UNAVAILABLE,
        LiveTvError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (code, e.to_string()).into_response()
}

async fn discover(State(h): State<Hdhr>, Path(key): Path<String>, headers: HeaderMap) -> Response {
    if let Err(r) = authed(&h, &key) {
        return r;
    }
    Json(hdhr_out::discover_json(&identity(&h, &headers, &key))).into_response()
}

async fn lineup_status(State(h): State<Hdhr>, Path(key): Path<String>) -> Response {
    if let Err(r) = authed(&h, &key) {
        return r;
    }
    Json(hdhr_out::lineup_status_json()).into_response()
}

async fn lineup(State(h): State<Hdhr>, Path(key): Path<String>, headers: HeaderMap) -> Response {
    if let Err(r) = authed(&h, &key) {
        return r;
    }
    match h.tv.virtual_channels().await {
        Ok(ch) => Json(hdhr_out::lineup_json(&identity(&h, &headers, &key), &ch)).into_response(),
        Err(e) => error(e),
    }
}

async fn xmltv(State(h): State<Hdhr>, Path(key): Path<String>) -> Response {
    if let Err(r) = authed(&h, &key) {
        return r;
    }
    let result = async {
        let channels = h.tv.virtual_channels().await?;
        let ids: Vec<i64> = channels.iter().map(|c| c.id).collect();
        let now = chrono::Utc::now();
        let guide = if ids.is_empty() {
            vec![]
        } else {
            h.tv.guide(
                now - chrono::Duration::hours(2),
                now + chrono::Duration::hours(70),
                &ids,
            )
            .await?
            .channels
        };
        let programmes: Vec<_> = guide.into_iter().flat_map(|c| c.programmes).collect();
        Ok::<_, LiveTvError>(hdhr_out::xmltv(&channels, &programmes))
    }
    .await;
    match result {
        Ok(x) => (
            [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
            x,
        )
            .into_response(),
        Err(e) => error(e),
    }
}

/// `/auto/v<number>`: the channel as MPEG-TS, until the client goes away.
async fn stream(State(h): State<Hdhr>, Path((key, chan)): Path<(String, String)>) -> Response {
    if let Err(r) = authed(&h, &key) {
        return r;
    }
    let Some(number) = chan.strip_prefix('v').filter(|n| !n.is_empty()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut ts = match h.tv.virtual_ts(number).await {
        Ok(t) => t,
        Err(e) => return error(e),
    };
    let body = Body::from_stream(async_stream::stream! {
        while let Ok(Some(c)) = ts.next_chunk().await {
            yield Ok::<_, std::io::Error>(c);
        }
    });
    (
        [
            (header::CONTENT_TYPE, "video/mp2t"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}
