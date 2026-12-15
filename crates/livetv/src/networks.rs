//! Networks: the group a channel belongs to on the Live TV "Networks" view (Seven, Nine, ABC, ...).
//!
//! A channel's network is derived by rules from its name, group and tuner (Australian free-to-air
//! defaults, regional variants such as "Channel 9 (Newcastle)" joining the parent network), unless an
//! admin chose one for that channel. Admins can also rename and recolour a network. Only those
//! choices, and the colour worked out from a network's logo, are stored (`tv_networks`,
//! `tv_channel_networks`).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use chrono::Utc;
use serde::Serialize;

use crate::model::{norm_name, ser_opt_id, Channel, NowNext};
use crate::{LiveTv, LiveTvError};

pub const YOUR_CHANNELS: &str = "your-channels";
/// Accent colour fallback for the clients: a network without a colour is drawn in the viewer's accent.
const ORDER: [&str; 5] = ["seven", "nine", "ten", "abc", "sbs"];

/// The fixed colours of the Australian networks.
pub fn fixed_colour(key: &str) -> Option<&'static str> {
    Some(match key {
        "seven" => "#d80018",
        "nine" => "#3090d8",
        "ten" => "#2a5cff",
        "abc" => "#18a8d8",
        "sbs" => "#e8b000",
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Derived {
    pub key: String,
    pub name: String,
}

fn known(key: &str, name: &str) -> Derived {
    Derived {
        key: key.into(),
        name: name.into(),
    }
}

/// `Channel 9 (Newcastle)` -> `Channel 9`.
fn strip_parens(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0u32;
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A lower-case slug: letters and digits, everything else one dash.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let t = out.trim_matches('-');
    if t.is_empty() {
        "other".into()
    } else {
        t.chars().take(60).collect()
    }
}

/// `lower` starts with the word `w` (and the word ends there: "nine" but not "ninety").
fn word(lower: &str, w: &str) -> bool {
    lower
        .strip_prefix(w)
        .is_some_and(|r| r.chars().next().is_none_or(|c| !c.is_alphanumeric()))
}

/// `lower` starts with the number `n` and the number ends there: "9", "9gem", "9go!", not "90".
fn number(lower: &str, n: &str) -> bool {
    lower
        .strip_prefix(n)
        .is_some_and(|r| r.chars().next().is_none_or(|c| !c.is_ascii_digit()))
}

/// The "channel N" / "network N" forms, by number or word.
fn channel_n(lower: &str, n: &str, w: &str) -> bool {
    ["channel ", "network "].iter().any(|p| {
        lower
            .strip_prefix(p)
            .is_some_and(|r| number(r, n) || word(r, w))
    })
}

/// The network of a channel by rules.
pub fn derive(name: &str, group: Option<&str>, tuner_name: &str, tuner_kind: &str) -> Derived {
    derive_with_stream(name, group, tuner_name, tuner_kind, "")
}

/// The network of a channel by rules, also reading its stream address: an IPTV playlist such as
/// i.mjh.nz names its streams by network ("10-shockwave", "sbs-sbs-chill", "...-fast").
pub fn derive_with_stream(
    name: &str,
    group: Option<&str>,
    tuner_name: &str,
    tuner_kind: &str,
    stream_url: &str,
) -> Derived {
    let tn = tuner_name.to_lowercase();
    if tuner_kind == "virtual" || tn.contains("tunarr") || tn.contains("tachyon") {
        return known(YOUR_CHANNELS, "Your channels");
    }
    // The Australian networks are only looked for in Australian sources: an antenna (HDHomeRun, or
    // a playlist named for one), i.mjh.nz, or a network's own app. In a world playlist "ABC 7
    // Chicago" isn't the ABC and "Nine Live" isn't Nine.
    let au_app = by_name(tuner_name);
    let named_au = ["antenna", "free-to-air", "freeview", "australia"]
        .iter()
        .any(|w| tn.contains(w));
    let australian =
        tuner_kind == "hdhomerun" || is_mjh(stream_url) || au_app.is_some() || named_au;
    if australian {
        if let Some(d) = by_name(name) {
            return d;
        }
        if let Some(d) = by_stream(stream_url) {
            return d;
        }
        // A tuner that is itself one network's app (the 7plus, 9Now or 10 Play tuners): its FAST
        // channels belong with that network rather than under the tuner's name.
        if let Some(d) = au_app {
            return d;
        }
    }
    // i.mjh.nz groups by region ("Au", "Sydney"), which is no network: one shelf for the rest,
    // apart from its international "World" group.
    if is_mjh(stream_url) {
        return if group.is_some_and(|g| g.trim().eq_ignore_ascii_case("world")) {
            known("world", "World")
        } else {
            known("more", "More channels")
        };
    }
    // Anything else is its playlist: Samsung TV Plus, Pluto TV, IPTV.org. Its groups ("News",
    // "Animation;Kids") are categories within it, not networks of their own: one big playlist
    // made hundreds of one-channel "networks".
    let other = tuner_name.trim();
    let other = if other.is_empty() { "Other" } else { other };
    Derived {
        key: slug(other),
        name: other.to_string(),
    }
}

/// The categories a channel's group names: iptv-org writes several as `Animation;Kids`; some
/// lists use `|` or `/`. "Undefined" and blanks are none.
pub fn categories(group: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in group.unwrap_or("").split([';', '|']) {
        let c = c.trim();
        if c.is_empty() || c.eq_ignore_ascii_case("undefined") || c.eq_ignore_ascii_case("none") {
            continue;
        }
        if !out.iter().any(|o| o.eq_ignore_ascii_case(c)) {
            out.push(c.to_string());
        }
    }
    out
}

/// The category geo-blocked feeds are listed under.
pub const GEO_BLOCKED: &str = "Geo-blocked";

/// Marks a feed the playlist calls "[Geo-blocked]" (iptv-org's tag: it plays only in its own
/// country). In this server's country it is an ordinary channel; elsewhere it is hidden behind
/// the "Geo-blocked" category.
pub fn mark_geo_blocked(c: &mut Channel, home: Option<&str>) {
    if !c.name.to_ascii_lowercase().contains("[geo-blocked]") {
        return;
    }
    if home.is_some() && c.region.as_deref() == home {
        return;
    }
    c.geo_blocked = true;
    if !c
        .categories
        .iter()
        .any(|x| x.eq_ignore_ascii_case(GEO_BLOCKED))
    {
        c.categories.push(GEO_BLOCKED.to_string());
    }
}

/// The country this server is in, by name as `region` gives it: the `livetv.country` setting
/// (a code, "AU"), else `TACHYON_COUNTRY`, else Australia when a tuner is an Australian source.
pub fn home_country(setting: Option<&str>, tuners: &[(String, String)]) -> Option<&'static str> {
    let by_code = |c: &str| {
        let c = c.trim().to_ascii_uppercase();
        REGIONS.iter().find(|r| r.0 == c).map(|r| r.1)
    };
    if let Some(c) = setting.and_then(by_code) {
        return Some(c);
    }
    if let Some(c) = std::env::var("TACHYON_COUNTRY")
        .ok()
        .as_deref()
        .and_then(by_code)
    {
        return Some(c);
    }
    let australian = tuners.iter().any(|(name, kind)| {
        let n = name.to_lowercase();
        kind == "hdhomerun"
            || by_name(name).is_some()
            || n.contains("mjh")
            || ["antenna", "free-to-air", "freeview", "australia"]
                .iter()
                .any(|w| n.contains(w))
    });
    australian.then_some("Australia")
}

fn is_mjh(url: &str) -> bool {
    let url = url.split('|').next().unwrap_or("").trim().to_lowercase();
    url.split("://")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .is_some_and(|h| h == "mjh.nz" || h.ends_with(".mjh.nz"))
}

/// The Australian networks by a channel's (or a tuner's) name.
fn by_name(name: &str) -> Option<Derived> {
    let base = strip_parens(name);
    let lower = base.to_lowercase();
    // "ABC" and "SBS" lead a word that may carry on ("ABCNews", "SBS Viceland") but not "Abcdef".
    let acronym = |a: &str| {
        lower.starts_with(a) && !base.chars().nth(a.len()).is_some_and(char::is_lowercase)
    };
    if number(&lower, "7") || word(&lower, "seven") || channel_n(&lower, "7", "seven") {
        return Some(known("seven", "Seven"));
    }
    if number(&lower, "9") || word(&lower, "nine") || channel_n(&lower, "9", "nine") {
        return Some(known("nine", "Nine"));
    }
    if number(&lower, "10")
        || lower == "ten"
        || ["bold", "peach", "shake", "comedy", "drama"]
            .iter()
            .any(|s| lower.strip_prefix("ten ").is_some_and(|r| word(r, s)))
        || channel_n(&lower, "10", "ten")
        || word(&lower, "nickelodeon")
        || lower.starts_with("nick jr")
    {
        return Some(known("ten", "10"));
    }
    if acronym("abc") {
        return Some(known("abc", "ABC"));
    }
    if acronym("sbs") || word(&lower, "nitv") {
        return Some(known("sbs", "SBS"));
    }
    None
}

/// The network an i.mjh.nz stream id names: `10-…`, `9…`, `7…`, `sbs-…`, `abc-…`, or a FAST
/// channel (`…-fast`). Other playlists: nothing.
fn by_stream(url: &str) -> Option<Derived> {
    if !is_mjh(url) {
        return None;
    }
    let url = url.split('|').next().unwrap_or("").trim().to_lowercase();
    let file = url.split(['?', '#']).next()?.rsplit('/').next()?;
    let id = file.strip_suffix(".m3u8").unwrap_or(file);
    if number(id, "7") || word(id, "seven") {
        return Some(known("seven", "Seven"));
    }
    if number(id, "9") || word(id, "nine") {
        return Some(known("nine", "Nine"));
    }
    if number(id, "10") || word(id, "ten") {
        return Some(known("ten", "10"));
    }
    if word(id, "abc") {
        return Some(known("abc", "ABC"));
    }
    if word(id, "sbs") || word(id, "nitv") {
        return Some(known("sbs", "SBS"));
    }
    if id.ends_with("-fast") {
        return Some(known("fast", "FAST channels"));
    }
    None
}

/// Where a network stands for sorting: the Australian ones in their usual order, then others by
/// name, "Your channels" last.
fn rank(key: &str, name: &str) -> (u8, usize, String) {
    if let Some(i) = ORDER.iter().position(|k| *k == key) {
        (0, i, String::new())
    } else if key == YOUR_CHANNELS {
        (2, 0, String::new())
    } else {
        (1, 0, name.to_lowercase())
    }
}

/// What a channel carries about its network.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChannelNetwork {
    pub id: String,
    pub name: String,
    /// `#rrggbb`; none means the viewer's accent colour.
    pub colour: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSummary {
    pub id: String,
    pub name: String,
    pub colour: Option<String>,
    /// The logo of the network's lead channel (use it with `logoChannelId`: `/channels/:id/logo`).
    pub logo: Option<String>,
    #[serde(serialize_with = "ser_opt_id")]
    pub logo_channel_id: Option<i64>,
    pub channel_count: usize,
    pub on_now_count: usize,
    /// Pictures of what is on now (programme icons), a few of them.
    pub thumbs: Vec<String>,
    /// The logo address a colour has yet to be worked out from (not on the wire).
    #[serde(skip)]
    pub colour_pending: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelNowNext {
    #[serde(flatten)]
    pub channel: Channel,
    pub now: Option<crate::model::Programme>,
    pub next: Option<crate::model::Programme>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkDetail {
    #[serde(flatten)]
    pub network: NetworkSummary,
    pub channels: Vec<ChannelNowNext>,
    /// How many channels match (all of them on one page, or more pages to fetch).
    pub total: usize,
    /// The network's categories, most channels first.
    pub categories: Vec<CategoryCount>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CategoryCount {
    pub name: String,
    pub count: usize,
}

/// Which channels of a list, and how many: a category, words in the name, favourites only, and
/// a page (`limit` 0: all of them).
#[derive(Debug, Clone, Default)]
pub struct ChannelPage {
    pub category: Option<String>,
    pub q: Option<String>,
    pub favourites: bool,
    pub network: Option<String>,
    pub offset: usize,
    pub limit: usize,
}

impl ChannelPage {
    pub fn keeps(&self, c: &Channel) -> bool {
        if self.favourites && !c.favourite {
            return false;
        }
        if let Some(n) = self.network.as_deref().filter(|n| !n.is_empty()) {
            if c.network.as_ref().map(|x| x.id.as_str()) != Some(n) {
                return false;
            }
        }
        let cat = self.category.as_deref().filter(|c| !c.is_empty());
        if let Some(cat) = cat {
            if !c.categories.iter().any(|x| x.eq_ignore_ascii_case(cat)) {
                return false;
            }
        }
        // Geo-blocked feeds only when asked for (or kept as a favourite).
        if c.geo_blocked
            && !c.favourite
            && !cat.is_some_and(|x| x.eq_ignore_ascii_case(GEO_BLOCKED))
        {
            return false;
        }
        if let Some(q) = self.q.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
            let name = c.name.to_lowercase();
            let q = q.to_lowercase();
            if !(q.split_whitespace().all(|w| name.contains(w)) || c.number == q) {
                return false;
            }
        }
        true
    }

    pub fn slice<T>(&self, v: Vec<T>) -> Vec<T> {
        if self.limit == 0 {
            return v.into_iter().skip(self.offset).collect();
        }
        v.into_iter().skip(self.offset).take(self.limit).collect()
    }
}

/// Channels in the networks' order (the Australian networks, then each playlist by name, your
/// own channels last), and by number within each: every playlist has a channel 1.
pub fn sort_by_network(chans: &mut [Channel]) {
    let num = |c: &Channel| -> (u64, u64, String) {
        let mut parts = c
            .number
            .split(['.', '-'])
            .map(|p| p.trim().parse::<u64>().unwrap_or(u64::MAX));
        (
            parts.next().unwrap_or(u64::MAX),
            parts.next().unwrap_or(0),
            c.name.to_lowercase(),
        )
    };
    chans.sort_by_cached_key(|c| {
        let (k, n) = c
            .network
            .as_ref()
            .map(|n| (n.id.as_str(), n.name.as_str()))
            .unwrap_or(("other", "Other"));
        (rank(k, n), k.to_string(), num(c))
    });
}

/// How much a tuner's own channel numbers are worth keeping: an antenna's are the broadcast
/// numbers, your own channels' are the ones you gave them, i.mjh.nz's are the free-to-air numbers.
/// None for every other playlist (they number from 1, and the networks' apps by their own list).
fn number_rank(kind: &str, name: &str, stream_urls: &mut dyn Iterator<Item = &str>) -> Option<u8> {
    let n = name.to_lowercase();
    if kind == "hdhomerun" && by_name(name).is_none() {
        Some(0)
    } else if kind == "virtual" {
        Some(1)
    } else if n.contains("tunarr") || n.contains("tachyon") {
        Some(2)
    } else if stream_urls.take(20).any(is_mjh) {
        Some(3)
    } else {
        None
    }
}

/// One channel as numbering needs it: (id, tuner id, its own number, name, stream address).
pub type NumberingRow = (i64, i64, String, String, String);

/// The number each channel is shown with, where it differs from its own. An antenna, your own
/// channels and i.mjh.nz keep their numbers where no one kept before them has it (a lineup that
/// is mostly someone else's numbers, like a second i.mjh.nz city, keeps none). Every other tuner gets a block of its own from 1000, in tuner
/// order (7plus 1001-1054, Pluto TV 2001-4674, ...), its channels in their own order within it.
pub fn plan_numbers(
    tuners: &[(i64, String, String)],
    chans: &[NumberingRow],
) -> HashMap<i64, String> {
    let mut by_tuner: BTreeMap<i64, Vec<&NumberingRow>> = BTreeMap::new();
    for c in chans {
        by_tuner.entry(c.1).or_default().push(c);
    }
    let key = |c: &NumberingRow| -> (u64, u64, String, i64) {
        let mut p =
            c.2.split(['.', '-'])
                .map(|x| x.trim().parse::<u64>().unwrap_or(u64::MAX));
        (
            p.next().unwrap_or(u64::MAX),
            p.next().unwrap_or(0),
            c.3.to_lowercase(),
            c.0,
        )
    };
    // the keepers, best first, each keeping its numbers if no keeper before it has one of them
    let mut keepers: Vec<(u8, i64)> = tuners
        .iter()
        .filter_map(|(tid, name, kind)| {
            let list = by_tuner.get(tid)?;
            number_rank(kind, name, &mut list.iter().map(|c| c.4.as_str())).map(|r| (r, *tid))
        })
        .collect();
    keepers.sort();
    let mut taken: std::collections::HashSet<String> = Default::default();
    let mut kept: std::collections::HashSet<i64> = Default::default();
    for (_, tid) in keepers {
        let list = &by_tuner[&tid];
        let clash = list.iter().filter(|c| taken.contains(c.2.trim())).count();
        // mostly someone else's numbers (a second i.mjh.nz city): the whole lineup gets a block
        if clash * 2 > list.len() {
            continue;
        }
        // the broadcasters' own channels first: a FAST channel i.mjh.nz numbered 71 gives way to
        // Seven, and a regional one ("Channel 9 (Northern Rivers)") to the main one
        let mut order: Vec<&&NumberingRow> = list.iter().collect();
        order.sort_by_key(|c| (c.3.contains('('), by_name(&c.3).is_none(), c.0));
        for c in order {
            if taken.insert(c.2.trim().to_string()) {
                kept.insert(c.0);
            }
        }
    }
    // what's left (other playlists, and a kept lineup's clashes) gets blocks, tuner by tuner
    for list in by_tuner.values_mut() {
        list.retain(|c| !kept.contains(&c.0));
    }
    let mut out = HashMap::new();
    let mut base: u64 = 1000;
    for (tid, _, _) in tuners {
        let Some(list) = by_tuner.get_mut(tid).filter(|l| !l.is_empty()) else {
            continue;
        };
        list.sort_by_cached_key(|c| key(c));
        let n = list.len() as u64;
        // clear of the numbers kept above
        while (base + 1..=base + n).any(|x| taken.contains(&x.to_string())) {
            base += 1000;
        }
        for (i, c) in list.iter().enumerate() {
            out.insert(c.0, (base + 1 + i as u64).to_string());
        }
        // the next block starts at the next thousand after this one, with room to grow
        base = (base + n + 1).div_ceil(1000) * 1000 + 1000;
    }
    out
}

/// Countries a feed can be for: code, name, the language it is in (none where that's unclear).
const REGIONS: &[(&str, &str, Option<&str>)] = &[
    ("US", "United States", Some("en")),
    ("GB", "United Kingdom", Some("en")),
    ("UK", "United Kingdom", Some("en")),
    ("CA", "Canada", Some("en")),
    ("AU", "Australia", Some("en")),
    ("NZ", "New Zealand", Some("en")),
    ("IE", "Ireland", Some("en")),
    ("ZA", "South Africa", Some("en")),
    ("BR", "Brazil", Some("pt")),
    ("PT", "Portugal", Some("pt")),
    ("MX", "Mexico", Some("es")),
    ("ES", "Spain", Some("es")),
    ("AR", "Argentina", Some("es")),
    ("CO", "Colombia", Some("es")),
    ("CL", "Chile", Some("es")),
    ("PE", "Peru", Some("es")),
    ("VE", "Venezuela", Some("es")),
    ("LATAM", "Latin America", Some("es")),
    ("FR", "France", Some("fr")),
    ("DE", "Germany", Some("de")),
    ("AT", "Austria", Some("de")),
    ("CH", "Switzerland", None),
    ("IT", "Italy", Some("it")),
    ("NL", "Netherlands", Some("nl")),
    ("BE", "Belgium", None),
    ("SE", "Sweden", Some("sv")),
    ("NO", "Norway", Some("no")),
    ("DK", "Denmark", Some("da")),
    ("FI", "Finland", Some("fi")),
    ("PL", "Poland", Some("pl")),
    ("TR", "Turkey", Some("tr")),
    ("GR", "Greece", Some("el")),
    ("RU", "Russia", Some("ru")),
    ("UA", "Ukraine", Some("uk")),
    ("IL", "Israel", Some("he")),
    ("JP", "Japan", Some("ja")),
    ("KR", "South Korea", Some("ko")),
    ("CN", "China", Some("zh")),
    ("TW", "Taiwan", Some("zh")),
    ("HK", "Hong Kong", Some("zh")),
    ("IN", "India", None),
    ("SA", "Saudi Arabia", Some("ar")),
    ("AE", "United Arab Emirates", Some("ar")),
    ("EG", "Egypt", Some("ar")),
];

/// Which country a feed is for and the language that suggests, from its playlist id
/// (`ComedyCentralSouthPark.us@BR`: the Brazil feed of a US channel; `BBCNews.uk`) or a group
/// named for a country (Pluto TV's "Brazil").
pub fn region(
    source_key: Option<&str>,
    group: Option<&str>,
) -> Option<(&'static str, Option<&'static str>)> {
    let by_code = |c: &str| {
        let c = c.to_ascii_uppercase();
        REGIONS.iter().find(|r| r.0 == c).map(|r| (r.1, r.2))
    };
    if let Some(k) = source_key {
        let (base, feed) = k.split_once('@').unwrap_or((k, ""));
        // a feed named for a country (not SD/HD/East)
        if (feed.len() == 2 && feed.chars().all(|c| c.is_ascii_uppercase()))
            || feed.eq_ignore_ascii_case("latam")
        {
            if let Some(r) = by_code(feed) {
                return Some(r);
            }
        }
        if let Some((_, cc)) = base.rsplit_once('.') {
            if cc.len() == 2 && cc.chars().all(|c| c.is_ascii_lowercase()) {
                if let Some(r) = by_code(cc) {
                    return Some(r);
                }
            }
        }
    }
    let g = group?.trim();
    REGIONS
        .iter()
        .find(|r| r.1.eq_ignore_ascii_case(g))
        .map(|r| (r.1, r.2))
}

/// How many channels carry each category, most first (ties by name).
pub fn category_counts(chans: &[Channel]) -> Vec<CategoryCount> {
    let mut m: HashMap<String, usize> = HashMap::new();
    for c in chans {
        for cat in &c.categories {
            *m.entry(cat.clone()).or_default() += 1;
        }
    }
    let mut v: Vec<CategoryCount> = m
        .into_iter()
        .map(|(name, count)| CategoryCount { name, count })
        .collect();
    v.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    // Geo-blocked is a different kind of category: always the last one.
    if let Some(i) = v.iter().position(|c| c.name == GEO_BLOCKED) {
        let g = v.remove(i);
        v.push(g);
    }
    v
}

#[derive(Debug, Clone, Default, sqlx::FromRow)]
struct Meta {
    key: String,
    name: Option<String>,
    colour: Option<String>,
    logo_colour: Option<String>,
    logo_source: Option<String>,
}

/// Everything needed to place channels in networks.
struct Resolver {
    tuners: HashMap<i64, (String, String)>,
    overrides: HashMap<i64, String>,
    meta: HashMap<String, Meta>,
    numbers: Arc<HashMap<i64, String>>,
    /// The country this server is in (`home_country`).
    home: Option<&'static str>,
}

impl Resolver {
    /// (network key, derived name) of a channel.
    fn place(&self, c: &Channel) -> (String, String) {
        if let Some(k) = self.overrides.get(&c.id) {
            let n = self
                .meta
                .get(k)
                .and_then(|m| m.name.clone())
                .unwrap_or_else(|| k.clone());
            return (k.clone(), n);
        }
        let (tn, tk) = self
            .tuners
            .get(&c.tuner_id)
            .cloned()
            .unwrap_or((c.tuner_name.clone(), String::new()));
        let d = derive_with_stream(&c.name, c.group_title.as_deref(), &tn, &tk, &c.stream_url);
        (d.key, d.name)
    }

    fn name(&self, key: &str, derived: &str) -> String {
        self.meta
            .get(key)
            .and_then(|m| m.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| derived.to_string())
    }

    /// Admin colour, else the fixed one, else the one from the logo (when it is for this logo).
    fn colour(&self, key: &str, logo: Option<&str>) -> Option<String> {
        let m = self.meta.get(key);
        m.and_then(|m| m.colour.clone())
            .or_else(|| fixed_colour(key).map(str::to_owned))
            .or_else(|| {
                m.and_then(|m| {
                    (m.logo_source.as_deref() == logo && logo.is_some())
                        .then(|| m.logo_colour.clone())
                        .flatten()
                })
            })
    }
}

impl LiveTv {
    async fn resolver(&self) -> Result<Resolver, LiveTvError> {
        let pool = &self.core.store.pool;
        let tuners: Vec<(i64, String, String)> =
            sqlx::query_as("SELECT id, name, kind FROM tv_tuners")
                .fetch_all(pool)
                .await?;
        let overrides: Vec<(i64, String)> =
            sqlx::query_as("SELECT channel_id, network_key FROM tv_channel_networks")
                .fetch_all(pool)
                .await?;
        let meta: Vec<Meta> =
            sqlx::query_as("SELECT key, name, colour, logo_colour, logo_source FROM tv_networks")
                .fetch_all(pool)
                .await?;
        let numbers = self.display_numbers(&tuners).await?;
        let setting: Option<String> =
            sqlx::query_scalar("SELECT value #>> '{}' FROM settings WHERE key = 'livetv.country'")
                .fetch_optional(pool)
                .await
                .ok()
                .flatten();
        let named: Vec<(String, String)> = tuners
            .iter()
            .map(|(_, n, k)| (n.clone(), k.clone()))
            .collect();
        let home = home_country(setting.as_deref(), &named);
        Ok(Resolver {
            tuners: tuners.into_iter().map(|(i, n, k)| (i, (n, k))).collect(),
            overrides: overrides.into_iter().collect(),
            meta: meta.into_iter().map(|m| (m.key.clone(), m)).collect(),
            numbers,
            home,
        })
    }

    /// The numbers channels are shown with (`plan_numbers`), worked out at most once a minute.
    async fn display_numbers(
        &self,
        tuners: &[(i64, String, String)],
    ) -> Result<Arc<HashMap<i64, String>>, LiveTvError> {
        if let Some((at, m)) = self.core.numbers.lock().unwrap().as_ref() {
            if at.elapsed() < std::time::Duration::from_secs(60) {
                return Ok(m.clone());
            }
        }
        let rows: Vec<NumberingRow> =
            sqlx::query_as("SELECT id, tuner_id, number, name, stream_url FROM tv_channels")
                .fetch_all(&self.core.store.pool)
                .await?;
        let mut tuners = tuners.to_vec();
        tuners.sort_by_key(|t| t.0);
        let m = Arc::new(plan_numbers(&tuners, &rows));
        *self.core.numbers.lock().unwrap() = Some((std::time::Instant::now(), m.clone()));
        Ok(m)
    }

    /// Fills in `network` on each channel.
    pub(crate) async fn attach_networks(&self, chans: &mut [Channel]) -> Result<(), LiveTvError> {
        let r = self.resolver().await?;
        for c in chans {
            let (key, derived) = r.place(c);
            let colour = r
                .colour(&key, c.logo.as_deref())
                .or_else(|| r.meta.get(&key).and_then(|m| m.logo_colour.clone()));
            c.network = Some(ChannelNetwork {
                name: r.name(&key, &derived),
                id: key,
                colour,
            });
            c.categories = categories(c.group_title.as_deref());
            if let Some(n) = r.numbers.get(&c.id) {
                c.number = n.clone();
            }
            if let Some((name, lang)) = region(c.source_key.as_deref(), c.group_title.as_deref()) {
                c.region = Some(name.to_string());
                c.language = lang.map(str::to_string);
            }
            mark_geo_blocked(c, r.home);
        }
        Ok(())
    }

    /// Every network with channels, in display order.
    pub async fn networks(&self, profile: i64) -> Result<Vec<NetworkSummary>, LiveTvError> {
        Ok(self
            .network_groups(profile)
            .await?
            .0
            .into_iter()
            .map(|g| g.0)
            .collect())
    }

    /// Every network with a shelf's worth of its channels: those on now with a picture first,
    /// then on now, then the rest, each in channel order.
    pub async fn networks_with_preview(
        &self,
        profile: i64,
        per: usize,
    ) -> Result<Vec<(NetworkSummary, Vec<ChannelNowNext>)>, LiveTvError> {
        let (groups, nn) = self.network_groups(profile).await?;
        if per == 0 {
            return Ok(groups.into_iter().map(|(s, _)| (s, vec![])).collect());
        }
        Ok(groups
            .into_iter()
            .map(|(summary, chans)| {
                let mut v: Vec<ChannelNowNext> = chans
                    .into_iter()
                    .filter(|c| !c.geo_blocked || c.favourite)
                    .map(|c| ChannelNowNext {
                        now: nn.get(&c.id).and_then(|n| n.now.clone()),
                        next: nn.get(&c.id).and_then(|n| n.next.clone()),
                        channel: c,
                    })
                    .collect();
                // stable: channel order within each rank
                v.sort_by_key(|c| match &c.now {
                    Some(p) if p.icon.as_deref().is_some_and(|i| !i.is_empty()) => 0,
                    Some(_) => 1,
                    None => 2,
                });
                v.truncate(per);
                (summary, v)
            })
            .collect())
    }

    /// A network and its channels with what is on now and next: a page of them, narrowed to a
    /// category or a search when asked, with the categories it has and how many each.
    pub async fn network(
        &self,
        profile: i64,
        id: &str,
        page: &ChannelPage,
    ) -> Result<NetworkDetail, LiveTvError> {
        let (groups, nn) = self.network_groups(profile).await?;
        let (network, chans) = groups
            .into_iter()
            .find(|g| g.0.id == id)
            .ok_or(LiveTvError::NotFound("network"))?;
        let cats = category_counts(&chans);
        let chans: Vec<Channel> = chans.into_iter().filter(|c| page.keeps(c)).collect();
        let total = chans.len();
        let channels = page
            .slice(chans)
            .into_iter()
            .map(|c| ChannelNowNext {
                now: nn.get(&c.id).and_then(|n| n.now.clone()),
                next: nn.get(&c.id).and_then(|n| n.next.clone()),
                channel: c,
            })
            .collect();
        Ok(NetworkDetail {
            network,
            channels,
            total,
            categories: cats,
        })
    }

    /// The networks with their channels, and what is on now and next on every channel.
    async fn network_groups(
        &self,
        profile: i64,
    ) -> Result<(Vec<(NetworkSummary, Vec<Channel>)>, HashMap<i64, NowNext>), LiveTvError> {
        let mut chans = self.core.store.channels(profile, true).await?;
        let r = self.resolver().await?;
        let nn: HashMap<i64, NowNext> = self
            .core
            .store
            .now_next(Utc::now(), &[])
            .await?
            .into_iter()
            .map(|n| (n.channel_id, n))
            .collect();
        let mut groups: BTreeMap<String, (String, Vec<Channel>)> = BTreeMap::new();
        for mut c in chans.drain(..) {
            let (key, derived) = r.place(&c);
            c.network = Some(ChannelNetwork {
                id: key.clone(),
                name: r.name(&key, &derived),
                colour: r.colour(&key, c.logo.as_deref()),
            });
            c.categories = categories(c.group_title.as_deref());
            if let Some(n) = r.numbers.get(&c.id) {
                c.number = n.clone();
            }
            if let Some((name, lang)) = region(c.source_key.as_deref(), c.group_title.as_deref()) {
                c.region = Some(name.to_string());
                c.language = lang.map(str::to_string);
            }
            mark_geo_blocked(&mut c, r.home);
            groups
                .entry(key)
                .or_insert_with(|| (derived, Vec::new()))
                .1
                .push(c);
        }
        let mut out: Vec<_> = groups
            .into_iter()
            .map(|(key, (derived, chans))| {
                let name = r.name(&key, &derived);
                let want = norm_name(&name);
                // a broadcaster can wear its main channel's logo; a shelf of assorted channels (FAST,
                // "Your channels", a playlist group) would only wear one of them, so it has none
                let lead = chans
                    .iter()
                    .find(|c| c.logo.is_some() && norm_name(&c.name) == want)
                    .or_else(|| {
                        chans
                            .iter()
                            .find(|c| c.logo.is_some())
                            .filter(|_| ORDER.contains(&key.as_str()))
                    });
                let logo = lead.and_then(|c| c.logo.clone());
                let colour = r.colour(&key, logo.as_deref());
                let colour_pending = (colour.is_none() && key != YOUR_CHANNELS)
                    .then(|| {
                        logo.clone()
                            .filter(|l| l.starts_with("http://") || l.starts_with("https://"))
                    })
                    .flatten();
                let live: Vec<_> = chans
                    .iter()
                    .filter_map(|c| nn.get(&c.id).and_then(|n| n.now.as_ref()))
                    .collect();
                let thumbs = live
                    .iter()
                    .filter_map(|p| p.icon.clone())
                    .filter(|i| !i.is_empty())
                    .take(3)
                    .collect();
                let summary = NetworkSummary {
                    id: key,
                    name,
                    colour,
                    logo,
                    logo_channel_id: lead.map(|c| c.id),
                    channel_count: chans.len(),
                    on_now_count: live.len(),
                    thumbs,
                    colour_pending,
                };
                (summary, chans)
            })
            .collect();
        out.sort_by_key(|g| rank(&g.0.id, &g.0.name));
        Ok((out, nn))
    }

    /// Keeps the colour worked out from a network's logo.
    pub async fn set_network_logo_colour(
        &self,
        key: &str,
        source: &str,
        colour: &str,
    ) -> Result<(), LiveTvError> {
        let _forget = self.forget_channels_after();
        sqlx::query(
            "INSERT INTO tv_networks (key, logo_colour, logo_source) VALUES ($1,$2,$3) \
             ON CONFLICT (key) DO UPDATE SET logo_colour = EXCLUDED.logo_colour, logo_source = EXCLUDED.logo_source",
        )
        .bind(key)
        .bind(colour)
        .bind(source)
        .execute(&self.core.store.pool)
        .await?;
        Ok(())
    }

    /// Admin: puts a channel in the network called `network` (created if new), or back to the derived one with `None`.
    pub async fn set_channel_network(
        &self,
        channel: i64,
        network: Option<&str>,
    ) -> Result<(), LiveTvError> {
        let _forget = self.forget_channels_after();
        let pool = &self.core.store.pool;
        let Some(name) = network.map(str::trim).filter(|n| !n.is_empty()) else {
            sqlx::query("DELETE FROM tv_channel_networks WHERE channel_id = $1")
                .bind(channel)
                .execute(pool)
                .await?;
            return Ok(());
        };
        if name.chars().count() > 60 {
            return Err(LiveTvError::Invalid(
                "a network name is at most 60 characters".into(),
            ));
        }
        let key = slug(name);
        // A name that matches an existing network's id joins it as it is; otherwise the name is kept.
        sqlx::query(
            "INSERT INTO tv_networks (key, name) VALUES ($1,$2) ON CONFLICT (key) DO NOTHING",
        )
        .bind(&key)
        .bind(name)
        .execute(pool)
        .await?;
        let done = sqlx::query("INSERT INTO tv_channel_networks (channel_id, network_key) VALUES ($1,$2) ON CONFLICT (channel_id) DO UPDATE SET network_key = EXCLUDED.network_key, updated_at = now()")
            .bind(channel)
            .bind(&key)
            .execute(pool)
            .await;
        match done {
            Err(sqlx::Error::Database(e)) if e.is_foreign_key_violation() => {
                Err(LiveTvError::NotFound("channel"))
            }
            r => r.map(|_| ()).map_err(Into::into),
        }
    }

    /// Admin: renames and recolours a network. `None` leaves a field alone; `Some(None)` clears it.
    pub async fn update_network(
        &self,
        id: &str,
        name: Option<Option<String>>,
        colour: Option<Option<String>>,
    ) -> Result<(), LiveTvError> {
        let _forget = self.forget_channels_after();
        let name = name.map(|n| n.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()));
        if name
            .as_ref()
            .and_then(|n| n.as_ref())
            .is_some_and(|n| n.chars().count() > 60)
        {
            return Err(LiveTvError::Invalid(
                "a network name is at most 60 characters".into(),
            ));
        }
        let colour = match colour {
            Some(Some(c)) => {
                let c = c.trim().to_lowercase();
                if c.len() != 7
                    || !c.starts_with('#')
                    || !c[1..].chars().all(|d| d.is_ascii_hexdigit())
                {
                    return Err(LiveTvError::Invalid("colour must look like #d80018".into()));
                }
                Some(Some(c))
            }
            other => other,
        };
        if !self.networks_all().await?.iter().any(|k| k == id) {
            return Err(LiveTvError::NotFound("network"));
        }
        let pool = &self.core.store.pool;
        sqlx::query("INSERT INTO tv_networks (key) VALUES ($1) ON CONFLICT (key) DO NOTHING")
            .bind(id)
            .execute(pool)
            .await?;
        if let Some(n) = name {
            sqlx::query("UPDATE tv_networks SET name = $2, updated_at = now() WHERE key = $1")
                .bind(id)
                .bind(n)
                .execute(pool)
                .await?;
        }
        if let Some(c) = colour {
            sqlx::query("UPDATE tv_networks SET colour = $2, updated_at = now() WHERE key = $1")
                .bind(id)
                .bind(c)
                .execute(pool)
                .await?;
        }
        Ok(())
    }

    /// Ids of every network that has a channel (disabled ones too).
    async fn networks_all(&self) -> Result<Vec<String>, LiveTvError> {
        let mut chans = self.core.store.channels(0, false).await?;
        let r = self.resolver().await?;
        chans.iter_mut().for_each(|c| c.network = None);
        Ok(chans
            .iter()
            .map(|c| r.place(c).0)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(name: &str) -> String {
        derive(name, None, "HDHomeRun", "hdhomerun").key
    }

    #[test]
    fn australian_networks_by_name() {
        for n in [
            "7",
            "7two",
            "7mate",
            "7flix",
            "7Bravo",
            "7AFL",
            "7plus FAST Cricket",
            "Seven",
            "Channel 7",
            "7 (Regional)",
        ] {
            assert_eq!(d(n), "seven", "{n}");
        }
        for n in [
            "Channel 9",
            "9Gem",
            "9Go!",
            "9Life",
            "9Rush",
            "9Crime",
            "9Now",
            "Nine",
            "Channel 9 (Newcastle)",
            "9HD",
        ] {
            assert_eq!(d(n), "nine", "{n}");
        }
        for n in [
            "10",
            "10 Comedy",
            "10 Drama",
            "Nickelodeon",
            "10 Peach",
            "10 Bold",
            "Channel 10",
            "Ten",
            "10 HD (Brisbane)",
        ] {
            assert_eq!(d(n), "ten", "{n}");
        }
        for n in [
            "ABC",
            "ABC Kids",
            "ABC ME",
            "ABC News",
            "ABCNews",
            "ABC TV Plus (Perth)",
        ] {
            assert_eq!(d(n), "abc", "{n}");
        }
        for n in [
            "SBS",
            "SBS Viceland",
            "SBS World Movies",
            "SBS Food",
            "NITV",
            "SBSHD",
        ] {
            assert_eq!(d(n), "sbs", "{n}");
        }
    }

    #[test]
    fn near_misses_stay_out() {
        // a playlist's group is a category, not a network
        assert_eq!(derive("90s Rock", Some("Music"), "x", "m3u").key, "x");
        assert_eq!(derive("100 Hits", None, "Foxtel", "m3u").key, "foxtel");
        assert_eq!(derive("Ninety", None, "Foxtel", "m3u").key, "foxtel");
        assert_eq!(derive("Abcdef", None, "Foxtel", "m3u").key, "foxtel");
        assert_eq!(
            derive("Tennis Channel", None, "Foxtel", "m3u").key,
            "foxtel"
        );
    }

    #[test]
    fn network_apps_and_iptv_streams() {
        // FAST channels on a network's own tuner join that network
        assert_eq!(
            derive("Surveillance Central", None, "7plus", "hdhomerun").key,
            "seven"
        );
        assert_eq!(
            derive("Jamie Oliver", None, "10 Play", "hdhomerun").key,
            "ten"
        );
        assert_eq!(
            derive("Married at First Sight", None, "9Now", "hdhomerun").key,
            "nine"
        );
        // i.mjh.nz names its streams by network
        let m = |name: &str, url: &str| {
            derive_with_stream(
                name,
                Some("Au"),
                "Free-to-air (i.mjh.nz Sydney)",
                "m3u",
                url,
            )
            .key
        };
        assert_eq!(
            m(
                "Shockwave",
                "https://i.mjh.nz/.r/10-shockwave.m3u8|User-Agent=x"
            ),
            "ten"
        );
        assert_eq!(m("Insight", "https://i.mjh.nz/.r/sbs-sb02.m3u8"), "sbs");
        assert_eq!(m("ABC TV", "https://c.mjh.nz/abc-nsw.m3u8"), "abc");
        assert_eq!(
            m(
                "Mystery",
                "https://i.mjh.nz/.r/9mysteryparanormal-fast.m3u8"
            ),
            "nine"
        );
        assert_eq!(
            m("Water Rats", "https://i.mjh.nz/.r/waterrats-fast.m3u8"),
            "fast"
        );
        assert_eq!(
            m("Sky Racing #2", "https://i.mjh.nz/.r/sky-racing-2.m3u8"),
            "more"
        );
        assert_eq!(
            derive_with_stream(
                "DW English",
                Some("World"),
                "x",
                "m3u",
                "https://i.mjh.nz/.r/dw.m3u8"
            )
            .key,
            "world"
        );
        // other hosts are not read
        assert_eq!(
            derive_with_stream(
                "Shockwave",
                Some("Pay TV"),
                "x",
                "m3u",
                "https://example.com/10-shockwave.m3u8"
            )
            .key,
            "x"
        );
        // a tuner named for no network changes nothing
        assert_eq!(
            derive("Some Channel", None, "HDHomeRun", "hdhomerun").key,
            "hdhomerun"
        );
    }

    #[test]
    fn own_channels_and_fallbacks() {
        assert_eq!(
            derive("Tunarr Sitcoms", None, "Tunarr", "m3u").key,
            YOUR_CHANNELS
        );
        assert_eq!(
            derive("Seven", None, "Tachyon channels", "virtual").key,
            YOUR_CHANNELS
        );
        let g = derive("Some Channel", Some(" Movies "), "Pay TV", "m3u");
        assert_eq!((g.key.as_str(), g.name.as_str()), ("pay-tv", "Pay TV"));
        assert_eq!(derive("Some Channel", None, "Pay TV", "m3u").name, "Pay TV");
        assert_eq!(derive("Some Channel", None, "", "m3u").key, "other");
    }

    #[test]
    fn world_playlists_keep_to_themselves() {
        // a 17,000-channel IPTV.org list: one network, whatever its names and groups say
        for (n, g) in [
            ("ABC 7 Chicago", "News"),
            ("Nine Live", "Entertainment"),
            ("SBS Turk", "General"),
            ("7 Gold", "Animation;Classic;Entertainment"),
            ("Ten Sports", "Sports"),
        ] {
            let d = derive_with_stream(n, Some(g), "IPTV.org", "m3u", "http://h/x.m3u8");
            assert_eq!(
                (d.key.as_str(), d.name.as_str()),
                ("iptv-org", "IPTV.org"),
                "{n}"
            );
        }
        assert_eq!(
            derive("Pluto TV Action", Some("Movies"), "PlutoTV", "m3u").key,
            "plutotv"
        );
        // an antenna in Australia still finds the networks
        assert_eq!(derive("ABC TV", None, "HDHomeRun", "hdhomerun").key, "abc");
    }

    #[test]
    fn channels_go_network_by_network_then_by_number() {
        let ch = |id: i64, number: &str, net: &str, name: &str| Channel {
            id,
            tuner_id: 1,
            tuner_name: String::new(),
            number: number.into(),
            name: format!("c{id}"),
            logo: None,
            hd: false,
            group_title: None,
            enabled: true,
            favourite: false,
            stream_url: String::new(),
            drm: false,
            video_codec: None,
            audio_codec: None,
            network: Some(ChannelNetwork {
                id: net.into(),
                name: name.into(),
                colour: None,
            }),
            categories: vec![],
            source_key: None,
            region: None,
            geo_blocked: false,
            language: None,
        };
        let mut v = vec![
            ch(1, "1", "plutotv", "PlutoTV"),
            ch(2, "10", "iptv-org", "IPTV.org"),
            ch(3, "2", "iptv-org", "IPTV.org"),
            ch(4, "7", "seven", "Seven"),
            ch(5, "1", "iptv-org", "IPTV.org"),
            ch(6, "72", "seven", "Seven"),
            ch(7, "3", YOUR_CHANNELS, "Your channels"),
        ];
        sort_by_network(&mut v);
        assert_eq!(
            v.iter().map(|c| c.id).collect::<Vec<_>>(),
            [4, 6, 5, 3, 2, 1, 7]
        );
    }

    #[test]
    fn playlists_get_a_block_of_numbers_each() {
        let tuners = vec![
            (1, "Antenna".to_string(), "hdhomerun".to_string()),
            (
                2,
                "Free-to-air (i.mjh.nz Sydney)".to_string(),
                "m3u".to_string(),
            ),
            (3, "PlutoTV".to_string(), "m3u".to_string()),
            (4, "tcl".to_string(), "m3u".to_string()),
            (5, "Tachyon channels".to_string(), "virtual".to_string()),
            (6, "nzau".to_string(), "m3u".to_string()),
            (7, "7plus".to_string(), "m3u".to_string()),
        ];
        let row = |id: i64, t: i64, n: &str, url: &str| {
            (id, t, n.to_string(), format!("c{id}"), url.to_string())
        };
        let mut chans = vec![
            row(1, 1, "1", "http://hdhr/1"),
            row(2, 2, "7", "https://i.mjh.nz/.r/7.m3u8"),
            (
                4,
                2,
                "7".into(),
                "Seven".into(),
                "https://i.mjh.nz/.r/seven.m3u8".into(),
            ),
            (
                7,
                2,
                "10".into(),
                "Channel 9 (Northern Rivers)".into(),
                String::new(),
            ),
            (8, 2, "10".into(), "10".into(), String::new()),
            row(3, 6, "7", "https://i.mjh.nz/.r/7.m3u8"),
            row(5, 5, "701", "tachyon-channel://5"),
            row(6, 7, "1", "http://x/7plus/1"),
        ];
        // Pluto: 1500 channels numbered 1..; tcl repeats 114
        for i in 0..1500 {
            chans.push(row(
                100 + i,
                3,
                &(i + 1).to_string(),
                "https://jmp2.uk/plu-x.m3u8",
            ));
        }
        chans.push(row(9001, 4, "114", "https://a/x.m3u8"));
        chans.push(row(9002, 4, "114", "https://a/y.m3u8"));
        chans.push(row(9003, 4, "2", "https://a/z.m3u8"));
        let m = plan_numbers(&tuners, &chans);
        // the antenna, the first i.mjh.nz city and your channels keep theirs
        assert!(!m.contains_key(&1) && !m.contains_key(&5));
        // two 7s in one lineup: Seven keeps it, the other goes to the lineup's own block
        assert!(!m.contains_key(&4));
        assert!(!m.contains_key(&8), "10 keeps 10; the regional Nine moves");
        assert_eq!(m[&2], "1001");
        assert_eq!(m[&7], "1002");
        // Pluto next; tcl's block starts at the next thousand after it, with room to grow
        assert_eq!(m[&100], "3001");
        assert_eq!(m[&1599], "4500");
        assert_eq!(m[&9003], "6001");
        assert_eq!(
            (m[&9001].as_str(), m[&9002].as_str()),
            ("6002", "6003"),
            "the two 114s are told apart"
        );
        // a second i.mjh.nz city with the same numbers, and the networks' apps, get blocks too
        assert_eq!(m[&3], "8001");
        assert_eq!(m[&6], "10001");
        let mut all: Vec<String> = m
            .values()
            .cloned()
            .chain(["1", "7", "10", "701"].map(String::from))
            .collect();
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), n, "no number twice");
    }

    #[test]
    fn feeds_say_where_they_are_for() {
        assert_eq!(
            region(
                Some("ComedyCentralSouthPark.us@BR"),
                Some("Animation;Comedy")
            ),
            Some(("Brazil", Some("pt")))
        );
        assert_eq!(
            region(Some("ComedyCentralSouthPark.us@LatAm"), None),
            Some(("Latin America", Some("es")))
        );
        assert_eq!(
            region(Some("SouthPark.us@CA"), None),
            Some(("Canada", Some("en")))
        );
        assert_eq!(
            region(Some("00sReplay.us@SD"), None),
            Some(("United States", Some("en"))),
            "SD is a quality, not Sudan"
        );
        assert_eq!(
            region(Some("BBCNews.uk"), None),
            Some(("United Kingdom", Some("en")))
        );
        assert_eq!(
            region(Some("60c716084d842c00085f6e64"), Some("Germany")),
            Some(("Germany", Some("de")))
        );
        assert_eq!(region(Some("x"), Some("News")), None);
        assert_eq!(region(None, None), None);
    }

    #[test]
    fn geo_blocked_feeds_hide_outside_their_country() {
        let chan = |id: i64, _tuner: i64, name: &str| Channel {
            id,
            tuner_id: 1,
            tuner_name: String::new(),
            number: id.to_string(),
            name: name.into(),
            logo: None,
            hd: false,
            group_title: None,
            enabled: true,
            favourite: false,
            stream_url: String::new(),
            drm: false,
            video_codec: None,
            audio_codec: None,
            network: None,
            categories: vec![],
            source_key: None,
            region: None,
            geo_blocked: false,
            language: None,
        };
        let mut c = chan(1, 1, "Adult Swim Rick and Morty (1080p) [Geo-blocked]");
        c.region = Some("United States".into());
        let mut au = c.clone();
        mark_geo_blocked(&mut c, Some("Australia"));
        assert!(c.geo_blocked);
        assert_eq!(c.categories, vec![GEO_BLOCKED.to_string()]);
        // in its own country it is an ordinary channel
        mark_geo_blocked(&mut au, Some("United States"));
        assert!(!au.geo_blocked);
        // hidden by default, shown under its category, kept as a favourite
        let all = ChannelPage::default();
        assert!(!all.keeps(&c));
        let geo = ChannelPage {
            category: Some("geo-blocked".into()),
            ..Default::default()
        };
        assert!(geo.keeps(&c));
        c.favourite = true;
        assert!(all.keeps(&c));
        // untagged channels are untouched
        let mut plain = chan(2, 1, "ABC News");
        mark_geo_blocked(&mut plain, None);
        assert!(!plain.geo_blocked && all.keeps(&plain));
    }

    #[test]
    fn home_country_from_setting_or_tuners() {
        assert_eq!(home_country(Some("us"), &[]), Some("United States"));
        assert_eq!(
            home_country(None, &[("Antenna".into(), "m3u".into())]),
            Some("Australia")
        );
        assert_eq!(
            home_country(None, &[("HDHomeRun".into(), "hdhomerun".into())]),
            Some("Australia")
        );
        assert_eq!(
            home_country(None, &[("iptv-org".into(), "m3u".into())]),
            None
        );
    }

    #[test]
    fn categories_split_and_skip_undefined() {
        assert_eq!(
            categories(Some("Animation;Classic; Entertainment")),
            ["Animation", "Classic", "Entertainment"]
        );
        assert_eq!(categories(Some("Undefined")), Vec::<String>::new());
        assert_eq!(categories(Some("News|news| ")), ["News"]);
        assert_eq!(categories(None), Vec::<String>::new());
    }

    #[test]
    fn slugs_and_order() {
        assert_eq!(slug("  Pay  TV! "), "pay-tv");
        assert_eq!(slug("!!!"), "other");
        let mut v = [
            ("your-channels", "Your channels"),
            ("foxtel", "Foxtel"),
            ("sbs", "SBS"),
            ("seven", "Seven"),
            ("abc", "ABC"),
        ];
        v.sort_by_key(|(k, n)| rank(k, n));
        assert_eq!(
            v.iter().map(|x| x.0).collect::<Vec<_>>(),
            ["seven", "abc", "sbs", "foxtel", "your-channels"]
        );
    }

    #[test]
    fn colour_precedence() {
        let mut meta = HashMap::new();
        meta.insert(
            "foxtel".into(),
            Meta {
                key: "foxtel".into(),
                logo_colour: Some("#112233".into()),
                logo_source: Some("http://x/l.png".into()),
                ..Default::default()
            },
        );
        meta.insert(
            "seven".into(),
            Meta {
                key: "seven".into(),
                colour: Some("#000001".into()),
                ..Default::default()
            },
        );
        let r = Resolver {
            tuners: HashMap::new(),
            overrides: HashMap::new(),
            meta,
            numbers: Default::default(),
            home: None,
        };
        assert_eq!(r.colour("seven", None).as_deref(), Some("#000001"));
        assert_eq!(r.colour("nine", None).as_deref(), Some("#3090d8"));
        assert_eq!(
            r.colour("foxtel", Some("http://x/l.png")).as_deref(),
            Some("#112233")
        );
        assert_eq!(r.colour("foxtel", Some("http://x/other.png")), None);
        assert_eq!(r.colour(YOUR_CHANNELS, None), None);
    }
}
