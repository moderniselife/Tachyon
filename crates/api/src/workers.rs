//! `/workers/*`: the routes `tachyon worker` processes use (register, heartbeat, long-poll for
//! jobs, upload segments, finish). Mounted only when `worker_key` is configured; every call
//! carries the key as `Authorization: Bearer <key>` (or `X-Worker-Key`).

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, FromRef, FromRequestParts, Path, Query};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use bytes::Bytes;
use serde::Deserialize;
use tachyon_playback::worker::{
    FinishRequest, RegisterRequest, RegisterResponse, UploadError, WorkerHub, WorkerMsg,
};

use crate::ApiError;

#[derive(Clone)]
struct HubState(Arc<WorkerHub>);

/// A request that presented the worker key.
struct WorkerAuth(Arc<WorkerHub>);

#[axum::async_trait]
impl<S> FromRequestParts<S> for WorkerAuth
where
    HubState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let hub = HubState::from_ref(state).0;
        let presented = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|h| {
                h.strip_prefix("Bearer ")
                    .or_else(|| h.strip_prefix("bearer "))
            })
            .or_else(|| {
                parts
                    .headers
                    .get("x-worker-key")
                    .and_then(|v| v.to_str().ok())
            })
            .ok_or_else(|| ApiError::unauthorized("missing worker key"))?;
        if hub.key_matches(presented) {
            Ok(WorkerAuth(hub))
        } else {
            tracing::warn!("a transcode worker presented a wrong key");
            Err(ApiError::unauthorized("wrong worker key"))
        }
    }
}

/// Segments of a few seconds at high bitrates are tens of megabytes.
const MAX_SEGMENT_BYTES: usize = 512 << 20;

pub(crate) fn router<S: Clone + Send + Sync + 'static>(hub: Arc<WorkerHub>) -> Router<S> {
    Router::new()
        .route("/workers/register", post(register))
        .route("/workers/:id/heartbeat", post(heartbeat))
        .route("/workers/:id/poll", get(poll))
        .route(
            "/workers/jobs/:job/segments/:name",
            put(upload).layer(DefaultBodyLimit::max(MAX_SEGMENT_BYTES)),
        )
        .route("/workers/jobs/:job/finish", post(finish))
        .with_state(HubState(hub))
}

async fn register(
    WorkerAuth(hub): WorkerAuth,
    Json(req): Json<RegisterRequest>,
) -> Result<Json<RegisterResponse>, ApiError> {
    if req.name.trim().is_empty() || req.server_url.trim().is_empty() {
        return Err(ApiError::bad_request("name and serverUrl are required"));
    }
    if req.slots == 0 {
        return Err(ApiError::bad_request("slots must be at least 1"));
    }
    let name = req.name.clone();
    let res = hub.register(req);
    tracing::info!(worker = %name, id = %res.worker_id, "transcode worker registered");
    Ok(Json(res))
}

async fn heartbeat(
    WorkerAuth(hub): WorkerAuth,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if hub.heartbeat(&id) {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("unknown worker: register again"))
    }
}

#[derive(Deserialize)]
struct PollQuery {
    /// Seconds to wait for work (default 10, at most 30).
    wait: Option<u64>,
}

async fn poll(
    WorkerAuth(hub): WorkerAuth,
    Path(id): Path<String>,
    Query(q): Query<PollQuery>,
) -> Result<Json<Vec<WorkerMsg>>, ApiError> {
    let wait = Duration::from_secs(q.wait.unwrap_or(10).min(30));
    hub.poll(&id, wait)
        .await
        .map(Json)
        .ok_or_else(|| ApiError::not_found("unknown worker: register again"))
}

async fn upload(
    WorkerAuth(hub): WorkerAuth,
    Path((job, name)): Path<(String, String)>,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    match hub.upload(&job, &name, body).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(UploadError::UnknownJob) => Err(ApiError::not_found("no such job")),
        Err(UploadError::Gone) => Err(ApiError::gone("the job was cancelled: stop ffmpeg")),
        Err(UploadError::BadName) => Err(ApiError::bad_request(
            "segment names look like raw_00012.mp4 and start at the job's first segment",
        )),
        Err(UploadError::Io(e)) => Err(ApiError::internal(&e)),
    }
}

async fn finish(
    WorkerAuth(hub): WorkerAuth,
    Path(job): Path<String>,
    Json(b): Json<FinishRequest>,
) -> Result<StatusCode, ApiError> {
    if hub.finish(&job, b.ok, b.error) {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("no such job"))
    }
}
