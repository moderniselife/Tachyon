//! "I don't know what to watch": a few easy questions (film or show, a mood, how much time, who's
//! watching) and a pick, with the reason for it. It is Discover's ranking (taste, history, what
//! the apps showed) narrowed by the answers, never a second recommender: only titles the profile
//! hasn't watched, best first.
//!
//! `GET /what-to-watch` takes the answers as query parameters and returns the best pick and a few
//! more behind it ("Something else"), plus shelves that don't depend on the answers: ones they
//! started and forgot, comfort rewatches and hidden gems. "More like this" and "Not this" on the
//! posters come back as `like` and `exclude`, and narrow the next answer.

use std::collections::{HashMap, HashSet};

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::categories::{self, Facet, Index, Mood};
use crate::discover::{
    self, because_text, for_children, DiscoverItem, DiscoverRow, Item, Scored, Signals, Universe,
    GENRES,
};
use crate::dto::TitleCard;
use crate::{ApiError, ApiState, Authed, ProfileId};

/// How many picks come back: the big one and what "Something else" and the posters cycle through.
const PICKS: usize = 12;
/// A shelf shorter than this isn't worth showing.
const SHELF_MIN: usize = 3;
const SHELF_MAX: usize = 12;
/// Fewest picks before the answers are loosened (a big pick and "Something else").
const ENOUGH: usize = 2;
/// The most ids taken from `like` and `exclude`.
const IDS_MAX: usize = 60;

// ---- the choices -------------------------------------------------------------------------------

/// Moods: id, the name on the button, and the line a pick carries.
pub const MOODS: [(&str, &str, &str); 8] = [
    ("cozy", "Cozy", "A cozy pick, easy to settle into."),
    ("feel-good", "Feel-good", "A feel-good one."),
    ("laugh", "Make me laugh", "One for a good laugh."),
    (
        "edge",
        "Edge of my seat",
        "Tense, and hard to look away from.",
    ),
    (
        "mind-bending",
        "Mind-bending",
        "One that will keep you guessing.",
    ),
    ("date-night", "Date night", "Good for two."),
    ("scary", "Scary", "A proper scare."),
    ("adventure", "Big adventure", "A big adventure."),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KindChoice {
    #[default]
    Any,
    Movie,
    Show,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimeChoice {
    #[default]
    Any,
    /// A film of 90 minutes or less, or a show whose episodes are 30 minutes or less.
    Quick,
    /// A normal film (up to two and a half hours).
    Evening,
    /// A show that has ended and takes 14 hours or less: done by Sunday night.
    Weekend,
    /// A show to settle into: more than a weekend, or still running.
    Long,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Audience {
    #[default]
    Solo,
    Partner,
    Family,
}

#[derive(Debug, Clone, Default)]
pub struct Choices {
    pub kind: KindChoice,
    pub mood: Option<&'static str>,
    pub time: TimeChoice,
    pub audience: Audience,
    /// "More like this": titles whose neighbours rise.
    pub like: Vec<i64>,
    /// "Not this": never shown again in this round.
    pub exclude: HashSet<i64>,
}

fn mood_fits(id: &str, f: &Facet) -> bool {
    let g = |x: &str| f.genre(x);
    match id {
        "cozy" => {
            (f.mood(Mood::FeelGood) || f.mood(Mood::Heartfelt) || g("family") || g("animation"))
                && !(g("horror") || g("thriller") || g("crime"))
        }
        "feel-good" => f.mood(Mood::FeelGood) || f.mood(Mood::Heartfelt),
        "laugh" => g("comedy") && !g("horror"),
        "edge" => f.mood(Mood::EdgeOfSeat) || f.mood(Mood::Gritty) || g("thriller"),
        "mind-bending" => {
            f.mood(Mood::MindBending) || (g("mystery") && (g("scifi") || g("thriller")))
        }
        "date-night" => {
            g("romance") || f.mood(Mood::Heartfelt) || (g("comedy") && g("drama")) && !g("horror")
        }
        "scary" => f.mood(Mood::Dark) || g("horror"),
        "adventure" => g("action") || g("fantasy") || g("scifi"),
        _ => true,
    }
}

fn time_fits(t: TimeChoice, f: &Facet) -> bool {
    match t {
        TimeChoice::Any => true,
        TimeChoice::Quick => f
            .runtime_min
            .is_some_and(|m| m <= if f.show { 30 } else { 90 }),
        TimeChoice::Evening => !f.show && f.runtime_min.is_some_and(|m| m <= 150),
        TimeChoice::Weekend => f.show && f.ended && f.hours().is_some_and(|h| h <= 14.0),
        TimeChoice::Long => f.show && !(f.ended && f.hours().is_some_and(|h| h <= 14.0)),
    }
}

fn audience_fits(a: Audience, it: &Item, f: &Facet) -> bool {
    match a {
        Audience::Solo => true,
        Audience::Partner => !for_children(it),
        // rated for children (12 and under), and not a horror whatever its rating says
        Audience::Family => it.age.is_some_and(|age| age <= 12) && !f.genre("horror"),
    }
}

// ---- the picks ---------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct PickPlan {
    pub id: i64,
    pub reason: String,
    /// "1 h 24 min" or "8 episodes · 7 h".
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Suggestion {
    pub picks: Vec<PickPlan>,
    /// Which answers had to be loosened to find anything ("time", "mood").
    pub loosened: Vec<&'static str>,
}

fn detail_of(f: &Facet) -> Option<String> {
    if f.show {
        categories::hours_label(f)
    } else {
        let m = f.runtime_min?;
        Some(match m {
            ..=59 => format!("{m} min"),
            _ if m % 60 == 0 => format!("{} h", m / 60),
            _ => format!("{} h {} min", m / 60, m % 60),
        })
    }
}

/// What each title is worth to this profile right now: Discover's score, a lift for what is
/// close to a title they liked on this screen, a dip for what is close to one they passed on.
struct Scorer<'a> {
    u: &'a Universe,
    base: HashMap<i64, &'a Scored>,
    liked: Vec<usize>,
    passed: Vec<&'a Item>,
}

impl<'a> Scorer<'a> {
    fn new(u: &'a Universe, ranked: &'a [Scored], c: &Choices) -> Self {
        let liked = c
            .like
            .iter()
            .filter_map(|id| u.items.iter().position(|it| it.id == *id))
            .collect();
        let passed = c.exclude.iter().filter_map(|id| u.get(*id)).collect();
        Scorer {
            u,
            base: ranked.iter().map(|s| (s.id, s)).collect(),
            liked,
            passed,
        }
    }

    /// The score, and the liked title that pulled it up (for the reason).
    fn score(&self, it: &Item, seed: u64) -> (f32, Option<i64>) {
        let mut s = match self.base.get(&it.id) {
            Some(b) => b.score,
            // what Discover leaves out (children's titles for grown-up taste): well reviewed first
            None => {
                it.rating
                    .map_or(-0.3, |r| ((r - 6.5) * 0.5).clamp(-1.5, 1.5))
                    - 1.0
                    + discover::noise(it.id, seed)
            }
        };
        let mut because = None;
        let mut best = 0.0f32;
        for &j in &self.liked {
            let l = &self.u.items[j];
            let near = self.u.related_of(l).any(|k| self.u.items[k].id == it.id)
                || self
                    .u
                    .also_watched(l.id)
                    .iter()
                    .any(|&(k, _)| self.u.items[k].id == it.id);
            let shared = (l.genres & it.genres).count_ones() as f32;
            let lift = if near { 3.0 } else { 0.0 } + 0.5 * shared.min(3.0);
            s += lift;
            if lift > best && (near || shared >= 2.0) {
                best = lift;
                because = Some(l.id);
            }
        }
        for p in &self.passed {
            if p.genres != 0 && p.genres == it.genres && p.show == it.show {
                s -= 1.0;
            }
        }
        (s, because)
    }
}

/// The picks for these answers, best first. Answers that leave too little are loosened, time
/// first, then mood (who is watching and film or show never are).
#[allow(clippy::too_many_arguments)]
pub fn suggest(
    u: &Universe,
    idx: &Index,
    sig: &Signals,
    ranked: &[Scored],
    allowed: &dyn Fn(&Item) -> bool,
    c: &Choices,
    names: &HashMap<i64, String>,
    seed: u64,
) -> Suggestion {
    let scorer = Scorer::new(u, ranked, c);
    let personal = !sig.is_empty();
    let mut levels: Vec<(bool, bool, Vec<&'static str>)> = vec![(true, true, vec![])];
    if c.time != TimeChoice::Any {
        levels.push((false, true, vec!["time"]));
    }
    if c.mood.is_some() {
        let mut gone = vec![];
        if c.time != TimeChoice::Any {
            gone.push("time");
        }
        gone.push("mood");
        levels.push((false, false, gone));
    }
    let mut out = Suggestion::default();
    for (n, (use_time, use_mood, gone)) in levels.iter().enumerate() {
        let mut found: Vec<(f32, i64, Option<i64>)> = vec![];
        for it in &u.items {
            if !fits_base(it, sig, c, allowed) || c.like.contains(&it.id) {
                continue;
            }
            let Some(f) = idx.get(it.id) else { continue };
            if !audience_fits(c.audience, it, f)
                || (*use_time && !time_fits(c.time, f))
                || (*use_mood && c.mood.is_some_and(|m| !mood_fits(m, f)))
            {
                continue;
            }
            let (s, because) = scorer.score(it, seed);
            found.push((s, it.id, because));
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        found.truncate(PICKS);
        out = Suggestion {
            picks: found
                .into_iter()
                .map(|(_, id, because)| {
                    let mood_line = if *use_mood {
                        c.mood
                            .and_then(|m| MOODS.iter().find(|x| x.0 == m))
                            .map(|m| m.2)
                    } else {
                        None
                    };
                    PickPlan {
                        id,
                        reason: reason_for(u, sig, ranked, names, id, because, mood_line, personal),
                        detail: idx.get(id).and_then(detail_of),
                    }
                })
                .collect(),
            loosened: gone.clone(),
        };
        if out.picks.len() >= ENOUGH || n == levels.len() - 1 {
            break;
        }
    }
    out
}

/// Unwatched, allowed for this profile, the right kind, and not passed on.
fn fits_base(it: &Item, sig: &Signals, c: &Choices, allowed: &dyn Fn(&Item) -> bool) -> bool {
    !sig.exclude.contains(&it.id) && !c.exclude.contains(&it.id) && fits_shelf(it, c, allowed)
}

/// Allowed for this profile and the right kind (a shelf may hold what was watched).
fn fits_shelf(it: &Item, c: &Choices, allowed: &dyn Fn(&Item) -> bool) -> bool {
    allowed(it)
        && !c.exclude.contains(&it.id)
        && match c.kind {
            KindChoice::Any => true,
            KindChoice::Movie => !it.show,
            KindChoice::Show => it.show,
        }
}

#[allow(clippy::too_many_arguments)]
fn reason_for(
    u: &Universe,
    sig: &Signals,
    ranked: &[Scored],
    names: &HashMap<i64, String>,
    id: i64,
    liked: Option<i64>,
    mood_line: Option<&str>,
    personal: bool,
) -> String {
    let name_of = |i: i64| names.get(&i).cloned();
    let because = ranked
        .iter()
        .find(|s| s.id == id)
        .and_then(|s| s.because)
        .and_then(|b| name_of(b).map(|n| because_text(sig, b, &n)));
    let like = liked.and_then(|l| name_of(l).map(|n| format!("Like {n}, which you liked")));
    let love = u.get(id).and_then(|it| {
        (0..GENRES.len())
            .find(|g| it.genres & sig.love_genres & (1 << g) != 0)
            .map(|g| format!("Because you love {}", GENRES[g].1.to_lowercase()))
    });
    let lead = like.or(because).or(love);
    let tail = mood_line.map(str::to_string).or_else(|| {
        let rated = u.get(id).and_then(|it| it.rating).is_some_and(|r| r >= 7.5);
        (lead.is_none()).then(|| {
            if rated {
                "Well reviewed, and you haven't seen it.".to_string()
            } else if personal {
                "Picked for you.".to_string()
            } else {
                "Picked at random from your library.".to_string()
            }
        })
    });
    match (lead, tail) {
        (Some(l), Some(t)) => format!("{l}. {t}"),
        (Some(l), None) => format!("{l}."),
        (None, Some(t)) => t,
        (None, None) => "Picked for you.".to_string(),
    }
}

// ---- the shelves -------------------------------------------------------------------------------

/// One watched film or show: what the profile did with it.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub id: i64,
    pub show: bool,
    /// Episodes played (a film: 1 once finished).
    pub played: i64,
    pub touched: i64,
    pub max_position_ms: i64,
    pub last: Option<DateTime<Utc>>,
    /// Episodes the show has (0 for a film or when unknown).
    pub total: i64,
}

impl Progress {
    fn finished(&self) -> bool {
        if self.show {
            self.played > 0 && (self.total == 0 || self.played >= self.total)
        } else {
            self.played > 0
        }
    }
    /// Begun, not finished, and left for at least ten days.
    fn forgotten(&self, now: DateTime<Utc>) -> bool {
        let quiet = self
            .last
            .is_some_and(|l| now - l >= chrono::Duration::days(10));
        let begun = if self.show {
            self.played > 0 || self.max_position_ms >= 10 * 60_000
        } else {
            self.played == 0 && self.max_position_ms >= 10 * 60_000
        };
        quiet && begun && !self.finished()
    }
}

/// Everything this profile has watched, as it stands (most recent first, 500 at most).
pub async fn progress(pool: &PgPool, profile: ProfileId) -> Result<Vec<Progress>, ApiError> {
    type Row = (i64, bool, i64, i64, i64, Option<DateTime<Utc>>, i64);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT x.root, x.is_show, x.played, x.touched, x.max_pos, x.last,
                coalesce((SELECT count(*) FROM titles s JOIN titles ep ON ep.parent_id = s.id AND ep.kind = 'episode'
                          WHERE x.is_show AND s.parent_id = x.root AND s.kind = 'season'), 0)::bigint
         FROM (
             SELECT coalesce(sh.id, t.id) AS root, bool_or(t.kind = 'episode') AS is_show,
                    count(*) FILTER (WHERE w.played) AS played,
                    count(*) FILTER (WHERE w.position_ms > 0 OR w.played) AS touched,
                    coalesce(max(w.position_ms), 0)::bigint AS max_pos, max(w.last_played) AS last
             FROM watch_state w JOIN titles t ON t.id = w.title_id
             LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
             LEFT JOIN titles sh ON sh.id = se.parent_id
             WHERE w.profile_id = $1 AND t.kind IN ('movie', 'episode')
             GROUP BY 1) x
         ORDER BY x.last DESC NULLS LAST
         LIMIT 500",
    )
    .bind(profile.0)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, show, played, touched, max_position_ms, last, total)| Progress {
                id,
                show,
                played,
                touched,
                max_position_ms,
                last,
                total,
            },
        )
        .collect())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shelf {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub items: Vec<(i64, Option<String>)>,
}

/// "Ones you started and forgot", "Rewatch comfort" and "Hidden gems you never opened". They
/// follow film or show and who is watching, not the mood or the time.
pub fn shelves(
    u: &Universe,
    idx: &Index,
    sig: &Signals,
    allowed: &dyn Fn(&Item) -> bool,
    c: &Choices,
    watched: &[Progress],
    now: DateTime<Utc>,
) -> Vec<Shelf> {
    let ok = |it: &Item| {
        fits_shelf(it, c, allowed)
            && idx
                .get(it.id)
                .is_some_and(|f| audience_fits(c.audience, it, f))
    };
    let mut out = vec![];

    let started: Vec<(i64, Option<String>)> = watched
        .iter()
        .filter(|p| p.forgotten(now))
        .filter_map(|p| u.get(p.id).filter(|it| ok(it)).map(|_| p))
        .take(SHELF_MAX)
        .map(|p| {
            let days = p.last.map_or(0, |l| (now - l).num_days());
            let how = match days {
                ..=29 => format!("Last watched {days} days ago"),
                30..=59 => "Last watched about a month ago".to_string(),
                _ => format!("Last watched {} months ago", days / 30),
            };
            (p.id, Some(how))
        })
        .collect();
    out.push(Shelf {
        id: "started",
        title: "Ones you started and forgot",
        subtitle: "Pick up where you left off",
        items: started,
    });

    // finished and loved, or finished and easy going (a comedy, a family film, something warm)
    let comfort = |f: &Facet| {
        f.mood(Mood::FeelGood)
            || f.mood(Mood::Heartfelt)
            || f.genre("comedy")
            || f.genre("family")
            || f.genre("animation")
    };
    let mut re: Vec<(bool, &Progress)> = watched
        .iter()
        .filter(|p| p.finished() && !p.forgotten(now))
        .filter(|p| u.get(p.id).is_some_and(ok))
        .filter_map(|p| {
            let loved = sig.loved.contains(&p.id);
            (loved || idx.get(p.id).is_some_and(comfort)).then_some((loved, p))
        })
        .collect();
    re.sort_by_key(|a| std::cmp::Reverse(a.0));
    out.push(Shelf {
        id: "rewatch",
        title: "Rewatch comfort",
        subtitle: "Old favourites that are always good",
        items: re
            .into_iter()
            .take(SHELF_MAX)
            .map(|(loved, p)| {
                (
                    p.id,
                    Some(if loved {
                        "You loved this".to_string()
                    } else {
                        "An easy rewatch".to_string()
                    }),
                )
            })
            .collect(),
    });

    let mut gems: Vec<&Item> = u
        .items
        .iter()
        .filter(|it| {
            !sig.exclude.contains(&it.id)
                && ok(it)
                && it.watchers == 0
                && it.rating.is_some_and(|r| r >= 7.5)
                && !sig.exposure.get(&it.id).is_some_and(|e| e.opened)
        })
        .collect();
    gems.sort_by(|a, b| {
        b.rating
            .partial_cmp(&a.rating)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.id.cmp(&b.id))
    });
    out.push(Shelf {
        id: "gems",
        title: "Hidden gems you never opened",
        subtitle: "Well reviewed, and nobody here has played them",
        items: gems
            .into_iter()
            .take(SHELF_MAX)
            .map(|it| (it.id, it.rating.map(|r| format!("Rated {r:.1}"))))
            .collect(),
    });
    out.retain(|s| s.items.len() >= SHELF_MIN);
    out
}

// ---- the route ---------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct WhatQuery {
    /// `movie`, `show` or nothing for either.
    pub kind: Option<String>,
    /// A mood id (`cozy`, `feel-good`, `laugh`, `edge`, `mind-bending`, `date-night`, `scary`,
    /// `adventure`).
    pub mood: Option<String>,
    /// `quick`, `evening`, `weekend`, `long` or nothing.
    pub time: Option<String>,
    /// `solo`, `partner` or `family`.
    pub audience: Option<String>,
    /// Title ids ("More like this"), comma separated.
    pub like: Option<String>,
    /// Title ids ("Not this"), comma separated.
    pub exclude: Option<String>,
}

fn ids(s: &Option<String>) -> Result<Vec<i64>, ApiError> {
    let mut v = vec![];
    for p in s.as_deref().unwrap_or("").split(',') {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        v.push(p.parse::<i64>().map_err(|_| {
            ApiError::bad_request("Those titles weren't recognised. Try the question again.")
        })?);
        if v.len() >= IDS_MAX {
            break;
        }
    }
    Ok(v)
}

impl WhatQuery {
    pub fn choices(&self) -> Result<Choices, ApiError> {
        let bad = |what: &str| {
            ApiError::bad_request(&format!(
                "That {what} isn't one Tachyon knows. Go back one step and pick again."
            ))
        };
        let kind = match self.kind.as_deref().unwrap_or("") {
            "" | "any" => KindChoice::Any,
            "movie" | "film" => KindChoice::Movie,
            "show" => KindChoice::Show,
            _ => return Err(bad("choice of film or show")),
        };
        let mood = match self.mood.as_deref().unwrap_or("") {
            "" | "any" => None,
            m => Some(
                MOODS
                    .iter()
                    .find(|x| x.0 == m)
                    .ok_or_else(|| bad("mood"))?
                    .0,
            ),
        };
        let time = match self.time.as_deref().unwrap_or("") {
            "" | "any" => TimeChoice::Any,
            "quick" => TimeChoice::Quick,
            "evening" => TimeChoice::Evening,
            "weekend" => TimeChoice::Weekend,
            "long" => TimeChoice::Long,
            _ => return Err(bad("amount of time")),
        };
        let audience = match self.audience.as_deref().unwrap_or("") {
            "" | "solo" => Audience::Solo,
            "partner" => Audience::Partner,
            "family" => Audience::Family,
            _ => return Err(bad("choice of who's watching")),
        };
        Ok(Choices {
            kind,
            mood,
            time,
            audience,
            like: ids(&self.like)?,
            exclude: ids(&self.exclude)?.into_iter().collect(),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WhatPick {
    #[serde(flatten)]
    pub card: TitleCard,
    /// Why it's suggested, in a sentence.
    pub reason: String,
    /// How long it is: "1 h 24 min", "8 episodes · 7 h".
    pub detail: Option<String>,
    pub overview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WhatToWatch {
    /// Best first. The first is the big pick; "Something else" moves down the list.
    pub picks: Vec<WhatPick>,
    /// "time" and/or "mood" when nothing fit them and they were set aside.
    pub loosened: Vec<String>,
    /// Shelves that don't depend on the answers (empty ones are left out).
    pub shelves: Vec<DiscoverRow>,
    /// False while there is nothing to go on yet and picks are a shuffle.
    pub personalised: bool,
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new().route("/what-to-watch", get(what_to_watch))
}

async fn what_to_watch(
    State(state): State<ApiState>,
    a: Authed,
    Query(wq): Query<WhatQuery>,
) -> Result<Json<WhatToWatch>, ApiError> {
    let c = wq.choices()?;
    let q = state.qa(&a).await?;
    let u = discover::universe(q.pool).await?;
    let idx = categories::index(q.pool, &u).await?;
    let mut sig = discover::signals(q.pool, a.profile).await?;
    discover::with_daypart(q.pool, &u, &mut sig, a.profile, a.tz_offset).await?;
    let allowed = discover::allowed_fn(&q);
    // the same day gives the same picks until the answers change
    let seed = discover::day_seed(a.profile);
    let ranked = discover::rank(&u, &sig, &allowed, seed);
    let watched = progress(q.pool, a.profile).await?;

    // names for the reasons: the seeds, and what they liked on this screen
    let mut want: Vec<i64> = sig.seeds.iter().map(|s| s.0).collect();
    want.extend(&c.like);
    let names: HashMap<i64, String> =
        sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM titles WHERE id = ANY($1)")
            .bind(&want)
            .fetch_all(q.pool)
            .await?
            .into_iter()
            .collect();

    let s = suggest(&u, &idx, &sig, &ranked, &allowed, &c, &names, seed);
    let shelf = shelves(&u, &idx, &sig, &allowed, &c, &watched, Utc::now());

    let mut all: Vec<i64> = s.picks.iter().map(|p| p.id).collect();
    all.extend(shelf.iter().flat_map(|s| s.items.iter().map(|i| i.0)));
    let cards: HashMap<String, TitleCard> = q
        .title_cards(&all, a.profile)
        .await?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
    let pick_ids: Vec<i64> = s.picks.iter().map(|p| p.id).collect();
    let overviews: HashMap<i64, Option<String>> = sqlx::query_as::<_, (i64, Option<String>)>(
        "SELECT id, overview FROM titles WHERE id = ANY($1)",
    )
    .bind(&pick_ids)
    .fetch_all(q.pool)
    .await?
    .into_iter()
    .collect();
    let picks = s
        .picks
        .into_iter()
        .filter_map(|p| {
            let card = cards.get(&p.id.to_string())?.clone();
            let overview = overviews
                .get(&p.id)
                .cloned()
                .flatten()
                .and_then(|o| tachyon_media::richtext::describe_plain(&o));
            Some(WhatPick {
                card,
                reason: p.reason,
                detail: p.detail,
                overview,
            })
        })
        .collect();
    let shelves = shelf
        .into_iter()
        .map(|s| DiscoverRow {
            id: s.id.into(),
            title: s.title.into(),
            subtitle: Some(s.subtitle.into()),
            style: "poster".into(),
            items: s
                .items
                .into_iter()
                .filter_map(|(id, reason)| {
                    cards.get(&id.to_string()).map(|c| DiscoverItem {
                        card: c.clone(),
                        reason,
                    })
                })
                .collect(),
        })
        .filter(|r| r.items.len() >= SHELF_MIN)
        .collect();
    Ok(Json(WhatToWatch {
        picks,
        loosened: s.loosened.into_iter().map(String::from).collect(),
        shelves,
        personalised: !sig.is_empty(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facet(show: bool, genres: &[&str], runtime: Option<i32>) -> Facet {
        let names: Vec<String> = genres.iter().map(|g| g.to_string()).collect();
        let bits = discover::genre_bits(&names);
        let kw: Vec<String> = vec![];
        let (moods, themes) = categories::tone(bits, &kw);
        Facet {
            show,
            genres: bits,
            moods,
            themes,
            runtime_min: runtime,
            ..Facet::default()
        }
    }

    #[test]
    fn moods_follow_genres() {
        assert!(mood_fits("laugh", &facet(false, &["Comedy"], Some(90))));
        assert!(!mood_fits(
            "laugh",
            &facet(false, &["Comedy", "Horror"], Some(90))
        ));
        assert!(mood_fits("edge", &facet(false, &["Thriller"], Some(100))));
        assert!(mood_fits(
            "cozy",
            &facet(false, &["Family", "Animation"], Some(90))
        ));
        assert!(!mood_fits(
            "cozy",
            &facet(false, &["Crime", "Comedy"], Some(90))
        ));
        assert!(mood_fits(
            "date-night",
            &facet(false, &["Romance"], Some(100))
        ));
        assert!(mood_fits("scary", &facet(false, &["Horror"], Some(100))));
        assert!(mood_fits(
            "mind-bending",
            &facet(false, &["Science Fiction", "Mystery"], None)
        ));
    }

    #[test]
    fn time_means_what_it_says() {
        let film = |m| facet(false, &["Drama"], Some(m));
        assert!(time_fits(TimeChoice::Quick, &film(88)));
        assert!(!time_fits(TimeChoice::Quick, &film(120)));
        assert!(time_fits(TimeChoice::Evening, &film(140)));
        assert!(!time_fits(TimeChoice::Evening, &film(170)));
        let mut short = facet(true, &["Drama"], Some(25));
        short.episodes = Some(8);
        short.ended = true;
        assert!(time_fits(TimeChoice::Quick, &short), "short episodes");
        assert!(time_fits(TimeChoice::Weekend, &short), "3 hours");
        assert!(!time_fits(TimeChoice::Long, &short));
        let mut long = facet(true, &["Drama"], Some(45));
        long.episodes = Some(60);
        long.ended = true;
        assert!(!time_fits(TimeChoice::Weekend, &long));
        assert!(time_fits(TimeChoice::Long, &long));
        let mut going = short.clone();
        going.ended = false;
        assert!(!time_fits(TimeChoice::Weekend, &going), "still running");
        assert!(time_fits(TimeChoice::Long, &going));
    }

    #[test]
    fn details_read_like_people_talk() {
        assert_eq!(
            detail_of(&facet(false, &[], Some(84))).unwrap(),
            "1 h 24 min"
        );
        assert_eq!(detail_of(&facet(false, &[], Some(120))).unwrap(), "2 h");
        assert_eq!(detail_of(&facet(false, &[], Some(45))).unwrap(), "45 min");
        assert_eq!(detail_of(&facet(false, &[], None)), None);
    }

    #[test]
    fn answers_are_checked_and_ids_read() {
        let q = |kind: &str, mood: &str, time: &str, who: &str, like: &str| WhatQuery {
            kind: Some(kind.into()),
            mood: Some(mood.into()),
            time: Some(time.into()),
            audience: Some(who.into()),
            like: Some(like.into()),
            exclude: Some("4, 5".into()),
        };
        let c = q("movie", "cozy", "quick", "family", "1,2")
            .choices()
            .unwrap();
        assert_eq!(c.kind, KindChoice::Movie);
        assert_eq!(c.mood, Some("cozy"));
        assert_eq!(c.time, TimeChoice::Quick);
        assert_eq!(c.audience, Audience::Family);
        assert_eq!(c.like, vec![1, 2]);
        assert_eq!(c.exclude, HashSet::from([4, 5]));
        let none = WhatQuery {
            kind: None,
            mood: None,
            time: None,
            audience: None,
            like: None,
            exclude: None,
        };
        assert_eq!(none.choices().unwrap().mood, None);
        assert!(q("tv", "", "", "", "").choices().is_err());
        assert!(q("", "spooky", "", "", "").choices().is_err());
        assert!(q("", "", "forever", "", "").choices().is_err());
        assert!(q("", "", "", "pets", "").choices().is_err());
        assert!(q("", "", "", "", "one").choices().is_err());
    }

    fn progress_of(show: bool, played: i64, pos_min: i64, days_ago: i64, total: i64) -> Progress {
        Progress {
            id: 1,
            show,
            played,
            touched: played.max(1),
            max_position_ms: pos_min * 60_000,
            last: Some(Utc::now() - chrono::Duration::days(days_ago)),
            total,
        }
    }

    #[test]
    fn started_and_forgotten_means_begun_unfinished_and_quiet() {
        let now = Utc::now();
        assert!(
            progress_of(false, 0, 40, 30, 0).forgotten(now),
            "half a film, a month ago"
        );
        assert!(
            !progress_of(false, 0, 40, 2, 0).forgotten(now),
            "Continue watching has it"
        );
        assert!(!progress_of(false, 1, 90, 90, 0).forgotten(now), "finished");
        assert!(
            !progress_of(false, 0, 3, 90, 0).forgotten(now),
            "a few minutes is a look"
        );
        assert!(
            progress_of(true, 3, 20, 40, 10).forgotten(now),
            "3 of 10 episodes"
        );
        assert!(
            !progress_of(true, 10, 20, 40, 10).forgotten(now),
            "all of it"
        );
    }
}
