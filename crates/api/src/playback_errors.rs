//! Playback errors people (and the health check) run into: the stable codes and plain words the
//! apps show (`docs/api.md`, "Playback errors"), a record of each failure, and the admin page
//! that groups the same failure across titles and channels and says whether it is a Tachyon bug
//! or a problem at the source.

use std::collections::{BTreeSet, HashMap};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::{ApiError, ApiState};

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

/// Words that say the failure is at the source (the channel's or provider's side): the stream
/// refused us, isn't there, dropped, or didn't answer. Lowercase; matched against the lowercased
/// error text. Used to mark channels down (only these failures count) and to tell a source
/// problem from a Tachyon bug on the admin page.
const SOURCE_WORDS: &[&str] = &[
    "error opening input",
    "forbidden",
    "access denied",
    "unauthorized",
    "channel not found",
    "not found",
    "server returned",
    "input/output error",
    "i/o error",
    "connection refused",
    "connection reset",
    "connection closed",
    "broken pipe",
    "timed out",
    "timeout",
    "no answer within",
    "didn't send any video",
    "sent nothing playable",
    "sent almost nothing",
    "the segment was empty",
    "the playlist has no segments",
    "no variants",
    "off air",
    "invalid data found when processing input",
    "dns error",
    "error sending request",
    "handshake",
    "certificate",
    "too many requests",
    "provider pushing back",
    "rate limit",
    "no segment after",
    "answered 4",
    "answered 5",
    "it answered",
    "http 429",
    "http 502",
    "http 503",
    "http 504",
    "http 424",
    "source unreachable",
    "source is down",
    // the stream never showed what it carries
    "could not find codec parameters",
    "dimensions not set",
    "sample rate not set",
];

/// Whether this error text reads like the source's fault (see [`SOURCE_WORDS`]).
pub fn is_source_problem(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    SOURCE_WORDS.iter().any(|w| t.contains(w))
}

// ---- who is to blame -------------------------------------------------------------------------

/// Whose fault a failure is, for the admin page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    /// Tachyon itself: our ffmpeg arguments, our schedule, our database, or a reference to a
    /// title that is gone. Worth fixing.
    Bug,
    /// The channel's or provider's side: refused, missing, dropped, too slow to answer.
    Source,
}

impl Class {
    pub fn word(self) -> &'static str {
        match self {
            Class::Bug => "Tachyon bug",
            Class::Source => "Source problem",
        }
    }
}

/// Words that say Tachyon, not the source, got it wrong (lowercase). Checked after "error opening
/// input", which says the source failed even when ffmpeg goes on to complain about its output.
const BUG_WORDS: &[&str] = &[
    "error initializing filter",
    "error reinitializing filters",
    "error while filtering",
    "impossible to convert between the formats",
    "cannot find a matching stream for unlabeled input pad",
    "does not contain any stream",
    "error opening output",
    "nothing is scheduled",
    "programme had not started",
    "database error",
    "panicked",
    "something went wrong on the server",
    "no such file or directory",
    "title isn't in the library",
];

/// The rule the admin page uses, in this order:
///
/// 1. error code `internal` (the server's own fault) is a bug;
/// 2. ffmpeg failing to open its **input** is the source's;
/// 3. text that names our own pipeline failing (a filter that would not start, an output with no
///    streams, an empty schedule, a database error) or `title_missing` is a bug;
/// 4. the codes that blame an outside service (`channel_unavailable`, `bad_gateway`, `timeout`,
///    `unavailable`) and text that reads like the source's fault (403, "channel not found", I/O
///    errors, no answer) are the source's;
/// 5. anything else is a bug: unknown failures should be looked at, not hidden.
pub fn classify(code: &str, text: &str) -> Class {
    let t = text.to_ascii_lowercase();
    if code == "internal" {
        return Class::Bug;
    }
    if t.contains("error opening input") {
        return Class::Source;
    }
    if code == "title_missing" || BUG_WORDS.iter().any(|w| t.contains(w)) {
        return Class::Bug;
    }
    if matches!(
        code,
        "channel_unavailable" | "bad_gateway" | "timeout" | "unavailable"
    ) || is_source_problem(&t)
    {
        return Class::Source;
    }
    Class::Bug
}

/// An error text without what differs between channels and titles (names, addresses, numbers,
/// paths), so the same error on different subjects has the same signature.
pub fn signature(subject: &str, text: &str) -> String {
    let mut t = text.to_ascii_lowercase();
    let subject = subject.trim().to_ascii_lowercase();
    if subject.len() >= 2 {
        t = t.replace(&subject, "");
    }
    // "(Tuner name): ..." left right after the removed name
    let trimmed = t.trim_start();
    let t = if trimmed.starts_with('(') {
        trimmed
            .find(')')
            .map(|i| trimmed[i + 1..].to_owned())
            .unwrap_or_else(|| trimmed.to_owned())
    } else {
        t
    };
    let mut out: Vec<String> = Vec::new();
    for tok in t.split_whitespace() {
        let w = if tok.starts_with("http://") || tok.starts_with("https://") {
            "<url>".to_owned()
        } else if tok.starts_with('/') && tok.matches('/').count() >= 2 {
            "<path>".to_owned()
        } else {
            let mut w = String::with_capacity(tok.len());
            let mut digits = false;
            let tok = hex_addresses_out(tok);
            for c in tok.chars() {
                if c.is_ascii_digit() {
                    if !digits {
                        w.push('#');
                    }
                    digits = true;
                } else {
                    digits = false;
                    w.push(c);
                }
            }
            w
        };
        out.push(w);
    }
    let s = out.join(" ");
    let s = s.trim_start_matches([':', ' ']).to_owned();
    s.chars().take(160).collect()
}

/// "0x55ef3a0b4e40" (a memory address in ffmpeg's log lines) as "0x".
fn hex_addresses_out(tok: &str) -> String {
    let mut out = String::with_capacity(tok.len());
    let mut rest = tok;
    while let Some(i) = rest.find("0x") {
        out.push_str(&rest[..i + 2]);
        rest = rest[i + 2..].trim_start_matches(|c: char| c.is_ascii_hexdigit());
    }
    out.push_str(rest);
    out
}

/// Takes web addresses (they can carry a key or token) out of a text kept for the page.
pub fn scrub(text: &str) -> String {
    text.split(' ')
        .map(|w| {
            let at = w.find("http://").or_else(|| w.find("https://"));
            match at {
                Some(i) => format!("{}<url>", &w[..i]),
                None => w.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---- keeping them -------------------------------------------------------------------------------

/// Failures are kept this long.
pub const KEEP_DAYS: i64 = 30;

/// Writes one failure down (best effort). `kind` is `title`, `channel` or `health`. `text` is the
/// technical reason (the viewer's words are in `code`).
pub async fn record(
    pool: &PgPool,
    kind: &str,
    subject_id: Option<i64>,
    subject_name: &str,
    client: &str,
    code: &str,
    text: &str,
) {
    let text: String = scrub(text).chars().take(500).collect();
    let r = sqlx::query("INSERT INTO playback_errors (kind, subject_id, subject_name, code, message, client) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(kind)
        .bind(subject_id)
        .bind(subject_name.chars().take(200).collect::<String>())
        .bind(code)
        .bind(text)
        .bind(client.chars().take(100).collect::<String>())
        .execute(pool)
        .await;
    if let Err(e) = r {
        tracing::debug!("playback errors: {e}");
        return;
    }
    if rand::random::<u8>() < 6 {
        let _ = sqlx::query(
            "DELETE FROM playback_errors WHERE at < now() - make_interval(days => $1::int)",
        )
        .bind(KEEP_DAYS as i32)
        .execute(pool)
        .await;
    }
}

/// Records the failure of a title's play request: only the ones that say something about the
/// library or the source (not a wrong PIN or a limit).
pub async fn record_title_failure(state: &ApiState, title: i64, client: &str, e: &ApiError) {
    if !(e.status.is_server_error()
        || e.status == StatusCode::FAILED_DEPENDENCY
        || e.code == "title_missing")
    {
        return;
    }
    // the health check picks another title when one is gone: that is not a viewer's failure
    if e.code == "title_missing" && client == crate::canary::CANARY_CLIENT {
        return;
    }
    let name: Option<String> = sqlx::query_scalar(
        "SELECT CASE WHEN t.kind = 'episode' AND sh.name IS NOT NULL THEN sh.name || ' ' || t.name ELSE t.name END
         FROM titles t LEFT JOIN titles se ON se.id = t.parent_id LEFT JOIN titles sh ON sh.id = se.parent_id WHERE t.id = $1",
    )
    .bind(title)
    .fetch_optional(state.catalog.pool())
    .await
    .ok()
    .flatten();
    let reason = e
        .data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or(&e.message);
    record(
        state.catalog.pool(),
        "title",
        Some(title),
        name.as_deref().unwrap_or(""),
        client,
        e.code,
        reason,
    )
    .await;
}

/// Records a live channel that couldn't be played.
pub async fn record_channel_failure(
    pool: &PgPool,
    channel: i64,
    client: &str,
    code: &str,
    reason: &str,
) {
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM tv_channels WHERE id = $1")
        .bind(channel)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    record(
        pool,
        "channel",
        Some(channel),
        name.as_deref().unwrap_or(""),
        client,
        code,
        reason,
    )
    .await;
}

// ---- the page -----------------------------------------------------------------------------------

/// One recorded failure.
#[derive(Debug, Clone)]
pub struct Row {
    pub at: DateTime<Utc>,
    pub kind: String,
    pub subject_id: Option<i64>,
    pub subject_name: String,
    pub code: String,
    pub message: String,
    pub client: String,
}

/// Failures grouped by what went wrong (code and signature), across titles and channels: the
/// Tachyon bugs first, then the most frequent.
pub fn group(rows: &[Row]) -> Value {
    struct G {
        class: Class,
        code: String,
        sample: String,
        kinds: BTreeSet<String>,
        count: u64,
        subjects: HashMap<(String, Option<i64>, String), u64>,
        clients: BTreeSet<String>,
        first: DateTime<Utc>,
        last: DateTime<Utc>,
    }
    let mut groups: HashMap<(String, String), G> = HashMap::new();
    for r in rows {
        // "title missing" is one error however it came about (no such title, no file left)
        let sig = if r.code == "title_missing" {
            String::new()
        } else {
            signature(&r.subject_name, &r.message)
        };
        let key = (r.code.clone(), sig);
        let g = groups.entry(key).or_insert_with(|| G {
            class: classify(&r.code, &r.message),
            code: r.code.clone(),
            sample: r.message.clone(),
            kinds: BTreeSet::new(),
            count: 0,
            subjects: HashMap::new(),
            clients: BTreeSet::new(),
            first: r.at,
            last: r.at,
        });
        g.count += 1;
        g.kinds.insert(r.kind.clone());
        *g.subjects
            .entry((r.kind.clone(), r.subject_id, r.subject_name.clone()))
            .or_default() += 1;
        if !r.client.is_empty() {
            g.clients.insert(r.client.clone());
        }
        if r.at < g.first {
            g.first = r.at;
        }
        if r.at >= g.last {
            g.last = r.at;
            g.sample = r.message.clone();
        }
    }
    let mut list: Vec<(String, G)> = groups
        .into_iter()
        .map(|((code, sig), g)| (format!("{code}:{sig}"), g))
        .collect();
    list.sort_by(|a, b| {
        (a.1.class == Class::Source)
            .cmp(&(b.1.class == Class::Source))
            .then(b.1.count.cmp(&a.1.count))
            .then(b.1.last.cmp(&a.1.last))
    });
    let (mut bugs, mut sources) = (0u64, 0u64);
    let items: Vec<Value> = list
        .into_iter()
        .map(|(key, g)| {
            match g.class {
                Class::Bug => bugs += g.count,
                Class::Source => sources += g.count,
            }
            let mut subjects: Vec<_> = g.subjects.into_iter().collect();
            subjects.sort_by(|a, b| b.1.cmp(&a.1).then(a.0 .2.cmp(&b.0 .2)));
            let subject_count = subjects.len();
            let top: Vec<Value> = subjects
                .into_iter()
                .take(5)
                .map(|((kind, id, name), n)| {
                    json!({ "kind": kind, "id": id.map(|i| i.to_string()), "name": name, "count": n })
                })
                .collect();
            json!({
                "key": key,
                "class": g.class,
                "classLabel": g.class.word(),
                "code": g.code,
                "message": g.sample,
                "kinds": g.kinds,
                "count": g.count,
                "subjectCount": subject_count,
                "subjects": top,
                "clients": g.clients,
                "firstAt": g.first,
                "lastAt": g.last,
            })
        })
        .collect();
    json!({
        "groups": items,
        "totals": { "bug": bugs, "source": sources },
    })
}

#[derive(Deserialize)]
struct ErrorsQuery {
    days: Option<i64>,
}

pub fn admin_router() -> Router<ApiState> {
    Router::new().route("/playback-errors", get(errors_page))
}

/// `GET /admin/playback-errors?days=7`: the failures of the last days, grouped.
async fn errors_page(
    State(st): State<ApiState>,
    _a: crate::admin::DiagAuthed,
    Query(q): Query<ErrorsQuery>,
) -> Result<Json<Value>, ApiError> {
    let days = q.days.unwrap_or(7).clamp(1, KEEP_DAYS);
    let since = Utc::now() - Duration::days(days);
    type DbRow = (
        DateTime<Utc>,
        String,
        Option<i64>,
        String,
        String,
        String,
        String,
    );
    let rows: Vec<DbRow> = sqlx::query_as(
        "SELECT at, kind, subject_id, subject_name, code, message, client FROM playback_errors WHERE at >= $1 ORDER BY at DESC LIMIT 20000",
    )
    .bind(since)
    .fetch_all(st.catalog.pool())
    .await?;
    let rows: Vec<Row> = rows
        .into_iter()
        .map(
            |(at, kind, subject_id, subject_name, code, message, client)| Row {
                at,
                kind,
                subject_id,
                subject_name,
                code,
                message,
                client,
            },
        )
        .collect();
    let mut v = group(&rows);
    v["days"] = json!(days);
    Ok(Json(v))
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
    fn source_failures_are_told_apart() {
        for e in [
            "Sports Grid (tcl): ffmpeg exited (exit status: 8) before the stream started: [in#0] Error opening input: Server returned 403 Forbidden (access denied)",
            "Sky (x) answered but sent nothing playable; the channel may be off air right now.",
            "INDIA TV (vidaa): ffmpeg exited (exit status: 251): Error opening input: Input/output error",
            "Channel not found",
            "no answer within 30 s",
            "answered 404 Not Found",
        ] {
            assert!(is_source_problem(e), "{e}");
        }
        for e in [
            "ffmpeg: Error initializing filter 'aresample' with args",
            "database error",
            "something went wrong on the server",
        ] {
            assert!(!is_source_problem(e), "{e}");
        }
    }

    #[test]
    fn the_classifier_follows_its_documented_order() {
        use Class::{Bug, Source};
        // the source refused or dropped us
        for (code, text) in [
            ("channel_unavailable", "INDIA TV (vidaa): ffmpeg exited (exit status: 251): Error opening input: Input/output error"),
            ("channel_unavailable", "Sports Grid (tcl): Error opening input: Server returned 403 Forbidden (access denied)"),
            ("channel_unavailable", "something the source said we do not know"),
            ("bad_gateway", "the source answered 503"),
            ("health_check", "no segment after 20 s (HTTP 502: tuner did not answer)"),
            ("health_check", "no answer within 30 s"),
        ] {
            assert_eq!(classify(code, text), Source, "{code} {text}");
        }
        // ours
        for (code, text) in [
            ("internal", "database error"),
            ("channel_unavailable", "x: ffmpeg exited (exit status: 234): Output file does not contain any stream | Error opening output files: Invalid argument"),
            ("bad_gateway", "Error initializing filter 'aresample' with args 'async=1000'"),
            ("health_check", "the slate played but the programme had not started after 120 s"),
            ("health_check", "nothing is scheduled on this channel, so only the slate plays"),
            ("title_missing", "no such title"),
            ("health_check", "something nobody has seen before"),
        ] {
            assert_eq!(classify(code, text), Bug, "{code} {text}");
        }
        // an input failure wins over ffmpeg's complaint about its output
        assert_eq!(
            classify(
                "channel_unavailable",
                "Error opening input: Server returned 404 | Error opening output file x"
            ),
            Source
        );
    }

    #[test]
    fn the_same_error_has_one_signature_across_channels() {
        let a = signature(
            "Sports Grid -TCL (Geo)",
            "Sports Grid -TCL (Geo) (tcl): ffmpeg exited (exit status: 8) before the stream started: [in#0 @ 0x55ef3a0b4e40] Error opening input: Server returned 403 Forbidden | Error opening input file https://a.example/x?token=abc123",
        );
        let b = signature(
            "Lucky Dog",
            "Lucky Dog (samsung): ffmpeg exited (exit status: 8) before the stream started: [in#0 @ 0x1a2b] Error opening input: Server returned 403 Forbidden | Error opening input file https://other.example/y",
        );
        assert_eq!(a, b);
        assert!(!a.contains("token") && !a.contains("sports"), "{a}");
        assert_ne!(
            a,
            signature("Lucky Dog", "Lucky Dog (samsung): ffmpeg exited (exit status: 234): Output file does not contain any stream")
        );
    }

    #[test]
    fn addresses_are_taken_out_of_what_is_kept() {
        assert_eq!(
            scrub("Error opening input file https://x.example/a?key=SECRET: nope"),
            "Error opening input file <url> nope"
        );
        assert!(!scrub("see (https://x.example/a?key=SECRET)").contains("SECRET"));
    }

    fn row(mins: i64, kind: &str, id: i64, name: &str, code: &str, msg: &str) -> Row {
        Row {
            at: Utc::now() - Duration::minutes(mins),
            kind: kind.into(),
            subject_id: Some(id),
            subject_name: name.into(),
            code: code.into(),
            message: msg.into(),
            client: "Tachyon for Android".into(),
        }
    }

    #[test]
    fn the_same_error_is_one_group_and_bugs_come_first() {
        let rows = vec![
            row(
                1,
                "channel",
                1,
                "Lucky Dog",
                "channel_unavailable",
                "Lucky Dog (a): Error opening input: Server returned 403 Forbidden",
            ),
            row(
                2,
                "channel",
                2,
                "Sports Grid",
                "channel_unavailable",
                "Sports Grid (b): Error opening input: Server returned 403 Forbidden",
            ),
            row(
                3,
                "channel",
                2,
                "Sports Grid",
                "channel_unavailable",
                "Sports Grid (b): Error opening input: Server returned 403 Forbidden",
            ),
            row(
                4,
                "channel",
                3,
                "Panico",
                "channel_unavailable",
                "Panico (c): Output file does not contain any stream",
            ),
        ];
        let v = group(&rows);
        let g = v["groups"].as_array().unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!(
            g[0]["class"], "bug",
            "bugs first even though they are fewer"
        );
        assert_eq!(g[0]["classLabel"], "Tachyon bug");
        assert_eq!(g[1]["class"], "source");
        assert_eq!(g[1]["count"], 3);
        assert_eq!(g[1]["subjectCount"], 2);
        assert_eq!(g[1]["subjects"][0]["name"], "Sports Grid");
        assert_eq!(v["totals"]["bug"], 1);
        assert_eq!(v["totals"]["source"], 3);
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
