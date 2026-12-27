//! The little of Discord's REST API that update polls need: post a poll (through a webhook, or
//! as a bot), read how people voted, close it, edit the message, and for the admin panel list the
//! bot's servers and channels and check what the bot is allowed to do.
//!
//! The bot token and the webhook address are secrets: they only ever go in a header or in the
//! request address, and an error never carries either (`reqwest::Error::without_url`, and
//! Discord's own error message, which never contains them).

use std::time::Duration;

use serde_json::{json, Value};

pub const DEFAULT_BASE: &str = "https://discord.com/api/v10";

/// Where a poll is posted and read from.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A bot in a channel: can close the poll and read who voted.
    Bot { token: String, channel: String },
    /// A webhook address (`https://discord.com/api/webhooks/<id>/<token>`): can post and edit, and
    /// read the vote counts through the message it posted.
    Webhook { url: String },
}

impl Target {
    pub fn is_bot(&self) -> bool {
        matches!(self, Target::Bot { .. })
    }
}

/// A poll that was posted.
#[derive(Debug, Clone, PartialEq)]
pub struct Posted {
    pub message_id: String,
}

/// How the votes stand: per answer (1-based, in the order posted) the number of votes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counts {
    pub answers: Vec<(u32, u32)>,
    pub finalized: bool,
    /// False when Discord's answer had no poll results at all (counts could not be read).
    pub readable: bool,
}

#[derive(Clone)]
pub struct Client {
    base: String,
    http: reqwest::Client,
}

impl Default for Client {
    fn default() -> Self {
        Self::new(DEFAULT_BASE)
    }
}

async fn read_json(res: reqwest::Response) -> Result<Value, String> {
    let b = res.bytes().await.map_err(err_of)?;
    serde_json::from_slice(&b).map_err(|_| "Discord's answer was not what was expected".to_owned())
}

fn err_of(e: reqwest::Error) -> String {
    format!("can't reach Discord: {}", e.without_url())
}

/// "Discord answered 403: Missing Permissions": its own words say what is wrong.
async fn bad_status(res: reqwest::Response) -> String {
    let status = res.status();
    let said = read_json(res)
        .await
        .ok()
        .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_owned));
    match said {
        Some(m) => format!("Discord answered {}: {m}", status.as_u16()),
        None => format!("Discord answered {}", status.as_u16()),
    }
}

impl Client {
    pub fn new(base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .user_agent("Tachyon (update poll)")
                .build()
                .unwrap_or_default(),
        }
    }

    /// The address of a message or the channel's messages, and the header that signs the call.
    fn req(
        &self,
        t: &Target,
        method: reqwest::Method,
        rest: &str,
        query: &str,
    ) -> reqwest::RequestBuilder {
        match t {
            Target::Bot { token, channel } => {
                let u = format!("{}/channels/{channel}{rest}", self.base);
                self.http
                    .request(method, u)
                    .header("Authorization", format!("Bot {token}"))
            }
            Target::Webhook { url } => {
                // a webhook posts to its own address; its messages are under /messages/<id>
                let rest = if rest == "/messages" { "" } else { rest };
                let u = format!("{}{rest}{query}", url.trim_end_matches('/'));
                self.http.request(method, u)
            }
        }
    }

    /// Posts a message with a one-choice-only poll that Discord closes after `hours`.
    pub async fn post_poll(
        &self,
        t: &Target,
        content: &str,
        question: &str,
        answers: &[String],
        hours: u32,
    ) -> Result<Posted, String> {
        let poll = json!({
            "question": { "text": question },
            "answers": answers.iter().map(|a| json!({ "poll_media": { "text": a } })).collect::<Vec<_>>(),
            "duration": hours,
            "allow_multiselect": false,
        });
        let mut body =
            json!({ "content": content, "poll": poll, "allowed_mentions": { "parse": [] } });
        if let Target::Webhook { .. } = t {
            body["username"] = json!("Tachyon");
        }
        let res = self
            .req(t, reqwest::Method::POST, "/messages", "?wait=true")
            .body(body.to_string())
            .header("Content-Type", "application/json")
            .send()
            .await
            .map_err(err_of)?;
        if !res.status().is_success() {
            return Err(bad_status(res).await);
        }
        let v: Value = read_json(res).await?;
        let id = v
            .get("id")
            .and_then(Value::as_str)
            .ok_or("Discord did not say which message it posted")?;
        Ok(Posted {
            message_id: id.to_owned(),
        })
    }

    /// A plain message (an urgent update).
    pub async fn post_text(&self, t: &Target, content: &str) -> Result<Posted, String> {
        let mut body = json!({ "content": content, "allowed_mentions": { "parse": [] } });
        if let Target::Webhook { .. } = t {
            body["username"] = json!("Tachyon");
        }
        let res = self
            .req(t, reqwest::Method::POST, "/messages", "?wait=true")
            .body(body.to_string())
            .header("Content-Type", "application/json")
            .send()
            .await
            .map_err(err_of)?;
        if !res.status().is_success() {
            return Err(bad_status(res).await);
        }
        let v: Value = read_json(res).await?;
        Ok(Posted {
            message_id: v.get("id").and_then(Value::as_str).unwrap_or("").to_owned(),
        })
    }

    pub async fn edit_message(&self, t: &Target, id: &str, content: &str) -> Result<(), String> {
        let res = self
            .req(t, reqwest::Method::PATCH, &format!("/messages/{id}"), "")
            .header("Content-Type", "application/json")
            .body(json!({ "content": content, "allowed_mentions": { "parse": [] } }).to_string())
            .send()
            .await
            .map_err(err_of)?;
        if res.status().is_success() {
            Ok(())
        } else {
            Err(bad_status(res).await)
        }
    }

    /// The vote counts, from the message itself (`poll.results.answer_counts`).
    pub async fn counts(&self, t: &Target, id: &str) -> Result<Counts, String> {
        let res = self
            .req(t, reqwest::Method::GET, &format!("/messages/{id}"), "")
            .send()
            .await
            .map_err(err_of)?;
        if !res.status().is_success() {
            return Err(bad_status(res).await);
        }
        let v: Value = read_json(res).await?;
        Ok(counts_of(&v))
    }

    /// Who voted for an answer (bot only: Discord does not share this with a webhook).
    pub async fn voters(&self, t: &Target, id: &str, answer: u32) -> Result<Vec<String>, String> {
        if !t.is_bot() {
            return Err("a webhook cannot see who voted".into());
        }
        let res = self
            .req(
                t,
                reqwest::Method::GET,
                &format!("/polls/{id}/answers/{answer}"),
                "",
            )
            .query(&[("limit", "100")])
            .send()
            .await
            .map_err(err_of)?;
        if !res.status().is_success() {
            return Err(bad_status(res).await);
        }
        let v: Value = read_json(res).await?;
        Ok(v.get("users")
            .and_then(Value::as_array)
            .map(|u| {
                u.iter()
                    .filter_map(|u| u.get("id").and_then(Value::as_str).map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Closes the poll now (only the bot that posted it can).
    pub async fn expire(&self, t: &Target, id: &str) -> Result<(), String> {
        if !t.is_bot() {
            return Err("only the bot that posted a poll can close it".into());
        }
        let res = self
            .req(t, reqwest::Method::POST, &format!("/polls/{id}/expire"), "")
            .send()
            .await
            .map_err(err_of)?;
        if res.status().is_success() {
            Ok(())
        } else {
            Err(bad_status(res).await)
        }
    }

    // ---- the admin panel: pick a server and a channel, and test the bot ---------------------

    fn bot_get(&self, token: &str, path: &str) -> reqwest::RequestBuilder {
        self.http
            .get(format!("{}{path}", self.base))
            .header("Authorization", format!("Bot {token}"))
    }

    async fn bot_json(&self, token: &str, path: &str) -> Result<Value, String> {
        let res = self.bot_get(token, path).send().await.map_err(err_of)?;
        if res.status().as_u16() == 401 {
            return Err("Discord does not accept this bot token".into());
        }
        if !res.status().is_success() {
            return Err(bad_status(res).await);
        }
        read_json(res).await
    }

    /// The bot's own account: `(id, name)`.
    pub async fn me(&self, token: &str) -> Result<(String, String), String> {
        let v = self.bot_json(token, "/users/@me").await?;
        Ok((s(&v, "id"), s(&v, "username")))
    }

    /// The servers the bot is in: `(id, name)`.
    pub async fn guilds(&self, token: &str) -> Result<Vec<(String, String)>, String> {
        let v = self.bot_json(token, "/users/@me/guilds").await?;
        Ok(v.as_array()
            .map(|a| a.iter().map(|g| (s(g, "id"), s(g, "name"))).collect())
            .unwrap_or_default())
    }

    /// The text channels of a server: `(id, name)`.
    pub async fn channels(
        &self,
        token: &str,
        guild: &str,
    ) -> Result<Vec<(String, String)>, String> {
        let v = self
            .bot_json(token, &format!("/guilds/{guild}/channels"))
            .await?;
        let mut out: Vec<(i64, String, String)> = v
            .as_array()
            .map(|a| {
                a.iter()
                    // 0 = text, 5 = announcements
                    .filter(|c| matches!(c.get("type").and_then(Value::as_i64), Some(0 | 5)))
                    .map(|c| {
                        (
                            c.get("position").and_then(Value::as_i64).unwrap_or(0),
                            s(c, "id"),
                            s(c, "name"),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by_key(|c| c.0);
        Ok(out.into_iter().map(|(_, i, n)| (i, n)).collect())
    }

    /// What the bot may do in the channel, as the names of the permissions it still needs.
    pub async fn missing_permissions(
        &self,
        token: &str,
        guild: &str,
        channel: &str,
    ) -> Result<Vec<&'static str>, String> {
        let (me, _) = self.me(token).await?;
        let chan = self
            .bot_json(token, &format!("/channels/{channel}"))
            .await?;
        if chan.get("guild_id").and_then(Value::as_str) != Some(guild) {
            return Err("that channel is not in the chosen server".into());
        }
        let member = self
            .bot_json(token, &format!("/guilds/{guild}/members/{me}"))
            .await?;
        let roles = self
            .bot_json(token, &format!("/guilds/{guild}/roles"))
            .await?;
        let g = self.bot_json(token, &format!("/guilds/{guild}")).await?;
        let p = effective_permissions(&me, &s(&g, "owner_id"), guild, &member, &roles, &chan);
        Ok(missing(p))
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_owned()
}

/// Reads `poll.results.answer_counts` out of a message.
pub fn counts_of(msg: &Value) -> Counts {
    let results = msg.pointer("/poll/results");
    let Some(r) = results else {
        return Counts::default();
    };
    Counts {
        answers: r
            .get("answer_counts")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|c| {
                        Some((
                            c.get("id")?.as_u64()? as u32,
                            c.get("count").and_then(Value::as_u64).unwrap_or(0) as u32,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        finalized: r
            .get("is_finalized")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        readable: true,
    }
}

// ---- permissions ------------------------------------------------------------------------

pub const VIEW_CHANNEL: u64 = 1 << 10;
pub const SEND_MESSAGES: u64 = 1 << 11;
pub const READ_MESSAGE_HISTORY: u64 = 1 << 16;
pub const ADMINISTRATOR: u64 = 1 << 3;
pub const SEND_POLLS: u64 = 1 << 49;

/// What a poll needs, with what to tell the admin when it is missing.
const NEEDED: [(u64, &str); 4] = [
    (VIEW_CHANNEL, "View Channel"),
    (SEND_MESSAGES, "Send Messages"),
    (READ_MESSAGE_HISTORY, "Read Message History"),
    (SEND_POLLS, "Create Polls"),
];

pub fn missing(perms: u64) -> Vec<&'static str> {
    if perms & ADMINISTRATOR != 0 {
        return vec![];
    }
    NEEDED
        .iter()
        .filter(|(bit, _)| perms & bit == 0)
        .map(|(_, n)| *n)
        .collect()
}

fn bits(v: &Value, k: &str) -> u64 {
    // Discord sends permission bit sets as decimal strings
    v.get(k)
        .and_then(|p| {
            p.as_str()
                .and_then(|s| s.parse().ok())
                .or_else(|| p.as_u64())
        })
        .unwrap_or(0)
}

/// The bot's permissions in a channel (Discord's documented order: server owner and administrator
/// first, then the @everyone and role permissions, then the channel's overwrites for @everyone, for
/// roles and for the member).
pub fn effective_permissions(
    me: &str,
    owner: &str,
    guild: &str,
    member: &Value,
    roles: &Value,
    channel: &Value,
) -> u64 {
    if me == owner {
        return u64::MAX;
    }
    let my_roles: Vec<&str> = member
        .get("roles")
        .and_then(Value::as_array)
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut p = 0u64;
    for r in roles.as_array().into_iter().flatten() {
        let id = r.get("id").and_then(Value::as_str).unwrap_or("");
        if id == guild || my_roles.contains(&id) {
            p |= bits(r, "permissions");
        }
    }
    if p & ADMINISTRATOR != 0 {
        return u64::MAX;
    }
    let ow: Vec<&Value> = channel
        .get("permission_overwrites")
        .and_then(Value::as_array)
        .map(|o| o.iter().collect())
        .unwrap_or_default();
    let find = |id: &str| {
        ow.iter()
            .find(|o| o.get("id").and_then(Value::as_str) == Some(id))
    };
    if let Some(o) = find(guild) {
        p = (p & !bits(o, "deny")) | bits(o, "allow");
    }
    let (mut allow, mut deny) = (0u64, 0u64);
    for r in &my_roles {
        if let Some(o) = find(r) {
            allow |= bits(o, "allow");
            deny |= bits(o, "deny");
        }
    }
    p = (p & !deny) | allow;
    if let Some(o) = find(me) {
        p = (p & !bits(o, "deny")) | bits(o, "allow");
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_come_out_of_the_message() {
        let m = json!({ "poll": { "results": { "is_finalized": false, "answer_counts": [
            { "id": 1, "count": 2, "me_voted": false }, { "id": 3, "count": 5, "me_voted": false } ] } } });
        let c = counts_of(&m);
        assert!(c.readable && !c.finalized);
        assert_eq!(c.answers, vec![(1, 2), (3, 5)]);
        // a message without results: not readable (as opposed to "nobody voted")
        assert!(!counts_of(&json!({ "poll": {} })).readable);
    }

    #[test]
    fn the_bot_needs_to_see_write_read_and_make_polls() {
        let roles = json!([
            { "id": "G", "permissions": (VIEW_CHANNEL | SEND_MESSAGES).to_string() },
            { "id": "R1", "permissions": SEND_POLLS.to_string() },
        ]);
        let member = json!({ "roles": ["R1"] });
        let chan = json!({ "permission_overwrites": [] });
        let p = effective_permissions("me", "owner", "G", &member, &roles, &chan);
        assert_eq!(missing(p), vec!["Read Message History"]);
        // the channel hides it from @everyone, but the bot's role is let back in
        let chan = json!({ "permission_overwrites": [
            { "id": "G", "type": 0, "allow": "0", "deny": VIEW_CHANNEL.to_string() },
            { "id": "R1", "type": 0, "allow": (VIEW_CHANNEL | READ_MESSAGE_HISTORY).to_string(), "deny": "0" },
        ] });
        let p = effective_permissions("me", "owner", "G", &member, &roles, &chan);
        assert!(missing(p).is_empty());
        // denied for the member itself
        let chan = json!({ "permission_overwrites": [
            { "id": "me", "type": 1, "allow": "0", "deny": SEND_POLLS.to_string() } ] });
        let p = effective_permissions("me", "owner", "G", &member, &roles, &chan);
        assert_eq!(missing(p), vec!["Read Message History", "Create Polls"]);
        // an administrator, or the owner, has everything
        let admin = json!([{ "id": "G", "permissions": ADMINISTRATOR.to_string() }]);
        let p = effective_permissions("me", "owner", "G", &json!({}), &admin, &chan);
        assert!(missing(p).is_empty());
        assert!(missing(effective_permissions(
            "me",
            "me",
            "G",
            &json!({}),
            &json!([]),
            &chan
        ))
        .is_empty());
    }
}
