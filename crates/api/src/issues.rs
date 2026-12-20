//! Issues, like Seerr's "report an issue": a person reports a problem with a title (or one
//! episode): video, audio, subtitles or something else, with a comment. People who manage issues
//! see everyone's, comment and resolve; the reporter can follow, comment, close and reopen their
//! own. Everyone involved is notified (see `notify`).

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::notify::{emit, managers, Event};
use crate::{ApiError, ApiState, Authed};

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/issues", get(list).post(create))
        .route("/issues/count", get(count))
        .route("/issues/problems", get(problems))
        .route("/issues/:id", get(detail).delete(remove))
        .route("/issues/:id/comments", post(comment))
        .route("/issues/:id/:action", post(set_status))
}

const KINDS: [&str; 4] = ["video", "audio", "subtitle", "other"];

/// The problems people pick from when reporting: (key, kind, label). Shown in this order.
pub(crate) const PROBLEMS: &[(&str, &str, &str)] = &[
    ("wont_play", "video", "Won't play"),
    ("buffering", "video", "Keeps buffering or freezing"),
    ("poor_quality", "video", "Poor picture quality"),
    ("wrong_video", "video", "Wrong episode or movie"),
    ("cut_short", "video", "Stops early or is cut short"),
    ("wrong_language", "audio", "Wrong audio language"),
    ("audio_sync", "audio", "Sound out of sync"),
    ("no_audio", "audio", "No sound"),
    ("no_subtitles", "subtitle", "Subtitles missing"),
    ("subtitle_sync", "subtitle", "Subtitles out of sync"),
    ("wrong_subtitles", "subtitle", "Wrong subtitles"),
    ("missing_episodes", "other", "Episodes missing"),
    ("wrong_details", "other", "Wrong title, poster or details"),
    ("other", "other", "Something else"),
];

fn problem(key: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    PROBLEMS.iter().find(|p| p.0 == key)
}

/// `GET /issues/problems`: what people can pick from, grouped by kind.
async fn problems(_a: Authed) -> Json<Value> {
    Json(json!({
        "items": PROBLEMS.iter().map(|(key, kind, label)| json!({ "key": key, "kind": kind, "label": label })).collect::<Vec<_>>(),
    }))
}

fn kind_label(k: &str) -> &'static str {
    match k {
        "video" => "Video problem",
        "audio" => "Audio problem",
        "subtitle" => "Subtitle problem",
        _ => "Other problem",
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewIssue {
    title_id: String,
    /// The broad kind; implied by `problem` when that is given.
    kind: Option<String>,
    /// One of `PROBLEMS`.
    problem: Option<String>,
    /// Required without a `problem`.
    message: Option<String>,
    season: Option<i32>,
    episode: Option<i32>,
}

/// What an issue is about, resolved from a title id: the movie or show, and the season and
/// episode when it was an episode.
struct Subject {
    id: i64,
    name: String,
    media_type: &'static str,
    tmdb_id: Option<i64>,
    season: Option<i32>,
    episode: Option<i32>,
}

async fn subject(
    pool: &PgPool,
    id: i64,
    season: Option<i32>,
    episode: Option<i32>,
) -> Result<Subject, ApiError> {
    type R = (
        String,
        String,
        Option<i64>,
        Option<i64>,
        Option<i32>,
        Option<i32>,
    );
    let r: Option<R> = sqlx::query_as("SELECT kind, name, tmdb_id, parent_id, season_number, episode_number FROM titles WHERE id = $1").bind(id).fetch_optional(pool).await?;
    let Some((kind, name, tmdb, parent, sn, en)) = r else {
        return Err(ApiError::not_found("no such title"));
    };
    let show = |id: i64| async move {
        let r: Option<(String, Option<i64>, String, Option<i64>)> =
            sqlx::query_as("SELECT name, tmdb_id, kind, parent_id FROM titles WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await?;
        r.ok_or_else(|| ApiError::not_found("no such title"))
    };
    Ok(match kind.as_str() {
        "movie" => Subject {
            id,
            name,
            media_type: "movie",
            tmdb_id: tmdb,
            season: None,
            episode: None,
        },
        "show" => Subject {
            id,
            name,
            media_type: "tv",
            tmdb_id: tmdb,
            season,
            episode: episode.filter(|_| season.is_some()),
        },
        "season" => {
            let (n, t, _, _) =
                show(parent.ok_or_else(|| ApiError::not_found("no such title"))?).await?;
            Subject {
                id: parent.unwrap_or(id),
                name: n,
                media_type: "tv",
                tmdb_id: t,
                season: sn,
                episode: None,
            }
        }
        _ => {
            let (_, _, _, grand) =
                show(parent.ok_or_else(|| ApiError::not_found("no such title"))?).await?;
            let psn: Option<i32> =
                sqlx::query_scalar("SELECT season_number FROM titles WHERE id = $1")
                    .bind(parent)
                    .fetch_one(pool)
                    .await?;
            let gid = grand.ok_or_else(|| ApiError::not_found("no such title"))?;
            let (n, t, _, _) = show(gid).await?;
            Subject {
                id: gid,
                name: n,
                media_type: "tv",
                tmdb_id: t,
                season: psn,
                episode: en,
            }
        }
    })
}

fn place(season: Option<i32>, episode: Option<i32>) -> String {
    match (season, episode) {
        (Some(s), Some(e)) => format!(" (S{s:02}E{e:02})"),
        (Some(s), None) => format!(" (season {s})"),
        _ => String::new(),
    }
}

async fn create(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<NewIssue>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let p = crate::reqperm::perms_of(pool, a.user).await?;
    if !p.report_issues {
        return Err(ApiError::forbidden("you can't report issues"));
    }
    let picked = match b.problem.as_deref() {
        Some(k) => Some(
            problem(k)
                .ok_or_else(|| ApiError::bad_request("that problem is not one of the choices"))?,
        ),
        None => None,
    };
    let kind = match (picked, b.kind.as_deref()) {
        (Some(p), _) => p.1.to_string(),
        (None, Some(k)) if KINDS.contains(&k) => k.to_string(),
        _ => {
            return Err(ApiError::bad_request(
                "pick what's wrong (or a kind: video, audio, subtitle or other)",
            ))
        }
    };
    let typed = b.message.as_deref().unwrap_or("").trim();
    // a picked problem says enough on its own; the comment is then optional
    let message = match (typed.is_empty(), picked) {
        (false, _) => typed,
        (true, Some(p)) => p.2,
        (true, None) => {
            return Err(ApiError::bad_request(
                "describe the problem (2000 characters at most)",
            ))
        }
    };
    if message.chars().count() > 2000 {
        return Err(ApiError::bad_request(
            "describe the problem (2000 characters at most)",
        ));
    }
    if b.season.is_some_and(|s| s < 0) || b.episode.is_some_and(|e| e < 1) {
        return Err(ApiError::bad_request("season and episode are not valid"));
    }
    let tid: i64 = b
        .title_id
        .parse()
        .map_err(|_| ApiError::not_found("no such title"))?;
    if state
        .qa(&a)
        .await?
        .visible_unhidden(vec![tid])
        .await?
        .is_empty()
    {
        return Err(ApiError::not_found("no such title"));
    }
    let sub = subject(pool, tid, b.season, b.episode).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO issues (user_id, title_id, title, media_type, tmdb_id, season, episode, kind, problem) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(a.user)
    .bind(sub.id)
    .bind(&sub.name)
    .bind(sub.media_type)
    .bind(sub.tmdb_id)
    .bind(sub.season)
    .bind(sub.episode)
    .bind(&kind)
    .bind(picked.map(|p| p.0))
    .fetch_one(pool)
    .await?;
    sqlx::query("INSERT INTO issue_comments (issue_id, user_id, body) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(a.user)
        .bind(message)
        .execute(pool)
        .await?;
    notify_issue(pool, id, "issue_created", a.user, Some(message)).await;
    Ok(Json(json!({ "id": id.to_string(), "status": "open" })))
}

#[derive(Deserialize)]
struct ListQ {
    /// `all` (people who manage issues) or mine (default).
    scope: Option<String>,
    /// `open` (default), `resolved` or `all`.
    status: Option<String>,
    #[serde(rename = "titleId")]
    title_id: Option<String>,
}

type Row = (
    i64,
    i64,
    String,
    Option<i64>,
    String,
    String,
    Option<i64>,
    Option<i32>,
    Option<i32>,
    String,
    String,
    Option<String>,
    chrono::DateTime<chrono::Utc>,
    chrono::DateTime<chrono::Utc>,
    i64,
    Option<String>,
);
const COLS: &str = "i.id, i.user_id, u.name, i.title_id, i.title, i.media_type, i.tmdb_id, i.season, i.episode, i.kind, i.status,
    (SELECT r.name FROM users r WHERE r.id = i.resolved_by), i.created_at, i.updated_at, (SELECT count(*) FROM issue_comments c WHERE c.issue_id = i.id), i.problem";

fn row_json(r: &Row, viewer: i64) -> Value {
    json!({
        "id": r.0.to_string(), "reportedBy": r.2, "mine": r.1 == viewer, "titleId": r.3.map(|t| t.to_string()), "title": r.4, "mediaType": r.5, "tmdbId": r.6,
        "season": r.7, "episode": r.8, "kind": r.9, "problem": r.15,
        "kindLabel": r.15.as_deref().and_then(problem).map(|p| p.2).unwrap_or(kind_label(&r.9)), "status": r.10, "resolvedBy": r.11, "createdAt": r.12, "updatedAt": r.13, "comments": r.14,
    })
}

async fn list(
    State(state): State<ApiState>,
    a: Authed,
    Query(q): Query<ListQ>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let p = crate::reqperm::perms_of(pool, a.user).await?;
    let all = q.scope.as_deref() == Some("all");
    if all && !p.manage_issues {
        return Err(ApiError::forbidden("you can't manage issues"));
    }
    let status = match q.status.as_deref() {
        None | Some("open") => Some("open"),
        Some("resolved") => Some("resolved"),
        Some("all") => None,
        _ => {
            return Err(ApiError::bad_request(
                "status must be open, resolved or all",
            ))
        }
    };
    let title: Option<i64> = q
        .title_id
        .as_deref()
        .map(|t| t.parse().map_err(|_| ApiError::not_found("no such title")))
        .transpose()?;
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM issues i JOIN users u ON u.id = i.user_id
         WHERE ($1 OR i.user_id = $2) AND ($3::text IS NULL OR i.status = $3) AND ($4::bigint IS NULL OR i.title_id = $4)
         ORDER BY i.updated_at DESC LIMIT 200"
    ))
    .bind(all)
    .bind(a.user)
    .bind(status)
    .bind(title)
    .fetch_all(pool)
    .await?;
    Ok(Json(
        json!({ "items": rows.iter().map(|r| row_json(r, a.user)).collect::<Vec<_>>(), "canManage": p.manage_issues }),
    ))
}

/// `GET /issues/count`: open issues (everyone's for people who manage issues, else the caller's).
async fn count(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let p = crate::reqperm::perms_of(pool, a.user).await?;
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM issues WHERE status = 'open' AND ($1 OR user_id = $2)",
    )
    .bind(p.manage_issues)
    .bind(a.user)
    .fetch_one(pool)
    .await?;
    Ok(Json(
        json!({ "open": open, "canManage": p.manage_issues, "canReport": p.report_issues }),
    ))
}

fn id_of(s: &str) -> Result<i64, ApiError> {
    s.parse().map_err(|_| ApiError::not_found("no such issue"))
}

/// The issue when the caller may see it (their own, or any for people who manage issues).
async fn visible(pool: &PgPool, a: &Authed, id: i64) -> Result<(Row, bool), ApiError> {
    let r: Option<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM issues i JOIN users u ON u.id = i.user_id WHERE i.id = $1"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let manage = crate::reqperm::perms_of(pool, a.user).await?.manage_issues;
    match r {
        Some(r) if manage || r.1 == a.user => Ok((r, manage)),
        _ => Err(ApiError::not_found("no such issue")),
    }
}

async fn detail(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let (r, manage) = visible(pool, &a, id_of(&id)?).await?;
    type Comment = (
        i64,
        Option<i64>,
        Option<String>,
        String,
        chrono::DateTime<chrono::Utc>,
    );
    let cs: Vec<Comment> =
        sqlx::query_as("SELECT c.id, c.user_id, u.name, c.body, c.created_at FROM issue_comments c LEFT JOIN users u ON u.id = c.user_id WHERE c.issue_id = $1 ORDER BY c.created_at, c.id")
            .bind(r.0)
            .fetch_all(pool)
            .await?;
    let mut v = row_json(&r, a.user);
    v["thread"] = json!(cs.iter().map(|c| json!({ "id": c.0.to_string(), "user": c.2, "mine": c.1 == Some(a.user), "message": c.3, "createdAt": c.4 })).collect::<Vec<_>>());
    v["canManage"] = json!(manage);
    Ok(Json(v))
}

#[derive(Deserialize)]
struct CommentBody {
    message: String,
}

async fn comment(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<CommentBody>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let (r, _) = visible(pool, &a, id_of(&id)?).await?;
    let m = b.message.trim();
    if m.is_empty() || m.chars().count() > 2000 {
        return Err(ApiError::bad_request(
            "write a comment (2000 characters at most)",
        ));
    }
    sqlx::query("INSERT INTO issue_comments (issue_id, user_id, body) VALUES ($1, $2, $3)")
        .bind(r.0)
        .bind(a.user)
        .bind(m)
        .execute(pool)
        .await?;
    sqlx::query("UPDATE issues SET updated_at = now() WHERE id = $1")
        .bind(r.0)
        .execute(pool)
        .await?;
    notify_issue(pool, r.0, "issue_comment", a.user, Some(m)).await;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /issues/{id}/resolve|reopen`: people who manage issues, and the reporter for their own.
async fn set_status(
    State(state): State<ApiState>,
    a: Authed,
    Path((id, action)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let (r, _) = visible(pool, &a, id_of(&id)?).await?;
    let (next, kind) = match action.as_str() {
        "resolve" => ("resolved", "issue_resolved"),
        "reopen" => ("open", "issue_reopened"),
        _ => return Err(ApiError::not_found("unknown action")),
    };
    if r.10 == next {
        return Err(ApiError::conflict(if next == "open" {
            "already open"
        } else {
            "already resolved"
        }));
    }
    sqlx::query("UPDATE issues SET status = $2, resolved_by = CASE WHEN $2 = 'resolved' THEN $3 ELSE NULL END, resolved_at = CASE WHEN $2 = 'resolved' THEN now() ELSE NULL END, updated_at = now() WHERE id = $1")
        .bind(r.0)
        .bind(next)
        .bind(a.user)
        .execute(pool)
        .await?;
    notify_issue(pool, r.0, kind, a.user, None).await;
    Ok(Json(json!({ "id": r.0.to_string(), "status": next })))
}

async fn remove(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    let pool = state.catalog.pool();
    let (r, manage) = visible(pool, &a, id_of(&id)?).await?;
    if !manage {
        return Err(ApiError::forbidden(
            "only people who manage issues can delete them",
        ));
    }
    sqlx::query("DELETE FROM issues WHERE id = $1")
        .bind(r.0)
        .execute(pool)
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Tells the right people about what happened (best effort): managers about new issues, the
/// reporter and managers about comments and status changes, never the person who did it.
async fn notify_issue(pool: &PgPool, id: i64, kind: &str, actor: i64, text: Option<&str>) {
    if let Err(e) = try_notify(pool, id, kind, actor, text).await {
        tracing::warn!("issue notification: {}", e.message);
    }
}

async fn try_notify(
    pool: &PgPool,
    id: i64,
    kind: &str,
    actor: i64,
    text: Option<&str>,
) -> Result<(), ApiError> {
    type R = (
        i64,
        String,
        String,
        Option<Value>,
        Option<i32>,
        Option<i32>,
        String,
        String,
        Option<i64>,
        Option<i64>,
        String,
    );
    let r: Option<R> = sqlx::query_as(
        "SELECT i.user_id, u.name, i.title, NULL::jsonb, i.season, i.episode, i.kind, i.media_type, i.tmdb_id, i.title_id, (SELECT a.name FROM users a WHERE a.id = $2)
         FROM issues i JOIN users u ON u.id = i.user_id WHERE i.id = $1",
    )
    .bind(id)
    .bind(actor)
    .fetch_optional(pool)
    .await?;
    let Some((
        reporter,
        reporter_name,
        title,
        _,
        season,
        episode,
        problem,
        media_type,
        tmdb_id,
        title_id,
        actor_name,
    )) = r
    else {
        return Ok(());
    };
    let shown = format!("{title}{}", place(season, episode));
    let (subject, message, to_managers, to_reporter) = match kind {
        "issue_created" => (
            format!("New issue: {shown}"),
            format!(
                "{reporter_name} reported a {}: {}",
                kind_label(&problem).to_lowercase(),
                text.unwrap_or("")
            ),
            true,
            false,
        ),
        "issue_comment" => (
            format!("New comment on {shown}"),
            format!("{actor_name}: {}", text.unwrap_or("")),
            true,
            true,
        ),
        "issue_resolved" => (
            format!("Resolved: {shown}"),
            format!("{actor_name} marked the issue as resolved."),
            true,
            true,
        ),
        "issue_reopened" => (
            format!("Reopened: {shown}"),
            format!("{actor_name} reopened the issue."),
            true,
            true,
        ),
        _ => return Ok(()),
    };
    let mut recipients = Vec::new();
    if to_managers {
        recipients.extend(managers(pool, false).await?);
    }
    if to_reporter {
        recipients.push(reporter);
    }
    let mut ev = Event {
        kind: kind.into(),
        subject,
        message,
        link: Some(format!("/issues?open={id}")),
        image: None,
        recipients,
        actor: Some(actor),
        vars: Default::default(),
        raw_body: None,
    };
    for (k, v) in [
        ("media_type", media_type),
        (
            "media_tmdbid",
            tmdb_id.map(|t| t.to_string()).unwrap_or_default(),
        ),
        ("media_title", title),
        ("issue_id", id.to_string()),
        ("issue_type", problem),
        ("reportedBy_username", reporter_name),
        ("comment_message", text.unwrap_or("").to_string()),
        (
            "title_id",
            title_id.map(|t| t.to_string()).unwrap_or_default(),
        ),
    ] {
        ev.vars.insert(k.into(), v);
    }
    emit(pool, ev).await;
    Ok(())
}
