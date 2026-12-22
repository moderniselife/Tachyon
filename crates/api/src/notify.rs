//! Notifications for requests and issues, like Seerr's agents.
//!
//! - In-app: a row per recipient in `notifications` (the bell in the web app and the apps
//!   read them through `/notifications`).
//! - Email: through the SMTP server in the admin settings, to the address each user entered in
//!   their notification preferences.
//! - Discord and a generic webhook with a JSON template (`{{subject}}`, `{{message}}`, ...), for
//!   everything that happens (or the event types the admin picked).
//!
//! Secrets (SMTP password, Discord URL, webhook header) are write-only in the API. Web Push is
//! not offered: the server has no push service or VAPID keys.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState, Authed};

const KEY: &str = "notifications";

/// Every event kind, its label, and who it goes to (`you` = the person it is about, `admin` =
/// the people who manage requests or issues).
pub const KINDS: [(&str, &str, &str); 11] = [
    ("request_pending", "A request needs approval", "admin"),
    ("request_approved", "Your request was approved", "you"),
    ("request_declined", "Your request was declined", "you"),
    ("request_available", "Your request is available", "you"),
    ("request_failed", "A request failed", "you"),
    ("search_failing", "Requests can't be found", "admin"),
    ("list_available", "Something on your list arrived", "you"),
    ("issue_created", "A problem was reported", "admin"),
    ("issue_comment", "Someone commented on an issue", "you"),
    ("issue_resolved", "An issue was resolved", "you"),
    ("issue_reopened", "An issue was reopened", "you"),
];

/// Playback events for home automation. Only the webhook (and Discord) can send them, and only
/// when the admin lists them in its types: an empty list means "every request event", never these.
pub const PLAY_KINDS: [(&str, &str); 4] = [
    ("play.start", "Playback started"),
    ("play.pause", "Playback paused"),
    ("play.resume", "Playback resumed"),
    ("play.stop", "Playback stopped"),
];

/// Steps a request goes through after it is approved. They only reach Discord and the webhook (never
/// the bell or email, which would be noise for the requester), and only when the admin lists them
/// in a channel's types: an empty list means "every request event" and never these.
pub const PROGRESS_KINDS: [(&str, &str); 2] = [
    ("request_searching", "A request is being searched for"),
    ("request_downloading", "A request was sent to download"),
];

fn is_play(kind: &str) -> bool {
    PLAY_KINDS.iter().any(|x| x.0 == kind)
}

/// Events a channel only gets when its types list them by name.
fn opt_in(kind: &str) -> bool {
    is_play(kind) || PROGRESS_KINDS.iter().any(|x| x.0 == kind)
}

pub fn known_kind(k: &str) -> bool {
    KINDS.iter().any(|x| x.0 == k) || opt_in(k)
}

#[derive(Debug, Clone, Default)]
pub struct Event {
    pub kind: String,
    pub subject: String,
    pub message: String,
    /// An app path such as `/requests`.
    pub link: Option<String>,
    pub image: Option<String>,
    pub recipients: Vec<i64>,
    /// Who caused it (not notified about their own actions).
    pub actor: Option<i64>,
    /// Template variables (`media_type`, `request_id`, ...).
    pub vars: BTreeMap<String, String>,
    /// For the webhook, when no template of the admin's is set: sent as is.
    pub raw_body: Option<String>,
}

// ---- settings ----------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Smtp {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub from: String,
    /// `starttls` (587), `tls` (465) or `none`.
    pub security: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Discord {
    pub enabled: bool,
    pub url: String,
    pub username: String,
    pub types: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Webhook {
    pub enabled: bool,
    pub url: String,
    pub auth_header: String,
    pub template: String,
    pub types: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// The address people use for the web app, so links in emails and webhooks work.
    pub app_url: String,
    pub smtp: Smtp,
    pub discord: Discord,
    pub webhook: Webhook,
}

pub const DEFAULT_TEMPLATE: &str = r#"{
  "notification_type": "{{notification_type}}",
  "event": "{{event}}",
  "subject": "{{subject}}",
  "message": "{{message}}",
  "image": "{{image}}",
  "link": "{{link}}",
  "{{media}}": { "media_type": "{{media_type}}", "tmdbId": "{{media_tmdbid}}", "title": "{{media_title}}" },
  "{{request}}": { "request_id": "{{request_id}}", "requestedBy_username": "{{requestedBy_username}}", "decline_reason": "{{decline_reason}}" },
  "{{issue}}": { "issue_id": "{{issue_id}}", "issue_type": "{{issue_type}}", "reportedBy_username": "{{reportedBy_username}}", "comment_message": "{{comment_message}}" }
}"#;

pub async fn config(pool: &PgPool) -> Result<Config, ApiError> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(KEY)
        .fetch_optional(pool)
        .await?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

fn public(c: &Config) -> Value {
    json!({
        "appUrl": c.app_url,
        "smtp": { "enabled": c.smtp.enabled, "host": c.smtp.host, "port": c.smtp.port, "user": c.smtp.user, "hasPassword": !c.smtp.password.is_empty(), "from": c.smtp.from, "security": c.smtp.security },
        "discord": { "enabled": c.discord.enabled, "hasUrl": !c.discord.url.is_empty(), "username": c.discord.username, "types": c.discord.types },
        "webhook": { "enabled": c.webhook.enabled, "url": c.webhook.url, "hasAuthHeader": !c.webhook.auth_header.is_empty(), "template": if c.webhook.template.is_empty() { DEFAULT_TEMPLATE } else { &c.webhook.template }, "types": c.webhook.types },
        "kinds": KINDS.iter().map(|k| json!({ "kind": k.0, "label": k.1, "audience": k.2 })).chain(PROGRESS_KINDS.iter().map(|k| json!({ "kind": k.0, "label": k.1, "audience": "admin" }))).chain(PLAY_KINDS.iter().map(|k| json!({ "kind": k.0, "label": k.1, "audience": "automation" }))).collect::<Vec<_>>(),
    })
}

fn text(o: &Value, k: &str) -> Result<Option<String>, ApiError> {
    o.get(k)
        .map(|v| {
            v.as_str()
                .map(|x| x.trim().to_string())
                .ok_or_else(|| ApiError::bad_request(&format!("{k} must be text")))
        })
        .transpose()
}

fn flag(o: &Value, k: &str) -> Result<Option<bool>, ApiError> {
    o.get(k)
        .map(|v| {
            v.as_bool()
                .ok_or_else(|| ApiError::bad_request(&format!("{k} must be true or false")))
        })
        .transpose()
}

fn types(o: &Value) -> Result<Option<Vec<String>>, ApiError> {
    let Some(v) = o.get("types") else {
        return Ok(None);
    };
    let a = v
        .as_array()
        .ok_or_else(|| ApiError::bad_request("types must be a list"))?;
    let t: Vec<String> = a
        .iter()
        .filter_map(|x| x.as_str().map(str::to_owned))
        .collect();
    if t.iter().any(|k| !known_kind(k)) {
        return Err(ApiError::bad_request("unknown notification type"));
    }
    Ok(Some(t))
}

fn url(u: String) -> Result<String, ApiError> {
    if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
        return Err(ApiError::bad_request(
            "urls must start with http:// or https://",
        ));
    }
    Ok(u)
}

/// Applies a partial update; a missing secret keeps the saved one, an empty one clears it.
pub fn merged(cur: &Config, b: &Value) -> Result<Config, ApiError> {
    let mut c = cur.clone();
    if let Some(u) = text(b, "appUrl")? {
        c.app_url = url(u.trim_end_matches('/').to_string())?;
    }
    if let Some(o) = b.get("smtp") {
        if let Some(v) = flag(o, "enabled")? {
            c.smtp.enabled = v;
        }
        if let Some(v) = text(o, "host")? {
            c.smtp.host = v;
        }
        if let Some(p) = o.get("port") {
            c.smtp.port = p
                .as_u64()
                .filter(|p| (1..=65535).contains(p))
                .ok_or_else(|| ApiError::bad_request("port must be 1 to 65535"))?
                as u16;
        }
        if let Some(v) = text(o, "user")? {
            c.smtp.user = v;
        }
        if let Some(v) = text(o, "password")? {
            c.smtp.password = v;
        }
        if let Some(v) = text(o, "from")? {
            if !v.is_empty() && !v.contains('@') {
                return Err(ApiError::bad_request("from must be an email address"));
            }
            c.smtp.from = v;
        }
        if let Some(v) = text(o, "security")? {
            if !matches!(v.as_str(), "starttls" | "tls" | "none") {
                return Err(ApiError::bad_request(
                    "security must be starttls, tls or none",
                ));
            }
            c.smtp.security = v;
        }
    }
    if let Some(o) = b.get("discord") {
        if let Some(v) = flag(o, "enabled")? {
            c.discord.enabled = v;
        }
        if let Some(v) = text(o, "url")? {
            c.discord.url = url(v)?;
        }
        if let Some(v) = text(o, "username")? {
            c.discord.username = v;
        }
        if let Some(t) = types(o)? {
            c.discord.types = t;
        }
    }
    if let Some(o) = b.get("webhook") {
        if let Some(v) = flag(o, "enabled")? {
            c.webhook.enabled = v;
        }
        if let Some(v) = text(o, "url")? {
            c.webhook.url = url(v)?;
        }
        if let Some(v) = text(o, "authHeader")? {
            c.webhook.auth_header = v;
        }
        if let Some(v) = o.get("template") {
            let t = v
                .as_str()
                .ok_or_else(|| ApiError::bad_request("template must be text"))?
                .trim()
                .to_string();
            if t == DEFAULT_TEMPLATE.trim() {
                c.webhook.template.clear();
            } else {
                if !t.is_empty() {
                    let sample = render_template(&t, &sample_event().vars_for_template(&c));
                    serde_json::from_str::<Value>(&sample).map_err(|e| {
                        ApiError::bad_request(&format!(
                            "the template is not valid JSON once filled in: {e}"
                        ))
                    })?;
                }
                c.webhook.template = t;
            }
        }
        if let Some(t) = types(o)? {
            c.webhook.types = t;
        }
    }
    if c.smtp.enabled && (c.smtp.host.is_empty() || c.smtp.from.is_empty()) {
        return Err(ApiError::bad_request(
            "email needs a host and a from address",
        ));
    }
    if c.discord.enabled && c.discord.url.is_empty() {
        return Err(ApiError::bad_request("Discord needs a webhook URL"));
    }
    if c.webhook.enabled && c.webhook.url.is_empty() {
        return Err(ApiError::bad_request("the webhook needs a URL"));
    }
    Ok(c)
}

// ---- templates ---------------------------------------------------------------------------

/// Escapes text for the inside of a JSON string.
fn json_escape(s: &str) -> String {
    let q = serde_json::to_string(s).unwrap_or_default();
    q[1..q.len().saturating_sub(1)].to_string()
}

/// Replaces `{{name}}` with the JSON-escaped value (so templates write `"{{subject}}"`). The
/// words `media`, `request` and `issue` stand for themselves, to be used as keys like Seerr's.
pub fn render_template(tpl: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find("}}") {
            Some(j) => {
                let name = after[..j].trim();
                match name {
                    "media" | "request" | "issue" => out.push_str(name),
                    _ => out.push_str(&json_escape(
                        vars.get(name).map(String::as_str).unwrap_or(""),
                    )),
                }
                rest = &after[j + 2..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

impl Event {
    /// The variables a template can use.
    pub fn vars_for_template(&self, c: &Config) -> BTreeMap<String, String> {
        let mut v = self.vars.clone();
        v.insert("notification_type".into(), self.kind.to_uppercase());
        v.insert("event".into(), label(&self.kind).to_string());
        v.insert("subject".into(), self.subject.clone());
        v.insert("message".into(), self.message.clone());
        v.insert("image".into(), self.image.clone().unwrap_or_default());
        v.insert("link".into(), self.abs_link(c).unwrap_or_default());
        v
    }

    pub fn abs_link(&self, c: &Config) -> Option<String> {
        let l = self.link.as_deref()?;
        Some(if c.app_url.is_empty() || l.starts_with("http") {
            l.to_string()
        } else {
            format!("{}{l}", c.app_url)
        })
    }
}

pub fn label(kind: &str) -> &'static str {
    KINDS
        .iter()
        .map(|k| (k.0, k.1))
        .chain(PROGRESS_KINDS)
        .chain(PLAY_KINDS)
        .find(|k| k.0 == kind)
        .map(|k| k.1)
        .unwrap_or("Notification")
}

fn sample_event() -> Event {
    let mut e = Event {
        kind: "request_approved".into(),
        subject: "Dune".into(),
        message: "Your request was approved".into(),
        link: Some("/requests".into()),
        ..Default::default()
    };
    for (k, v) in [
        ("media_type", "movie"),
        ("media_tmdbid", "438631"),
        ("media_title", "Dune"),
        ("request_id", "1"),
        ("requestedBy_username", "joe"),
    ] {
        e.vars.insert(k.into(), v.into());
    }
    e
}

// ---- email -------------------------------------------------------------------------------

/// Sends one email. The real one speaks SMTP; tests use a recorder.
#[axum::async_trait]
pub trait Mailer: Send + Sync {
    async fn send(&self, to: &str, subject: &str, body: &str) -> Result<(), String>;
}

#[axum::async_trait]
impl Mailer for Smtp {
    async fn send(&self, to: &str, subject: &str, body: &str) -> Result<(), String> {
        tokio::time::timeout(Duration::from_secs(30), smtp_send(self, to, subject, body))
            .await
            .map_err(|_| "the mail server took too long".to_string())?
    }
}

fn clean_header(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

#[allow(deprecated)]
fn tls_connector() -> tokio_rustls::TlsConnector {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("tls versions")
    .with_root_certificates(roots)
    .with_no_client_auth();
    tokio_rustls::TlsConnector::from(Arc::new(cfg))
}

type Rd<S> = tokio::io::BufReader<S>;

/// One (possibly multi-line) reply: its code and text.
async fn reply<S: tokio::io::AsyncRead + Unpin>(r: &mut Rd<S>) -> Result<(u16, String), String> {
    use tokio::io::AsyncBufReadExt;
    let mut text = String::new();
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).await.map_err(|e| e.to_string())? == 0 {
            return Err("the mail server hung up".into());
        }
        let line = line.trim_end();
        let code: u16 = line
            .get(..3)
            .and_then(|c| c.parse().ok())
            .ok_or_else(|| format!("unexpected reply: {line}"))?;
        text.push_str(line.get(4..).unwrap_or(""));
        text.push('\n');
        if line.as_bytes().get(3) != Some(&b'-') {
            return Ok((code, text));
        }
    }
}

async fn cmd<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    r: &mut Rd<S>,
    line: &str,
    ok: &[u16],
) -> Result<String, String> {
    use tokio::io::AsyncWriteExt;
    r.get_mut()
        .write_all(format!("{line}\r\n").as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let (code, text) = reply(r).await?;
    if !ok.contains(&code) {
        let shown = if line.starts_with("AUTH") {
            "AUTH"
        } else {
            line
        };
        return Err(format!(
            "the mail server answered {code} to {shown}: {}",
            text.trim()
        ));
    }
    Ok(text)
}

/// The conversation after the greeting: login, envelope and message.
async fn session<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    r: &mut Rd<S>,
    c: &Smtp,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<(), String> {
    use base64::Engine;
    use tokio::io::AsyncWriteExt;
    if !c.user.is_empty() {
        let tok = base64::engine::general_purpose::STANDARD
            .encode(format!("\0{}\0{}", c.user, c.password));
        cmd(r, &format!("AUTH PLAIN {tok}"), &[235])
            .await
            .map_err(|_| "the mail server refused the login".to_string())?;
    }
    cmd(r, &format!("MAIL FROM:<{}>", clean_header(&c.from)), &[250]).await?;
    cmd(r, &format!("RCPT TO:<{}>", clean_header(to)), &[250, 251]).await?;
    cmd(r, "DATA", &[354]).await?;
    let mut msg = format!(
        "From: {}\r\nTo: {}\r\nSubject: {}\r\nDate: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n",
        clean_header(&c.from),
        clean_header(to),
        clean_header(subject),
        chrono::Utc::now().to_rfc2822()
    );
    for line in body.lines() {
        if line.starts_with('.') {
            msg.push('.');
        }
        msg.push_str(line);
        msg.push_str("\r\n");
    }
    msg.push_str(".\r\n");
    r.get_mut()
        .write_all(msg.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let (code, text) = reply(r).await?;
    if code != 250 {
        return Err(format!("the mail server answered {code}: {}", text.trim()));
    }
    let _ = cmd(r, "QUIT", &[221]).await;
    Ok(())
}

async fn smtp_send(c: &Smtp, to: &str, subject: &str, body: &str) -> Result<(), String> {
    if c.host.is_empty() || c.from.is_empty() {
        return Err("email is not set up".into());
    }
    let port = if c.port == 0 {
        if c.security == "tls" {
            465
        } else {
            587
        }
    } else {
        c.port
    };
    let tcp = tokio::net::TcpStream::connect((c.host.as_str(), port))
        .await
        .map_err(|e| format!("can't reach {}:{port}: {e}", c.host))?;
    let name = rustls::pki_types::ServerName::try_from(c.host.clone())
        .map_err(|_| "the host name is not valid".to_string())?;
    let ehlo = "EHLO tachyon";
    match c.security.as_str() {
        "tls" => {
            let tls = tls_connector()
                .connect(name, tcp)
                .await
                .map_err(|e| format!("TLS failed: {e}"))?;
            let mut r = Rd::new(tls);
            reply(&mut r).await?;
            cmd(&mut r, ehlo, &[250]).await?;
            session(&mut r, c, to, subject, body).await
        }
        "starttls" | "" => {
            let mut r = Rd::new(tcp);
            reply(&mut r).await?;
            cmd(&mut r, ehlo, &[250]).await?;
            cmd(&mut r, "STARTTLS", &[220]).await?;
            let tls = tls_connector()
                .connect(name, r.into_inner())
                .await
                .map_err(|e| format!("TLS failed: {e}"))?;
            let mut r = Rd::new(tls);
            cmd(&mut r, ehlo, &[250]).await?;
            session(&mut r, c, to, subject, body).await
        }
        _ => {
            let mut r = Rd::new(tcp);
            reply(&mut r).await?;
            cmd(&mut r, ehlo, &[250]).await?;
            session(&mut r, c, to, subject, body).await
        }
    }
}

// ---- delivery ----------------------------------------------------------------------------

/// Who manages requests (`requests = true`) or issues: admins and people with that permission.
pub async fn managers(pool: &PgPool, requests: bool) -> Result<Vec<i64>, ApiError> {
    let key = if requests {
        "manageRequests"
    } else {
        "manageIssues"
    };
    Ok(sqlx::query_scalar("SELECT id FROM users WHERE permissions->>'admin' = 'true' OR permissions #>> ARRAY['requests', $1] = 'true'").bind(key).fetch_all(pool).await?)
}

/// What a user asked for: `{ email, channels: {inApp, email}, types: {kind: bool} }`. Anything
/// missing is on.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    pub email: String,
    pub channels: BTreeMap<String, bool>,
    pub types: BTreeMap<String, bool>,
}

impl Prefs {
    pub fn wants(&self, channel: &str, kind: &str) -> bool {
        self.channels.get(channel).copied().unwrap_or(true)
            && self.types.get(kind).copied().unwrap_or(true)
    }
}

async fn prefs_of(pool: &PgPool, user: i64) -> Result<Prefs, ApiError> {
    let v: Option<Value> =
        sqlx::query_scalar("SELECT prefs FROM notification_prefs WHERE user_id = $1")
            .bind(user)
            .fetch_optional(pool)
            .await?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

/// Records the event for each recipient who wants it in the app; returns who got one.
pub async fn deliver_in_app(pool: &PgPool, ev: &Event) -> Result<Vec<i64>, ApiError> {
    let mut got = Vec::new();
    for &u in dedup(&ev.recipients)
        .iter()
        .filter(|u| Some(**u) != ev.actor)
    {
        if !prefs_of(pool, u).await?.wants("inApp", &ev.kind) {
            continue;
        }
        sqlx::query("INSERT INTO notifications (user_id, kind, title, body, link, image, data) SELECT $1, $2, $3, $4, $5, $6, $7 WHERE EXISTS (SELECT 1 FROM users WHERE id = $1)")
            .bind(u)
            .bind(&ev.kind)
            .bind(&ev.subject)
            .bind(&ev.message)
            .bind(&ev.link)
            .bind(&ev.image)
            .bind(json!(ev.vars))
            .execute(pool)
            .await?;
        got.push(u);
    }
    Ok(got)
}

fn dedup(v: &[i64]) -> Vec<i64> {
    let mut o: Vec<i64> = Vec::new();
    for x in v {
        if !o.contains(x) {
            o.push(*x);
        }
    }
    o
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_default()
}

fn wants_type(list: &[String], kind: &str) -> bool {
    if opt_in(kind) {
        return list.iter().any(|k| k == kind);
    }
    list.is_empty() || list.iter().any(|k| k == kind)
}

/// What a playback event looks like to a webhook's template: `{{play_title}}`, `{{play_state}}`,
/// `{{play_user}}` and so on.
fn play_event(kind: &str, session: &Value) -> Event {
    let text = |k: &str| match &session[k] {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    let mut vars = BTreeMap::new();
    for k in [
        "id",
        "state",
        "title",
        "displayTitle",
        "kind",
        "show",
        "season",
        "episode",
        "year",
        "user",
        "profile",
        "client",
        "positionMs",
        "durationMs",
        "reason",
    ] {
        vars.insert(format!("play_{k}"), text(k));
    }
    let body = json!({
        "event": kind,
        "at": chrono::Utc::now(),
        "session": session,
    });
    Event {
        kind: kind.into(),
        subject: text("displayTitle"),
        message: format!("{} on {}", label(kind), text("client")),
        vars,
        raw_body: Some(body.to_string()),
        ..Default::default()
    }
}

/// Sends a playback event to the webhook and Discord if the admin opted into that kind. Never
/// fails playback; nothing happens (and nothing is read but one setting) when they didn't.
pub async fn emit_play(pool: &PgPool, kind: &str, session: &Value) {
    let c = match config(pool).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("notifications: {}", e.message);
            return;
        }
    };
    let ev = play_event(kind, session);
    if c.webhook.enabled && wants_type(&c.webhook.types, kind) {
        if let Err(e) = send_webhook(&c, &ev).await {
            tracing::warn!("webhook notification failed: {e}");
        }
    }
    if c.discord.enabled && wants_type(&c.discord.types, kind) {
        if let Err(e) = send_discord(&c, &ev).await {
            tracing::warn!("Discord notification failed: {e}");
        }
    }
}

/// The Discord card: the admin-facing sentence (`channel_message`, which says who asked) when the
/// event has one, and who asked and what kind of thing it is as fields.
fn discord_embed(ev: &Event, color: u32) -> Value {
    let description = ev
        .vars
        .get("channel_message")
        .filter(|m| !m.is_empty())
        .unwrap_or(&ev.message);
    let mut embed = json!({ "title": ev.subject, "description": description, "color": color, "footer": { "text": label(&ev.kind) } });
    let mut fields = Vec::new();
    if let Some(w) = ev
        .vars
        .get("requestedBy_username")
        .filter(|w| !w.is_empty())
    {
        fields.push(json!({ "name": "Requested by", "value": w, "inline": true }));
    }
    if let Some(t) = ev.vars.get("media_type").filter(|t| !t.is_empty()) {
        fields.push(json!({ "name": "Type", "value": t, "inline": true }));
    }
    if !fields.is_empty() {
        embed["fields"] = json!(fields);
    }
    embed
}

pub async fn send_discord(c: &Config, ev: &Event) -> Result<(), String> {
    let color = match ev.kind.as_str() {
        "request_approved" | "request_available" | "issue_resolved" => 0x4ADE80,
        "request_searching" | "request_downloading" => 0xFFB84D,
        "request_declined" | "request_failed" | "issue_created" => 0xFF453A,
        _ => 0x8AA9FF,
    };
    let mut embed = discord_embed(ev, color);
    if let Some(l) = ev.abs_link(c).filter(|l| l.starts_with("http")) {
        embed["url"] = json!(l);
    }
    if let Some(i) = ev.image.as_ref().filter(|i| i.starts_with("http")) {
        embed["thumbnail"] = json!({ "url": i });
    }
    let name = if c.discord.username.is_empty() {
        "Tachyon"
    } else {
        &c.discord.username
    };
    post_json(
        &c.discord.url,
        None,
        json!({ "username": name, "embeds": [embed] }).to_string(),
    )
    .await
}

pub async fn send_webhook(c: &Config, ev: &Event) -> Result<(), String> {
    let tpl = if c.webhook.template.is_empty() {
        DEFAULT_TEMPLATE
    } else {
        &c.webhook.template
    };
    let body = match (&ev.raw_body, c.webhook.template.is_empty()) {
        (Some(b), true) => b.clone(),
        _ => render_template(tpl, &ev.vars_for_template(c)),
    };
    serde_json::from_str::<Value>(&body)
        .map_err(|e| format!("the template is not valid JSON: {e}"))?;
    let auth = Some(c.webhook.auth_header.as_str()).filter(|a| !a.is_empty());
    post_json(&c.webhook.url, auth, body).await
}

async fn post_json(url: &str, auth: Option<&str>, body: String) -> Result<(), String> {
    let mut req = http()
        .post(url)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body);
    if let Some(a) = auth {
        req = req.header(reqwest::header::AUTHORIZATION, a);
    }
    let res = req
        .send()
        .await
        .map_err(|e| format!("can't reach it: {}", e.without_url()))?;
    if !res.status().is_success() {
        return Err(format!("it answered {}", res.status()));
    }
    Ok(())
}

fn email_body(c: &Config, ev: &Event) -> String {
    let mut b = format!("{}\n\n{}\n", ev.subject, ev.message);
    if let Some(l) = ev.abs_link(c).filter(|l| l.starts_with("http")) {
        b.push_str(&format!("\n{l}\n"));
    }
    b
}

/// Email, Discord and the webhook. Failures are logged and don't stop the others.
pub async fn deliver_external(
    pool: &PgPool,
    ev: &Event,
    mailer: Option<&dyn Mailer>,
) -> Result<(), ApiError> {
    let c = config(pool).await?;
    if c.smtp.enabled {
        let default: &dyn Mailer = &c.smtp;
        let m = mailer.unwrap_or(default);
        for &u in dedup(&ev.recipients)
            .iter()
            .filter(|u| Some(**u) != ev.actor)
        {
            let p = prefs_of(pool, u).await?;
            if p.email.is_empty() || !p.wants("email", &ev.kind) {
                continue;
            }
            if let Err(e) = m.send(&p.email, &ev.subject, &email_body(&c, ev)).await {
                tracing::warn!("notification email failed: {e}");
            }
        }
    }
    if c.discord.enabled && wants_type(&c.discord.types, &ev.kind) {
        if let Err(e) = send_discord(&c, ev).await {
            tracing::warn!("Discord notification failed: {e}");
        }
    }
    if c.webhook.enabled && wants_type(&c.webhook.types, &ev.kind) {
        if let Err(e) = send_webhook(&c, ev).await {
            tracing::warn!("webhook notification failed: {e}");
        }
    }
    Ok(())
}

/// Records the in-app notifications now and sends the rest in the background.
pub async fn emit(pool: &PgPool, ev: Event) {
    if let Err(e) = deliver_in_app(pool, &ev).await {
        tracing::warn!("notifications: {}", e.message);
    }
    let pool = pool.clone();
    tokio::spawn(async move {
        if let Err(e) = deliver_external(&pool, &ev, None).await {
            tracing::warn!("notifications: {}", e.message);
        }
    });
}

// ---- routes ------------------------------------------------------------------------------

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/notifications", get(list))
        .route("/notifications/count", get(count))
        .route("/notifications/read-all", post(read_all))
        .route("/notifications/prefs", get(get_prefs).put(put_prefs))
        .route("/notifications/:id/read", post(read_one))
        .route("/notifications/:id", delete(remove))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/notifications/config", get(admin_config).put(admin_put))
        .route("/notifications/test", post(admin_test))
}

#[derive(Deserialize)]
struct ListQ {
    limit: Option<i64>,
    #[serde(rename = "unreadOnly")]
    unread_only: Option<bool>,
}

async fn list(
    State(state): State<ApiState>,
    a: Authed,
    Query(q): Query<ListQ>,
) -> Result<Json<Value>, ApiError> {
    type R = (
        i64,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Value,
        Option<chrono::DateTime<chrono::Utc>>,
        chrono::DateTime<chrono::Utc>,
    );
    let rows: Vec<R> = sqlx::query_as(
        "SELECT id, kind, title, body, link, image, data, read_at, created_at FROM notifications
         WHERE user_id = $1 AND ($2 = false OR read_at IS NULL) ORDER BY created_at DESC, id DESC LIMIT $3",
    )
    .bind(a.user)
    .bind(q.unread_only.unwrap_or(false))
    .bind(q.limit.unwrap_or(30).clamp(1, 100))
    .fetch_all(state.catalog.pool())
    .await?;
    let unread: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notifications WHERE user_id = $1 AND read_at IS NULL",
    )
    .bind(a.user)
    .fetch_one(state.catalog.pool())
    .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|r| json!({ "id": r.0.to_string(), "kind": r.1, "title": r.2, "body": r.3, "link": r.4, "image": r.5, "data": r.6, "read": r.7.is_some(), "createdAt": r.8 }))
        .collect();
    Ok(Json(json!({ "items": items, "unread": unread })))
}

async fn count(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let unread: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notifications WHERE user_id = $1 AND read_at IS NULL",
    )
    .bind(a.user)
    .fetch_one(state.catalog.pool())
    .await?;
    Ok(Json(json!({ "unread": unread })))
}

async fn read_all(
    State(state): State<ApiState>,
    a: Authed,
) -> Result<axum::http::StatusCode, ApiError> {
    sqlx::query("UPDATE notifications SET read_at = now() WHERE user_id = $1 AND read_at IS NULL")
        .bind(a.user)
        .execute(state.catalog.pool())
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

fn id_of(s: &str) -> Result<i64, ApiError> {
    s.parse()
        .map_err(|_| ApiError::not_found("no such notification"))
}

async fn read_one(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    let n = sqlx::query("UPDATE notifications SET read_at = COALESCE(read_at, now()) WHERE id = $1 AND user_id = $2").bind(id_of(&id)?).bind(a.user).execute(state.catalog.pool()).await?;
    if n.rows_affected() == 0 {
        return Err(ApiError::not_found("no such notification"));
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

async fn remove(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    let n = sqlx::query("DELETE FROM notifications WHERE id = $1 AND user_id = $2")
        .bind(id_of(&id)?)
        .bind(a.user)
        .execute(state.catalog.pool())
        .await?;
    if n.rows_affected() == 0 {
        return Err(ApiError::not_found("no such notification"));
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

async fn prefs_json(pool: &PgPool, user: i64) -> Result<Value, ApiError> {
    let p = prefs_of(pool, user).await?;
    let perms = crate::reqperm::perms_of(pool, user).await?;
    let c = config(pool).await?;
    let kinds: Vec<Value> = KINDS
        .iter()
        .filter(|k| match k.0 {
            "request_pending" => perms.manage_requests,
            "issue_created" => perms.manage_issues,
            _ => true,
        })
        .map(|k| json!({ "kind": k.0, "label": k.1, "audience": k.2, "enabled": p.types.get(k.0).copied().unwrap_or(true) }))
        .collect();
    Ok(json!({
        "email": p.email, "emailAvailable": c.smtp.enabled,
        "channels": { "inApp": p.channels.get("inApp").copied().unwrap_or(true), "email": p.channels.get("email").copied().unwrap_or(true) },
        "kinds": kinds,
    }))
}

async fn get_prefs(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    Ok(Json(prefs_json(state.catalog.pool(), a.user).await?))
}

/// `{ email?, channels?: {inApp, email}, types?: {kind: bool} }`
async fn put_prefs(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let mut p = prefs_of(pool, a.user).await?;
    if let Some(e) = text(&b, "email")? {
        if !e.is_empty() && (!e.contains('@') || e.contains(char::is_whitespace) || e.len() > 200) {
            return Err(ApiError::bad_request(
                "that doesn't look like an email address",
            ));
        }
        p.email = e;
    }
    if let Some(o) = b.get("channels").and_then(Value::as_object) {
        for (k, v) in o {
            if !matches!(k.as_str(), "inApp" | "email") {
                return Err(ApiError::bad_request("unknown channel"));
            }
            p.channels.insert(
                k.clone(),
                v.as_bool()
                    .ok_or_else(|| ApiError::bad_request("channels are true or false"))?,
            );
        }
    }
    if let Some(o) = b.get("types").and_then(Value::as_object) {
        for (k, v) in o {
            if !known_kind(k) {
                return Err(ApiError::bad_request("unknown notification type"));
            }
            p.types.insert(
                k.clone(),
                v.as_bool()
                    .ok_or_else(|| ApiError::bad_request("types are true or false"))?,
            );
        }
    }
    sqlx::query("INSERT INTO notification_prefs (user_id, prefs) VALUES ($1, $2) ON CONFLICT (user_id) DO UPDATE SET prefs = $2").bind(a.user).bind(json!(p)).execute(pool).await?;
    Ok(Json(prefs_json(pool, a.user).await?))
}

async fn admin_config(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(public(&config(state.catalog.pool()).await?)))
}

async fn admin_put(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let c = merged(&config(pool).await?, &b)?;
    sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now()) ON CONFLICT (key) DO UPDATE SET value = $2, updated_at = now()")
        .bind(KEY)
        .bind(serde_json::to_value(&c).unwrap_or_default())
        .execute(pool)
        .await?;
    Ok(Json(public(&c)))
}

/// `{ channel: "email"|"discord"|"webhook", to? }` plus any unsaved settings; sends a test.
async fn admin_test(
    State(state): State<ApiState>,
    a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let c = merged(&config(pool).await?, &b)?;
    let mut ev = sample_event();
    ev.subject = "Test notification".into();
    ev.message = "If you can read this, notifications from Tachyon are working.".into();
    let r = match b.get("channel").and_then(Value::as_str) {
        Some("email") => {
            let to = match text(&b, "to")?.filter(|t| !t.is_empty()) {
                Some(t) => t,
                None => prefs_of(pool, a.0.user).await?.email,
            };
            if to.is_empty() {
                return Err(ApiError::bad_request(
                    "enter an address to send the test to",
                ));
            }
            c.smtp.send(&to, &ev.subject, &email_body(&c, &ev)).await
        }
        Some("discord") if !c.discord.url.is_empty() => send_discord(&c, &ev).await,
        Some("webhook") if !c.webhook.url.is_empty() => send_webhook(&c, &ev).await,
        Some("discord" | "webhook") => Err("add the URL first".into()),
        _ => {
            return Err(ApiError::bad_request(
                "channel must be email, discord or webhook",
            ))
        }
    };
    Ok(Json(match r {
        Ok(()) => json!({ "ok": true }),
        Err(e) => json!({ "ok": false, "error": e }),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_escape_values_and_keep_keys() {
        let mut v = BTreeMap::new();
        v.insert("subject".to_string(), "Say \"hi\"\nnow".to_string());
        let out = render_template(
            r#"{"s": "{{subject}}", "{{media}}": {"x": "{{missing}}"}}"#,
            &v,
        );
        let j: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(j["s"], "Say \"hi\"\nnow");
        assert_eq!(j["media"]["x"], "");
    }

    #[test]
    fn the_default_template_is_valid_json_when_filled() {
        let c = Config::default();
        let out = render_template(DEFAULT_TEMPLATE, &sample_event().vars_for_template(&c));
        let j: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(j["notification_type"], "REQUEST_APPROVED");
        assert_eq!(j["media"]["tmdbId"], "438631");
    }

    #[test]
    fn config_merge_validates_and_keeps_secrets() {
        let c = merged(&Config::default(), &json!({"smtp": {"enabled": true, "host": "mail", "from": "t@x.io", "password": "pw", "security": "none"}, "discord": {"url": "https://d/x", "types": ["request_failed"]}})).unwrap();
        let c = merged(&c, &json!({"smtp": {"host": "mail2"}})).unwrap();
        assert_eq!(
            (c.smtp.host.as_str(), c.smtp.password.as_str()),
            ("mail2", "pw")
        );
        assert!(!public(&c).to_string().contains("\"pw\""));
        assert!(!public(&c).to_string().contains("https://d/x"));
        assert!(merged(&c, &json!({"smtp": {"security": "ssl"}})).is_err());
        assert!(merged(&c, &json!({"webhook": {"template": "{ nope {{subject}}"}})).is_err());
        assert!(merged(&c, &json!({"discord": {"types": ["bogus"]}})).is_err());
        assert!(merged(&Config::default(), &json!({"webhook": {"enabled": true}})).is_err());
    }

    #[test]
    fn prefs_default_to_on() {
        let mut p = Prefs::default();
        assert!(p.wants("email", "request_approved"));
        p.types.insert("request_approved".into(), false);
        p.channels.insert("email".into(), false);
        assert!(
            !p.wants("inApp", "request_approved")
                && !p.wants("email", "request_declined")
                && p.wants("inApp", "request_declined")
        );
    }

    #[test]
    fn playback_events_are_off_unless_listed() {
        let none: Vec<String> = vec![];
        assert!(
            wants_type(&none, "request_approved"),
            "empty list: every request event"
        );
        assert!(!wants_type(&none, "play.start"), "but never playback");
        let some = vec!["request_approved".to_string()];
        assert!(!wants_type(&some, "play.stop"));
        let on = vec!["play.stop".to_string()];
        assert!(wants_type(&on, "play.stop") && !wants_type(&on, "play.start"));
        // the admin can list them, and the panel is told about them
        let c = merged(
            &Config::default(),
            &json!({"webhook": {"url": "https://h/x", "enabled": true, "types": ["play.pause"]}}),
        )
        .unwrap();
        assert_eq!(c.webhook.types, vec!["play.pause"]);
        assert!(public(&c).to_string().contains("play.start"));
    }

    #[test]
    fn playback_webhook_body_carries_the_session() {
        let s = json!({"id": "s1", "state": "paused", "title": "Pilot", "displayTitle": "The Office · S01E01 · Pilot", "client": "Tachyon Web", "positionMs": 5});
        let ev = play_event("play.pause", &s);
        assert_eq!(ev.vars["play_state"], "paused");
        assert_eq!(ev.vars["play_positionMs"], "5");
        assert_eq!(ev.vars["play_show"], "");
        let body: Value = serde_json::from_str(ev.raw_body.as_ref().unwrap()).unwrap();
        assert_eq!(body["event"], "play.pause");
        assert_eq!(body["session"]["title"], "Pilot");
        let out = render_template(r#"{"s":"{{play_state}}","t":"{{play_title}}"}"#, &ev.vars);
        assert_eq!(out, r#"{"s":"paused","t":"Pilot"}"#);
    }

    #[test]
    fn request_steps_are_opt_in_and_the_card_names_who_asked() {
        let none: Vec<String> = vec![];
        assert!(!wants_type(&none, "request_searching"));
        assert!(!wants_type(&none, "request_downloading"));
        let on = vec!["request_downloading".to_string()];
        assert!(wants_type(&on, "request_downloading") && !wants_type(&on, "request_searching"));
        assert!(known_kind("request_searching") && !known_kind("request_bogus"));
        let c = merged(
            &Config::default(),
            &json!({"discord": {"url": "https://d/x", "enabled": true, "types": ["request_searching"]}}),
        )
        .unwrap();
        assert!(public(&c).to_string().contains("request_downloading"));
        let mut ev = sample_event();
        ev.vars
            .insert("channel_message".into(), "Ann asked for Dune.".into());
        let e = discord_embed(&ev, 1);
        assert_eq!(e["description"], "Ann asked for Dune.");
        assert_eq!(e["fields"][0]["name"], "Requested by");
        assert_eq!(e["fields"][0]["value"], "joe");
        assert_eq!(
            label("request_searching"),
            "A request is being searched for"
        );
    }
}
