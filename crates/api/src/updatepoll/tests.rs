use super::*;
use std::sync::{Arc, Mutex};

use axum::extract::Path as P;
use axum::http::HeaderMap;

const T0: i64 = 1_800_000_000;
const H: i64 = 3600;

fn opts(base: i64, staged: i64) -> Vec<Opt> {
    times(base, staged, chrono_tz::Australia::Sydney)
}

fn counts(v: &[(&str, u32)]) -> BTreeMap<String, u32> {
    v.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect()
}

// ---- the pure decisions ---------------------------------------------------------------------

#[test]
fn tonight_at_3am_is_in_the_chosen_time_zone_not_the_servers() {
    let tz = chrono_tz::Australia::Sydney;
    // 2027-01-15 12:00 UTC is 23:00 in Sydney (UTC+11 in summer): 3 am is four hours away
    let base = Utc
        .with_ymd_and_hms(2027, 1, 15, 12, 0, 0)
        .unwrap()
        .timestamp();
    assert_eq!(next_3am(base, tz), base + 4 * H);
    // at 1 am Sydney (14:00 UTC) it is the same night
    let base = Utc
        .with_ymd_and_hms(2027, 1, 15, 14, 0, 0)
        .unwrap()
        .timestamp();
    assert_eq!(next_3am(base, tz), base + 2 * H);
    // exactly 3 am: the next one is tomorrow's
    let base = Utc
        .with_ymd_and_hms(2027, 1, 15, 16, 0, 0)
        .unwrap()
        .timestamp();
    assert_eq!(next_3am(base, tz), base + 24 * H);
    // winter in Sydney is UTC+10
    let base = Utc
        .with_ymd_and_hms(2027, 7, 15, 12, 0, 0)
        .unwrap()
        .timestamp();
    assert_eq!(next_3am(base, tz), base + 5 * H);
}

#[test]
fn the_choices_never_pass_24_hours_after_staging() {
    let o = opts(T0, T0);
    let at = |id: &str| o.iter().find(|x| x.id == id).unwrap().at;
    assert_eq!(at("now"), T0);
    assert_eq!(at("1h"), T0 + H);
    assert_eq!(at("3h"), T0 + 3 * H);
    assert_eq!(at("tomorrow"), T0 + 24 * H);
    assert!(at("night") > T0 && at("night") <= T0 + 24 * H);
    // decided 22 hours after staging: "in 3 hours" and "tomorrow" are both held to the limit
    let o = opts(T0 + 22 * H, T0);
    let at = |id: &str| o.iter().find(|x| x.id == id).unwrap().at;
    assert_eq!(at("3h"), T0 + 24 * H);
    assert_eq!(at("1h"), T0 + 23 * H);
    // past the limit already: now
    let o = opts(T0 + 30 * H, T0);
    assert!(o.iter().all(|x| x.at == T0 + 30 * H));
}

#[test]
fn most_votes_win_a_tie_goes_to_the_later_time_and_no_votes_is_three_hours() {
    let o = opts(T0, T0);
    assert_eq!(decide(&counts(&[("now", 3), ("1h", 2)]), &o).id, "now");
    assert_eq!(
        decide(&counts(&[("now", 1), ("tomorrow", 4), ("3h", 3)]), &o).id,
        "tomorrow"
    );
    // tie: the later one
    assert_eq!(decide(&counts(&[("now", 2), ("1h", 2)]), &o).id, "1h");
    assert_eq!(
        decide(&counts(&[("1h", 2), ("tomorrow", 2), ("now", 2)]), &o).id,
        "tomorrow"
    );
    // "tonight at 3 am" is later than "in 1 hour" at 6 pm but earlier than "in 3 hours" at 2 am
    let evening = Utc
        .with_ymd_and_hms(2027, 1, 15, 7, 0, 0)
        .unwrap()
        .timestamp(); // 18:00 Sydney
    let o = opts(evening, evening);
    assert_eq!(decide(&counts(&[("1h", 1), ("night", 1)]), &o).id, "night");
    let late = Utc
        .with_ymd_and_hms(2027, 1, 15, 15, 0, 0)
        .unwrap()
        .timestamp(); // 02:00 Sydney
    let o = opts(late, late);
    assert_eq!(decide(&counts(&[("3h", 1), ("night", 1)]), &o).id, "3h");
    // no votes
    assert_eq!(decide(&counts(&[]), &opts(T0, T0)).id, "3h");
}

fn poll_with(app: &[(i64, &str)], discord: &[(&str, &str)], hook: &[(&str, u32)]) -> Poll {
    Poll {
        app_votes: app.iter().map(|(u, c)| (*u, (*c).to_owned())).collect(),
        discord_votes: discord
            .iter()
            .map(|(d, c)| ((*d).to_owned(), (*c).to_owned()))
            .collect(),
        discord_counts: counts(hook),
        ..Poll::default()
    }
}

#[test]
fn votes_from_the_app_and_from_discord_count_together_once_per_person() {
    let links: BTreeMap<String, i64> = [("d1".to_owned(), 1), ("d2".to_owned(), 2)].into();
    let p = poll_with(
        &[(1, "now"), (3, "1h")],
        &[("d1", "tomorrow"), ("d2", "1h"), ("d9", "1h")],
        &[],
    );
    let t = tally(&p, &links);
    // user 1 voted in the app and on Discord: the app's vote stands
    assert_eq!(t.counts, counts(&[("now", 1), ("1h", 3)]));
    assert_eq!(t.voted, [1, 2, 3].into());
    assert_eq!(t.unmatched, 1);
    // a webhook only says how many
    let t = tally(&poll_with(&[(1, "now")], &[], &[("3h", 2)]), &links);
    assert_eq!(t.counts, counts(&[("now", 1), ("3h", 2)]));
    assert_eq!(t.unmatched, 2);
}

#[test]
fn everyone_who_is_watching_has_voted() {
    let links = BTreeMap::new();
    // 3 watching, 2 voted in the app: not yet; the third stops: now they have
    let p = poll_with(&[(1, "now"), (2, "now")], &[], &[]);
    let t = tally(&p, &links);
    assert!(!everyone_voted(&[Some(1), Some(2), Some(3)], &t, true));
    assert!(everyone_voted(&[Some(1), Some(2)], &t, true));
    // nobody watching: nothing to wait for, so no early close
    assert!(!everyone_voted(&[], &t, true));
    // two streams of one account count as one person
    assert!(everyone_voted(&[Some(1), Some(1), Some(2)], &t, true));
    // a stream nobody knows the owner of needs a vote of its own
    assert!(!everyone_voted(&[Some(1), Some(2), None], &t, true));
    // webhook counts: 3 watching, 1 voted in the app and 2 on Discord = everyone, if the rough
    // rule is on
    let p = poll_with(&[(1, "now")], &[], &[("1h", 2)]);
    let t = tally(&p, &links);
    assert!(everyone_voted(&[Some(1), Some(2), Some(3)], &t, true));
    assert!(!everyone_voted(&[Some(1), Some(2), Some(3)], &t, false));
    assert!(!everyone_voted(
        &[Some(1), Some(2), Some(3), Some(4)],
        &t,
        true
    ));
}

fn staged(commit: &str, at: i64) -> Staged {
    Staged {
        commit: commit.into(),
        staged_at: at,
        changes: vec!["Fix the thing".into(), "Add the other thing".into()],
        urgent: false,
    }
}

fn inputs<'a>(
    now: i64,
    s: Option<&'a Staged>,
    w: &'a [Option<i64>],
    l: &'a BTreeMap<String, i64>,
    cfg: &'a Config,
) -> Inputs<'a> {
    Inputs {
        now,
        running: "aaa111",
        staged: s,
        watchers: w,
        links: l,
        cfg,
    }
}

#[test]
fn a_waiting_build_gets_a_poll_only_when_someone_is_watching() {
    let (l, cfg) = (BTreeMap::new(), Config::default());
    let s = staged("bbb222", T0);
    let mut poll = None;
    assert!(advance(&mut poll, &inputs(T0, Some(&s), &[], &l, &cfg)).is_empty());
    assert!(poll.is_none(), "idle: it goes in by itself");
    let fx = advance(&mut poll, &inputs(T0 + 60, Some(&s), &[Some(1)], &l, &cfg));
    assert_eq!(fx, vec![Effect::PostPoll]);
    let p = poll.as_ref().unwrap();
    assert_eq!(
        (p.created_at, p.closes_at, p.deadline),
        (T0 + 60, T0 + 60 + H, T0 + 24 * H)
    );
    // polls turned off: nothing, as before
    let off = Config {
        enabled: false,
        ..Config::default()
    };
    let mut none = None;
    assert!(advance(&mut none, &inputs(T0, Some(&s), &[Some(1)], &l, &off)).is_empty());
    assert!(none.is_none());
}

#[test]
fn the_vote_closes_after_an_hour_or_when_everyone_has_voted() {
    let (l, cfg) = (BTreeMap::new(), Config::default());
    let s = staged("bbb222", T0);
    let mut poll = None;
    advance(
        &mut poll,
        &inputs(T0, Some(&s), &[Some(1), Some(2)], &l, &cfg),
    );
    vote(&mut poll, 1, "1h", T0 + 10).unwrap();
    let fx = advance(
        &mut poll,
        &inputs(T0 + 20, Some(&s), &[Some(1), Some(2)], &l, &cfg),
    );
    assert_eq!(fx, vec![Effect::DeployAt(None)], "still open");
    vote(&mut poll, 2, "now", T0 + 30).unwrap();
    // 1 for "1h", 1 for "now": a tie goes to the later one
    let fx = advance(
        &mut poll,
        &inputs(T0 + 40, Some(&s), &[Some(1), Some(2)], &l, &cfg),
    );
    assert_eq!(fx, vec![Effect::Close, Effect::DeployAt(Some(T0 + 40 + H))]);
    let d = poll.as_ref().unwrap().decided.clone().unwrap();
    assert_eq!((d.choice.as_str(), d.by.as_str()), ("1h", "everyone"));
    // later votes are refused
    assert_eq!(vote(&mut poll, 1, "now", T0 + 50), Err(VoteError::Closed));
    // and the decision stays as it was
    advance(
        &mut poll,
        &inputs(T0 + 2 * H, Some(&s), &[Some(1)], &l, &cfg),
    );
    assert_eq!(
        poll.as_ref().unwrap().decided.as_ref().unwrap().install_at,
        T0 + 40 + H
    );
}

#[test]
fn when_a_viewer_stops_the_others_may_already_be_everyone() {
    let (l, cfg) = (BTreeMap::new(), Config::default());
    let s = staged("bbb222", T0);
    let mut poll = None;
    let three = [Some(1), Some(2), Some(3)];
    advance(&mut poll, &inputs(T0, Some(&s), &three, &l, &cfg));
    vote(&mut poll, 1, "tomorrow", T0 + 5).unwrap();
    vote(&mut poll, 2, "tomorrow", T0 + 6).unwrap();
    assert!(poll.as_ref().unwrap().is_open());
    advance(&mut poll, &inputs(T0 + 30, Some(&s), &three, &l, &cfg));
    assert!(poll.as_ref().unwrap().is_open());
    let fx = advance(
        &mut poll,
        &inputs(T0 + 60, Some(&s), &[Some(1), Some(2)], &l, &cfg),
    );
    assert_eq!(fx[0], Effect::Close);
    assert_eq!(
        poll.as_ref().unwrap().decided.as_ref().unwrap().install_at,
        T0 + 24 * H
    );
}

#[test]
fn no_votes_means_three_hours_and_the_limit_is_24_hours_after_staging() {
    let (l, cfg) = (BTreeMap::new(), Config::default());
    let s = staged("bbb222", T0);
    let mut poll = None;
    advance(&mut poll, &inputs(T0, Some(&s), &[Some(1)], &l, &cfg));
    let fx = advance(&mut poll, &inputs(T0 + H, Some(&s), &[Some(1)], &l, &cfg));
    assert_eq!(fx, vec![Effect::Close, Effect::DeployAt(Some(T0 + 4 * H))]);
    assert_eq!(poll.as_ref().unwrap().decided.as_ref().unwrap().by, "none");
    // a vote for "tomorrow" is 24 hours after staging, not after the vote
    let mut poll = None;
    advance(
        &mut poll,
        &inputs(T0 + 2 * H, Some(&s), &[Some(1)], &l, &cfg),
    );
    vote(&mut poll, 1, "tomorrow", T0 + 2 * H + 1).unwrap();
    advance(
        &mut poll,
        &inputs(T0 + 3 * H + 5, Some(&s), &[Some(1), Some(2)], &l, &cfg),
    );
    assert_eq!(
        poll.as_ref().unwrap().decided.as_ref().unwrap().install_at,
        T0 + 24 * H
    );
    // a poll that was only decided late is held to the limit: staged long ago, "in 3 hours" at 22 h
    let old = staged("bbb222", T0 - 21 * H);
    let mut poll = None;
    advance(&mut poll, &inputs(T0, Some(&old), &[Some(1)], &l, &cfg));
    advance(&mut poll, &inputs(T0 + H, Some(&old), &[Some(1)], &l, &cfg));
    assert_eq!(
        poll.as_ref().unwrap().decided.as_ref().unwrap().install_at,
        T0 - 21 * H + 24 * H
    );
}

#[test]
fn a_newer_build_replaces_the_waiting_one_and_keeps_the_poll_and_its_deadline() {
    let (l, cfg) = (BTreeMap::new(), Config::default());
    let s1 = staged("bbb222", T0);
    let mut poll = None;
    advance(&mut poll, &inputs(T0, Some(&s1), &[Some(1)], &l, &cfg));
    vote(&mut poll, 1, "1h", T0 + 1).unwrap();
    let mut s2 = staged("ccc333", T0 + 600);
    s2.changes.push("A third change".into());
    let fx = advance(
        &mut poll,
        &inputs(T0 + 600, Some(&s2), &[Some(1), Some(2)], &l, &cfg),
    );
    assert!(!fx.contains(&Effect::PostPoll), "no new poll");
    let p = poll.as_ref().unwrap();
    assert_eq!((p.build.as_str(), p.changes.len()), ("ccc333", 3));
    assert_eq!(
        (p.created_at, p.deadline),
        (T0, T0 + 24 * H),
        "the deadline is the first build's"
    );
    assert_eq!(p.app_votes.len(), 1);
    // after the decision a newer build still keeps the time
    advance(&mut poll, &inputs(T0 + H, Some(&s2), &[Some(1)], &l, &cfg));
    let at = poll.as_ref().unwrap().decided.as_ref().unwrap().install_at;
    let s3 = staged("ddd444", T0 + 2 * H);
    advance(
        &mut poll,
        &inputs(T0 + 2 * H, Some(&s3), &[Some(1)], &l, &cfg),
    );
    let p = poll.as_ref().unwrap();
    assert_eq!(
        (p.build.as_str(), p.decided.as_ref().unwrap().install_at),
        ("ddd444", at)
    );
}

#[test]
fn an_urgent_build_skips_the_vote_and_goes_in_after_five_minutes() {
    let (l, cfg) = (BTreeMap::new(), Config::default());
    let mut s = staged("bbb222", T0);
    s.urgent = true;
    let mut poll = None;
    // even with nobody watching it is announced
    let fx = advance(&mut poll, &inputs(T0, Some(&s), &[], &l, &cfg));
    assert_eq!(
        fx,
        vec![Effect::PostUrgent, Effect::DeployAt(Some(T0 + 300))]
    );
    assert_eq!(vote(&mut poll, 1, "now", T0 + 1), Err(VoteError::Closed));
    let view = notice_view(
        poll.as_ref().unwrap(),
        &Tally::default(),
        chrono_tz::UTC,
        T0 + 10,
    )
    .unwrap();
    assert_eq!(view["state"], "urgent");
    assert_eq!(view["installAt"], T0 + 300);
    // announced once
    assert!(
        !advance(&mut poll, &inputs(T0 + 30, Some(&s), &[Some(1)], &l, &cfg))
            .contains(&Effect::PostUrgent)
    );
    // an urgent build arriving while a vote is open ends the vote
    let normal = staged("bbb222", T0);
    let mut poll = None;
    advance(&mut poll, &inputs(T0, Some(&normal), &[Some(1)], &l, &cfg));
    let fx = advance(&mut poll, &inputs(T0 + 60, Some(&s), &[Some(1)], &l, &cfg));
    assert_eq!(
        fx,
        vec![
            Effect::PostUrgent,
            Effect::Close,
            Effect::DeployAt(Some(T0 + 60 + 300))
        ]
    );
}

#[test]
fn once_the_build_is_running_the_poll_is_finished() {
    let (l, cfg) = (BTreeMap::new(), Config::default());
    let s = staged("bbb222", T0);
    let mut poll = None;
    advance(&mut poll, &inputs(T0, Some(&s), &[Some(1)], &l, &cfg));
    let running_it = Inputs {
        running: "bbb222abcdef",
        ..inputs(T0 + 100, Some(&s), &[], &l, &cfg)
    };
    let fx = advance(&mut poll, &running_it);
    assert!(poll.is_none());
    assert!(matches!(fx.as_slice(), [Effect::Finished(_)]));
}

#[test]
fn the_banner_shows_the_vote_then_the_decision_for_a_while() {
    let tz = chrono_tz::Australia::Sydney;
    let (l, cfg) = (BTreeMap::new(), Config::default());
    let s = staged("bbb222", T0);
    let mut poll = None;
    advance(&mut poll, &inputs(T0, Some(&s), &[Some(1)], &l, &cfg));
    vote(&mut poll, 1, "night", T0 + 1).unwrap();
    let p = poll.clone().unwrap();
    let v = notice_view(&p, &tally(&p, &l), tz, T0 + 5).unwrap();
    assert_eq!(v["state"], "voting");
    assert_eq!(v["choices"].as_array().unwrap().len(), 5);
    assert_eq!(v["choices"][3]["votes"], 1);
    assert_eq!(v["summary"][0], "Fix the thing");
    advance(&mut poll, &inputs(T0 + 10, Some(&s), &[Some(1)], &l, &cfg));
    let p = poll.clone().unwrap();
    assert_eq!(
        notice_view(&p, &tally(&p, &l), tz, T0 + 20).unwrap()["state"],
        "decided"
    );
    // an hour later with the time still hours away: nothing to say
    assert!(notice_view(&p, &tally(&p, &l), tz, T0 + 2 * H).is_none());
}

#[test]
fn an_admin_can_install_now_or_postpone_but_never_past_the_limit() {
    let s = staged("bbb222", T0);
    let mut poll = None;
    let fx = admin_decide(&mut poll, &s, "aaa111", T0 + 100, T0 + 100);
    assert_eq!(fx, vec![Effect::DeployAt(Some(T0 + 100))]);
    assert_eq!(
        poll.as_ref().unwrap().decided.as_ref().unwrap().choice,
        "now"
    );
    // postponed twenty-three hours: held to 24 hours after staging
    admin_decide(&mut poll, &s, "aaa111", T0 + 200, T0 + 200 + 30 * H);
    assert_eq!(
        poll.as_ref().unwrap().decided.as_ref().unwrap().install_at,
        T0 + 24 * H
    );
    // and it stays decided when polls are off
    let off = Config {
        enabled: false,
        ..Config::default()
    };
    let l = BTreeMap::new();
    advance(&mut poll, &inputs(T0 + 300, Some(&s), &[], &l, &off));
    assert!(poll.is_some());
}

#[test]
fn settings_check_the_time_zone_and_never_show_the_token() {
    let c = merged(&Config::default(), &json!({ "bot": { "token": "abc.def.ghi", "guildId": "1", "channelId": "2" }, "timezone": "Europe/London" })).unwrap();
    assert_eq!(
        (c.bot.token.as_str(), c.timezone.as_str()),
        ("abc.def.ghi", "Europe/London")
    );
    let shown = c.public("bot").to_string();
    assert!(!shown.contains("abc.def.ghi") && shown.contains("\"hasToken\":true"));
    // saving without a token keeps the one that is set
    let c2 = merged(
        &c,
        &json!({ "bot": { "channelId": "3" }, "enabled": false }),
    )
    .unwrap();
    assert_eq!(
        (
            c2.bot.token.as_str(),
            c2.bot.channel_id.as_str(),
            c2.enabled
        ),
        ("abc.def.ghi", "3", false)
    );
    assert!(merged(&c, &json!({ "timezone": "Mars/Olympus" })).is_err());
    assert!(merged(&c, &json!({ "bot": { "channelId": "not-an-id" } })).is_err());
    assert!(merged(&c, &json!({ "bot": { "token": "has a space" } })).is_err());
    let cleared = merged(&c, &json!({ "bot": { "clearToken": true } })).unwrap();
    assert!(cleared.bot.token.is_empty());
}

// ---- a fake Discord ---------------------------------------------------------------------------

#[derive(Default)]
struct Msg {
    content: String,
    poll: bool,
    votes: BTreeMap<u32, Vec<String>>,
}

#[derive(Default)]
struct Fake {
    next: u32,
    msgs: BTreeMap<String, Msg>,
    polls_posted: u32,
    texts_posted: u32,
    expired: Vec<String>,
    edits: Vec<(String, String)>,
    /// When false the webhook's message carries no poll results.
    results_visible: bool,
}

type Shared = Arc<Mutex<Fake>>;

fn message_json(id: &str, m: &Msg, visible: bool) -> Value {
    let mut v = json!({ "id": id, "content": m.content });
    if m.poll {
        let mut poll = json!({ "question": { "text": "q" } });
        if visible {
            poll["results"] = json!({ "is_finalized": false, "answer_counts": (1..=5u32).map(|a| json!({
                "id": a, "count": m.votes.get(&a).map(Vec::len).unwrap_or(0), "me_voted": false })).collect::<Vec<_>>() });
        }
        v["poll"] = poll;
    }
    v
}

fn create(f: &mut Fake, body: &str) -> Value {
    let b: Value = serde_json::from_str(body).unwrap();
    f.next += 1;
    let id = format!("m{}", f.next);
    let poll = b.get("poll").is_some();
    if poll {
        assert_eq!(b["poll"]["answers"].as_array().unwrap().len(), 5);
        assert_eq!(b["poll"]["duration"], 1);
        f.polls_posted += 1;
    } else {
        f.texts_posted += 1;
    }
    f.msgs.insert(
        id.clone(),
        Msg {
            content: b["content"].as_str().unwrap_or("").into(),
            poll,
            votes: BTreeMap::new(),
        },
    );
    json!({ "id": id })
}

async fn serve(f: Shared) -> String {
    use axum::routing::{get, post};
    let app = Router::new()
        .route(
            "/channels/:ch/messages",
            post({
                let f = f.clone();
                move |h: HeaderMap, body: String| async move {
                    if h.get("authorization").and_then(|v| v.to_str().ok())
                        != Some("Bot secret-token")
                    {
                        return (StatusCode::UNAUTHORIZED, "{}".to_owned());
                    }
                    (
                        StatusCode::OK,
                        create(&mut f.lock().unwrap(), &body).to_string(),
                    )
                }
            }),
        )
        .route(
            "/webhooks/:id/:tok",
            post({
                let f = f.clone();
                move |body: String| async move { create(&mut f.lock().unwrap(), &body).to_string() }
            }),
        )
        .route(
            "/channels/:ch/messages/:mid",
            get({
                let f = f.clone();
                move |P((_, mid)): P<(String, String)>| async move {
                    let f = f.lock().unwrap();
                    message_json(&mid, &f.msgs[&mid], true).to_string()
                }
            })
            .patch({
                let f = f.clone();
                move |P((_, mid)): P<(String, String)>, body: String| async move {
                    let b: Value = serde_json::from_str(&body).unwrap();
                    let mut f = f.lock().unwrap();
                    let c = b["content"].as_str().unwrap().to_owned();
                    f.edits.push((mid.clone(), c.clone()));
                    f.msgs.get_mut(&mid).unwrap().content = c;
                    "{}".to_owned()
                }
            }),
        )
        .route(
            "/webhooks/:id/:tok/messages/:mid",
            get({
                let f = f.clone();
                move |P((_, _, mid)): P<(String, String, String)>| async move {
                    let f = f.lock().unwrap();
                    message_json(&mid, &f.msgs[&mid], f.results_visible).to_string()
                }
            })
            .patch({
                let f = f.clone();
                move |P((_, _, mid)): P<(String, String, String)>, body: String| async move {
                    let b: Value = serde_json::from_str(&body).unwrap();
                    let mut f = f.lock().unwrap();
                    let c = b["content"].as_str().unwrap().to_owned();
                    f.edits.push((mid.clone(), c.clone()));
                    f.msgs.get_mut(&mid).unwrap().content = c;
                    "{}".to_owned()
                }
            }),
        )
        .route(
            "/channels/:ch/polls/:mid/answers/:a",
            get({
                let f = f.clone();
                move |P((_, mid, a)): P<(String, String, u32)>| async move {
                    let f = f.lock().unwrap();
                    let users: Vec<Value> = f.msgs[&mid]
                        .votes
                        .get(&a)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|u| json!({ "id": u }))
                        .collect();
                    json!({ "users": users }).to_string()
                }
            }),
        )
        .route(
            "/channels/:ch/polls/:mid/expire",
            post({
                let f = f.clone();
                move |P((_, mid)): P<(String, String)>| async move {
                    f.lock().unwrap().expired.push(mid);
                    "{}".to_owned()
                }
            }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    base
}

struct Rig {
    fake: Shared,
    deps: Deps,
    dir: tempfile::TempDir,
    base: String,
    poll: Option<Poll>,
    cfg: Config,
}

impl Rig {
    async fn new(bot: bool) -> Rig {
        let fake: Shared = Arc::new(Mutex::new(Fake {
            results_visible: true,
            ..Fake::default()
        }));
        let base = serve(fake.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let target = if bot {
            Target::Bot {
                token: "secret-token".into(),
                channel: "chan".into(),
            }
        } else {
            Target::Webhook {
                url: format!("{base}/webhooks/1/hooktoken"),
            }
        };
        Rig {
            deps: Deps {
                client: Client::new(&base),
                target: Some(target),
                dir: dir.path().to_owned(),
            },
            fake,
            dir,
            base,
            poll: None,
            cfg: Config::default(),
        }
    }

    async fn step(
        &mut self,
        now: i64,
        s: Option<&Staged>,
        watchers: &[Option<i64>],
        links: &BTreeMap<String, i64>,
    ) {
        let inp = Inputs {
            now,
            running: "aaa111",
            staged: s,
            watchers,
            links,
            cfg: &self.cfg,
        };
        run(&self.deps, &mut self.poll, &inp).await;
    }

    fn deploy_at(&self) -> Option<i64> {
        std::fs::read_to_string(self.dir.path().join("deploy-at"))
            .ok()
            .map(|s| s.trim().parse().unwrap())
    }

    fn discord_vote(&self, answer: u32, who: &str) {
        let mut f = self.fake.lock().unwrap();
        f.msgs
            .values_mut()
            .find(|m| m.poll)
            .unwrap()
            .votes
            .entry(answer)
            .or_default()
            .push(who.to_owned());
    }
}

#[tokio::test]
async fn bot_poll_most_votes_wins_and_the_poll_is_closed_and_edited() {
    let mut r = Rig::new(true).await;
    r.cfg.rough_match = false;
    let s = staged("bbb222", T0);
    let l: BTreeMap<String, i64> = [("d1".to_owned(), 1)].into();
    r.step(T0, Some(&s), &[Some(1), Some(2), Some(3)], &l).await;
    {
        let f = r.fake.lock().unwrap();
        assert_eq!(f.polls_posted, 1);
        let m = f.msgs.values().next().unwrap();
        assert!(m.content.contains("Fix the thing") && m.content.contains("<t:"));
    }
    // answers: 1 now, 2 in an hour, 3 in three hours
    r.discord_vote(2, "d1");
    r.discord_vote(2, "d7");
    r.discord_vote(1, "d8");
    vote(&mut r.poll, 2, "3h", T0 + 5).unwrap();
    r.step(T0 + 30, Some(&s), &[Some(1), Some(2), Some(3)], &l)
        .await;
    assert!(r.poll.as_ref().unwrap().is_open(), "user 3 has not voted");
    assert_eq!(r.deploy_at(), None);
    // the hour is up: 1h has 2 Discord votes (d1 is user 1, d7 unknown), "now" 1, "3h" 1
    r.step(T0 + H + 1, Some(&s), &[Some(1), Some(2), Some(3)], &l)
        .await;
    let d = r.poll.as_ref().unwrap().decided.clone().unwrap();
    assert_eq!((d.choice.as_str(), d.by.as_str()), ("1h", "votes"));
    assert_eq!(r.deploy_at(), Some(T0 + H + 1 + H));
    let f = r.fake.lock().unwrap();
    assert_eq!(f.expired, vec!["m1"], "the bot closes the poll");
    assert!(
        f.edits.last().unwrap().1.contains("In 1 hour")
            && f.edits
                .last()
                .unwrap()
                .1
                .contains(&format!("<t:{}:t>", T0 + 2 * H + 1))
    );
    assert_eq!(f.polls_posted, 1);
}

#[tokio::test]
async fn bot_poll_closes_as_soon_as_everyone_watching_has_voted_on_discord_or_in_the_app() {
    let mut r = Rig::new(true).await;
    let s = staged("bbb222", T0);
    let l: BTreeMap<String, i64> = [("d1".to_owned(), 1), ("d2".to_owned(), 2)].into();
    r.step(T0, Some(&s), &[Some(1), Some(2)], &l).await;
    r.discord_vote(5, "d1");
    r.step(T0 + 20, Some(&s), &[Some(1), Some(2)], &l).await;
    assert!(r.poll.as_ref().unwrap().is_open());
    vote(&mut r.poll, 2, "tomorrow", T0 + 25).unwrap();
    r.step(T0 + 40, Some(&s), &[Some(1), Some(2)], &l).await;
    let d = r.poll.as_ref().unwrap().decided.clone().unwrap();
    assert_eq!(
        (d.choice.as_str(), d.by.as_str(), d.install_at),
        ("tomorrow", "everyone", T0 + 24 * H)
    );
    assert_eq!(r.fake.lock().unwrap().expired.len(), 1);
}

#[tokio::test]
async fn a_tie_goes_to_the_later_time_and_no_votes_to_three_hours() {
    let mut r = Rig::new(true).await;
    let s = staged("bbb222", T0);
    let l = BTreeMap::new();
    r.step(T0, Some(&s), &[Some(1), Some(2), Some(3)], &l).await;
    r.discord_vote(1, "d1");
    r.discord_vote(2, "d2");
    r.step(T0 + H, Some(&s), &[Some(1), Some(2), Some(3)], &l)
        .await;
    assert_eq!(
        r.poll.as_ref().unwrap().decided.as_ref().unwrap().choice,
        "1h"
    );
    assert_eq!(r.deploy_at(), Some(T0 + 2 * H));

    let mut r = Rig::new(true).await;
    r.step(T0, Some(&s), &[Some(1)], &l).await;
    r.step(T0 + H, Some(&s), &[Some(1)], &l).await;
    let d = r.poll.as_ref().unwrap().decided.clone().unwrap();
    assert_eq!((d.choice.as_str(), d.by.as_str()), ("3h", "none"));
    assert_eq!(r.deploy_at(), Some(T0 + 4 * H));
}

#[tokio::test]
async fn the_24_hour_limit_holds_even_for_a_vote_for_tomorrow() {
    let mut r = Rig::new(true).await;
    // staged 20 hours ago, the poll opens only now
    let s = staged("bbb222", T0 - 20 * H);
    let l = BTreeMap::new();
    r.step(T0, Some(&s), &[Some(1)], &l).await;
    r.discord_vote(5, "d1");
    r.step(T0 + H, Some(&s), &[Some(1)], &l).await;
    assert_eq!(
        r.deploy_at(),
        Some(T0 + 4 * H),
        "tomorrow = 24 h after staging, not after the vote"
    );
    // and "in 3 hours" decided 22 hours after staging is cut to the limit
    let mut r = Rig::new(true).await;
    let s = staged("bbb222", T0 - 21 * H - 30 * 60);
    r.step(T0, Some(&s), &[Some(1)], &l).await;
    r.step(T0 + H, Some(&s), &[Some(1)], &l).await;
    assert_eq!(r.deploy_at(), Some(T0 - 21 * H - 30 * 60 + 24 * H));
}

#[tokio::test]
async fn an_urgent_build_is_announced_without_a_poll_and_goes_in_after_five_minutes() {
    let mut r = Rig::new(true).await;
    let mut s = staged("bbb222", T0);
    s.urgent = true;
    r.step(T0, Some(&s), &[Some(1)], &BTreeMap::new()).await;
    let f = r.fake.lock().unwrap();
    assert_eq!((f.polls_posted, f.texts_posted), (0, 1));
    assert!(f
        .msgs
        .values()
        .next()
        .unwrap()
        .content
        .contains("urgent fix is going in, in 5 minutes"));
    drop(f);
    assert_eq!(r.deploy_at(), Some(T0 + 300));
}

#[tokio::test]
async fn a_newer_build_replaces_the_waiting_one_without_a_second_poll() {
    let mut r = Rig::new(true).await;
    let s1 = staged("bbb222", T0);
    let l = BTreeMap::new();
    r.step(T0, Some(&s1), &[Some(1), Some(2)], &l).await;
    let s2 = staged("ccc333", T0 + 900);
    r.step(T0 + 900, Some(&s2), &[Some(1), Some(2)], &l).await;
    assert_eq!(r.fake.lock().unwrap().polls_posted, 1);
    let p = r.poll.as_ref().unwrap();
    assert_eq!(
        (p.build.as_str(), p.deadline, p.closes_at),
        ("ccc333", T0 + 24 * H, T0 + H)
    );
    // it still closes when the first poll's hour is up
    r.step(T0 + H, Some(&s2), &[Some(1), Some(2)], &l).await;
    assert!(r.poll.as_ref().unwrap().decided.is_some());
    // the install is the newest build's: it installs and the message says so
    r.step(T0 + 2 * H, None, &[], &l).await;
    assert!(r.poll.is_none());
    assert_eq!(r.deploy_at(), None);
    assert!(r
        .fake
        .lock()
        .unwrap()
        .edits
        .last()
        .unwrap()
        .1
        .contains("installed"));
}

#[tokio::test]
async fn a_webhook_poll_reads_counts_from_its_own_message_and_closes_nothing() {
    let mut r = Rig::new(false).await;
    let s = staged("bbb222", T0);
    let l = BTreeMap::new();
    r.step(T0, Some(&s), &[Some(1), Some(2), Some(3)], &l).await;
    r.discord_vote(4, "x");
    r.discord_vote(4, "y");
    vote(&mut r.poll, 1, "now", T0 + 3).unwrap();
    // 3 watching, 1 vote in the app + 2 on Discord: everyone, by the rough rule
    r.step(T0 + 30, Some(&s), &[Some(1), Some(2), Some(3)], &l)
        .await;
    let p = r.poll.as_ref().unwrap();
    assert_eq!(p.discord_counts, counts(&[("night", 2)]));
    let d = p.decided.clone().unwrap();
    assert_eq!((d.choice.as_str(), d.by.as_str()), ("night", "everyone"));
    {
        let f = r.fake.lock().unwrap();
        assert!(
            f.expired.is_empty(),
            "a webhook cannot close the poll; Discord does after its hour"
        );
        assert!(f.edits.last().unwrap().1.contains("decided"));
    }
    // with the rough rule off, the same votes do not close it early
    let mut r = Rig::new(false).await;
    r.cfg.rough_match = false;
    r.step(T0, Some(&s), &[Some(1), Some(2), Some(3)], &l).await;
    r.discord_vote(4, "x");
    r.discord_vote(4, "y");
    vote(&mut r.poll, 1, "now", T0 + 3).unwrap();
    r.step(T0 + 30, Some(&s), &[Some(1), Some(2), Some(3)], &l)
        .await;
    assert!(r.poll.as_ref().unwrap().is_open());
}

#[tokio::test]
async fn a_webhook_message_without_results_is_reported_not_read_as_no_votes() {
    let mut r = Rig::new(false).await;
    r.fake.lock().unwrap().results_visible = false;
    let s = staged("bbb222", T0);
    r.step(T0, Some(&s), &[Some(1)], &BTreeMap::new()).await;
    r.step(T0 + 30, Some(&s), &[Some(1)], &BTreeMap::new())
        .await;
    assert!(r.poll.as_ref().unwrap().counts_unreadable);
}

#[tokio::test]
async fn the_bot_token_and_webhook_address_never_appear_in_errors() {
    // nothing listens on this port: the error must not carry the address (it holds the token)
    let c = Client::new("http://127.0.0.1:1");
    let t = Target::Webhook {
        url: "http://127.0.0.1:1/webhooks/1/SECRETHOOK".into(),
    };
    let e = c.post_text(&t, "x").await.unwrap_err();
    assert!(!e.contains("SECRETHOOK"), "{e}");
    let e = c.me("SECRETTOKEN").await.unwrap_err();
    assert!(!e.contains("SECRETTOKEN"), "{e}");
    // a refusal from Discord says what Discord said
    let r = Rig::new(true).await;
    let t = Target::Bot {
        token: "wrong".into(),
        channel: "c".into(),
    };
    let e = r.deps.client.post_text(&t, "x").await.unwrap_err();
    assert!(e.contains("401") && !e.contains("wrong"), "{e}");
    let _ = &r.base;
}

#[test]
fn the_routes_do_not_clash_with_the_rest_of_the_admin_api() {
    // building the routers panics when two routes overlap (`/users/discord` and `/users/:id`)
    let _admin: Router<ApiState> = crate::admin::router();
    let _user: Router<ApiState> = router();
}
