//! The category tree: the sheet's categories (Genres, Moods, Made in ...) with sub-categories under each, down to
//! four levels, plus Topics (every TMDB keyword the library has) and Decades (with their years).
//!
//! Nothing here is stored. A node is a path of segments joined by dots: the first is a sheet category (`action`), a
//! keyword (`kw-heist`), a decade (`d-1990s`) or a year (`y-1994`); every later one narrows it by a keyword
//! (`action.kw-heist.kw-bank-robbery`) or, under a decade, a year. A node's titles are the titles in all of its
//! segments, so a parent always includes everything under it, and a hidden parent hides its children. Children are
//! worked out on demand from what the parent's titles share (a keyword at least `MIN_TITLES` of them have, and not
//! all of them), so the tree has as many nodes as the library has keywords that co-occur, without any being listed
//! in advance. The keyword index is built with the rest of the category index and kept ten minutes with it.

use super::*;

/// A sub-category needs at least this many titles the caller can see.
pub const MIN_TITLES: usize = 5;
/// Levels: the category, then three levels of keywords.
pub const MAX_DEPTH: usize = 4;

const JUNK: [&str; 8] = [
    "woman director",
    "female director",
    "duringcreditsstinger",
    "aftercreditsstinger",
    "stinger",
    "murder",
    "based on",
    "independent film",
];

/// The same thing said two ways.
const SAME: [(&str, &str); 10] = [
    ("sci-fi", "science-fiction"),
    ("scifi", "science-fiction"),
    ("tv-movie", "tv-film"),
    ("wwii", "world-war-ii"),
    ("ww2", "world-war-ii"),
    ("world-war-2", "world-war-ii"),
    ("second-world-war", "world-war-ii"),
    ("serial-killer", "serial-killer"),
    ("alien-invasion", "alien-invasion"),
    ("coming-of-age", "coming-of-age"),
];

/// A keyword as an id fragment and a name people read, or None for the ones that are no use as a category.
pub fn kw_slug(raw: &str) -> Option<(String, String)> {
    let lower = raw.trim().to_lowercase();
    if JUNK.contains(&lower.as_str()) || lower.contains("creditsstinger") {
        return None;
    }
    let mut s = String::new();
    for c in lower.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let mut s = s.trim_matches('-').to_string();
    if s.len() < 3 || s.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return None;
    }
    if s.ends_with("ies") && s.len() > 5 {
        s.truncate(s.len() - 3);
        s.push('y');
    } else if s.ends_with('s') && !s.ends_with("ss") && !s.ends_with("us") && s.len() > 4 {
        s.pop();
    }
    if let Some((_, to)) = SAME.iter().find(|(from, _)| *from == s) {
        s = (*to).to_string();
    }
    let mut name = lower.clone();
    if let Some(first) = name.get(..1) {
        name = first.to_uppercase() + &name[1..];
    }
    Some((s, name))
}

/// What the index keeps about one keyword.
#[derive(Debug, Default)]
pub struct Slug {
    pub key: String,
    pub name: String,
    /// Positions in `Index::facets` of the titles that have it, ascending.
    pub post: Vec<u32>,
}

/// Interns the keywords of a title, returning their slug numbers.
pub fn intern(idx: &mut Index, keywords: &[String]) -> Vec<u32> {
    let mut out: Vec<u32> = vec![];
    for k in keywords {
        let Some((key, name)) = kw_slug(k) else {
            continue;
        };
        let n = match idx.slug_ix.get(&key) {
            Some(n) => *n,
            None => {
                let n = idx.slugs.len() as u32;
                idx.slug_ix.insert(key.clone(), n);
                idx.slugs.push(Slug {
                    key,
                    name,
                    post: vec![],
                });
                n
            }
        };
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// Called once the facets are all in: fills each keyword's list of titles.
pub fn finish(idx: &mut Index) {
    for (pos, f) in idx.facets.iter().enumerate() {
        for &k in &f.kw {
            idx.slugs[k as usize].post.push(pos as u32);
        }
    }
}

#[derive(Clone, Copy)]
enum Seg {
    Cat(&'static Category),
    Kw(u32),
    Decade(i32),
    Year(i32),
}

fn parse_seg(idx: &Index, s: &str, root: bool) -> Option<Seg> {
    if let Some(k) = s.strip_prefix("kw-") {
        return idx.slug_ix.get(k).map(|n| Seg::Kw(*n));
    }
    if let Some(y) = s.strip_prefix("y-") {
        return y
            .parse()
            .ok()
            .filter(|y| (1850..2200).contains(y))
            .map(Seg::Year);
    }
    if let Some(d) = s.strip_prefix("d-").and_then(|d| d.strip_suffix('s')) {
        return d
            .parse()
            .ok()
            .filter(|d: &i32| root && d % 10 == 0 && (1850..2200).contains(d))
            .map(Seg::Decade);
    }
    if root {
        return by_id(s).map(Seg::Cat);
    }
    None
}

fn parse(idx: &Index, id: &str) -> Option<Vec<Seg>> {
    let mut out = vec![];
    for (i, s) in id.split('.').enumerate() {
        out.push(parse_seg(idx, s, i == 0)?);
    }
    (!out.is_empty() && out.len() <= MAX_DEPTH).then_some(out)
}

fn seg_name(idx: &Index, s: Seg) -> String {
    match s {
        Seg::Cat(c) => c.name.to_string(),
        Seg::Kw(n) => idx.slugs[n as usize].name.clone(),
        Seg::Decade(d) => format!("{d}s"),
        Seg::Year(y) => y.to_string(),
    }
}

fn intersect(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}

const MEMO_CAP: usize = 4000;

/// The titles (positions in `Index::facets`, ascending) in a node, all of the library's: nothing here is per profile.
/// None when the id isn't a node.
pub fn members(idx: &Index, id: &str) -> Option<Arc<Vec<u32>>> {
    if let Some(m) = idx.memo.lock().unwrap().get(id) {
        return Some(m.clone());
    }
    let segs = parse(idx, id)?;
    let set: Vec<u32> = if segs.len() == 1 {
        match segs[0] {
            Seg::Cat(c) => idx
                .facets
                .iter()
                .enumerate()
                .filter(|(_, f)| c.matches(f))
                .map(|(i, _)| i as u32)
                .collect(),
            Seg::Kw(n) => idx.slugs[n as usize].post.clone(),
            Seg::Decade(d) => idx
                .facets
                .iter()
                .enumerate()
                .filter(|(_, f)| f.in_years(d, d + 9))
                .map(|(i, _)| i as u32)
                .collect(),
            Seg::Year(y) => idx
                .facets
                .iter()
                .enumerate()
                .filter(|(_, f)| f.year == Some(y))
                .map(|(i, _)| i as u32)
                .collect(),
        }
    } else {
        let parent = id.rsplit_once('.')?.0;
        let up = members(idx, parent)?;
        match *segs.last()? {
            Seg::Kw(n) => intersect(&up, &idx.slugs[n as usize].post),
            Seg::Year(y) => up
                .iter()
                .copied()
                .filter(|&p| idx.facets[p as usize].year == Some(y))
                .collect(),
            _ => return None,
        }
    };
    let set = Arc::new(set);
    let mut memo = idx.memo.lock().unwrap();
    if memo.len() >= MEMO_CAP {
        memo.clear();
    }
    memo.insert(id.to_string(), set.clone());
    Some(set)
}

/// A node as the apps show it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub name: String,
    pub count: usize,
    pub has_children: bool,
    /// Names of what it sits under, outermost first (empty for a top-level one).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<String>,
    /// This one is on the profile's hide list.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Something above it is hidden, so it is too.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden_above: bool,
}

/// Does it have a level below it? Worked out from the count alone: a child needs `MIN_TITLES` titles, and a node with
/// fewer than twice that can't split into any that are narrower than it. (A "yes" can still turn out to list none.)
fn may_have_children(depth: usize, count: usize) -> bool {
    depth < MAX_DEPTH && count >= MIN_TITLES * 2
}

/// A node's name and what it sits under, or None when the id isn't a node.
pub fn describe(idx: &Index, id: &str) -> Option<(String, Vec<(String, String)>)> {
    let segs = parse(idx, id)?;
    let mut path = vec![];
    let mut prefix = String::new();
    for (i, s) in segs.iter().enumerate() {
        if i > 0 {
            prefix.push('.');
        }
        prefix.push_str(id.split('.').nth(i)?);
        if i + 1 < segs.len() {
            path.push((prefix.clone(), seg_name(idx, *s)));
        }
    }
    Some((seg_name(idx, *segs.last()?), path))
}

/// Whether a node may be hidden: a taste (a genre, a mood, a place, a topic, a decade, anything narrower), not a
/// length or a collection.
pub fn hideable_node(idx: &Index, id: &str) -> bool {
    match parse(idx, id).and_then(|s| s.first().copied()) {
        Some(Seg::Cat(c)) => hideable(c),
        Some(_) => true,
        None => false,
    }
}

pub type Visible<'a> = (&'a dyn Fn(i64) -> bool, Kind);

fn visible(idx: &Index, set: &[u32], (ok, kind): Visible) -> Vec<u32> {
    set.iter()
        .copied()
        .filter(|&p| {
            let f = &idx.facets[p as usize];
            kind.ok(f) && ok(f.id)
        })
        .collect()
}

fn tally(idx: &Index, v: &[u32]) -> HashMap<u32, usize> {
    let mut n: HashMap<u32, usize> = HashMap::new();
    for &p in v {
        for &k in &idx.facets[p as usize].kw {
            *n.entry(k).or_default() += 1;
        }
    }
    n
}

pub fn hidden_flags(hidden: &HashSet<String>, id: &str) -> (bool, bool) {
    is_hidden(hidden, id)
}

/// How many of a node's titles the caller can see.
pub fn visible_count(idx: &Index, set: &[u32], vis: Visible) -> usize {
    visible(idx, set, vis).len()
}

/// A top-level node for a sheet category, with the count already worked out.
pub fn node_for(idx: &Index, id: &str, count: usize, hidden: &HashSet<String>) -> Option<Node> {
    let (name, path) = describe(idx, id)?;
    Some(node(
        idx,
        id.into(),
        name,
        count,
        1,
        path.into_iter().map(|p| p.1).collect(),
        hidden,
    ))
}

fn is_hidden(hidden: &HashSet<String>, id: &str) -> (bool, bool) {
    let own = hidden.contains(id);
    let mut above = false;
    let mut end = 0;
    for part in id.split('.') {
        end += part.len();
        if end < id.len() && hidden.contains(&id[..end]) {
            above = true;
        }
        end += 1;
    }
    (own, above)
}

#[allow(clippy::too_many_arguments)]
fn node(
    _idx: &Index,
    id: String,
    name: String,
    count: usize,
    depth: usize,
    path: Vec<String>,
    hidden: &HashSet<String>,
) -> Node {
    let (own, above) = is_hidden(hidden, &id);
    Node {
        has_children: may_have_children(depth, count),
        id,
        name,
        count,
        path,
        hidden: own,
        hidden_above: above,
    }
}

/// What is under a node: its sub-categories (keywords at least `MIN_TITLES` of its visible titles share and not all of
/// them do), most titles first; a decade lists its years first. `offset` and `limit` page it.
pub fn children(
    idx: &Index,
    id: &str,
    vis: Visible,
    hidden: &HashSet<String>,
    offset: usize,
    limit: usize,
) -> Option<(Vec<Node>, usize)> {
    let segs = parse(idx, id)?;
    let depth = segs.len();
    if depth >= MAX_DEPTH {
        return Some((vec![], 0));
    }
    let set = members(idx, id)?;
    let v = visible(idx, &set, vis);
    let path_names: Vec<String> = {
        let mut p: Vec<String> = id
            .split('.')
            .enumerate()
            .map(|(i, _)| seg_name(idx, segs[i]))
            .collect();
        p.truncate(depth);
        p
    };
    let used: HashSet<u32> = segs
        .iter()
        .filter_map(|s| if let Seg::Kw(n) = s { Some(*n) } else { None })
        .collect();
    let mut out: Vec<Node> = vec![];
    if let Some(Seg::Decade(d)) = segs.last().filter(|_| depth == 1) {
        for y in *d..*d + 10 {
            let n = v
                .iter()
                .filter(|&&p| idx.facets[p as usize].year == Some(y))
                .count();
            if n >= 1 {
                out.push(node(
                    idx,
                    format!("{id}.y-{y}"),
                    y.to_string(),
                    n,
                    depth + 1,
                    path_names.clone(),
                    hidden,
                ));
            }
        }
        out.reverse();
    }
    let mut kws: Vec<(u32, usize)> = tally(idx, &v)
        .into_iter()
        .filter(|(k, n)| *n >= MIN_TITLES && *n < v.len() && !used.contains(k))
        .collect();
    kws.sort_by(|a, b| {
        b.1.cmp(&a.1).then_with(|| {
            idx.slugs[a.0 as usize]
                .name
                .cmp(&idx.slugs[b.0 as usize].name)
        })
    });
    out.extend(kws.into_iter().map(|(k, n)| {
        let s = &idx.slugs[k as usize];
        node(
            idx,
            format!("{id}.kw-{}", s.key),
            s.name.clone(),
            n,
            depth + 1,
            path_names.clone(),
            hidden,
        )
    }));
    let total = out.len();
    Some((out.into_iter().skip(offset).take(limit).collect(), total))
}

/// The Topics group: every keyword with enough titles, most first.
pub fn topics(idx: &Index, vis: Visible, hidden: &HashSet<String>) -> Vec<Node> {
    let all: Vec<u32> = (0..idx.facets.len() as u32).collect();
    let v = visible(idx, &all, vis);
    let mut kws: Vec<(u32, usize)> = tally(idx, &v)
        .into_iter()
        .filter(|(_, n)| *n >= MIN_TITLES)
        .collect();
    kws.sort_by(|a, b| {
        b.1.cmp(&a.1).then_with(|| {
            idx.slugs[a.0 as usize]
                .name
                .cmp(&idx.slugs[b.0 as usize].name)
        })
    });
    kws.into_iter()
        .map(|(k, n)| {
            let s = &idx.slugs[k as usize];
            node(
                idx,
                format!("kw-{}", s.key),
                s.name.clone(),
                n,
                1,
                vec![],
                hidden,
            )
        })
        .collect()
}

/// The Decades group.
pub fn decades(idx: &Index, vis: Visible, hidden: &HashSet<String>) -> Vec<Node> {
    let mut out = vec![];
    let mut d = 2020;
    while d >= 1900 {
        let n = idx
            .facets
            .iter()
            .filter(|f| kind_ok(vis.1, f) && (vis.0)(f.id) && f.in_years(d, d + 9))
            .count();
        if n >= MIN_TITLES {
            out.push(node(
                idx,
                format!("d-{d}s"),
                format!("{d}s"),
                n,
                1,
                vec![],
                hidden,
            ));
        }
        d -= 10;
    }
    out
}

fn kind_ok(k: Kind, f: &Facet) -> bool {
    k.ok(f)
}

/// How many Topics the sheet itself shows (the rest are a tap away).
pub const SHEET_TOPICS: usize = 24;

/// The two groups the sheet adds to the fixed ones, empty ones left out.
pub fn extra_groups(idx: &Index, vis: Visible) -> Vec<(Group, Vec<Node>)> {
    let none = HashSet::new();
    let mut out = vec![];
    let mut t = topics(idx, vis, &none);
    t.truncate(SHEET_TOPICS);
    if !t.is_empty() {
        out.push((Group::Topics, t));
    }
    let d = decades(idx, vis, &none);
    if !d.is_empty() {
        out.push((Group::Decades, d));
    }
    out
}

/// Names that contain `q` across every level that is searched: the sheet's categories, the Topics and the Decades, and
/// the keywords under each of the sheet's categories (so "heist" also finds "Thrillers > Heist").
pub fn search(
    idx: &Index,
    q: &str,
    vis: Visible,
    hidden: &HashSet<String>,
    limit: usize,
) -> Vec<Node> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let rank = |name: &str| -> Option<u8> {
        let n = name.to_lowercase();
        if n == q {
            Some(0)
        } else if n.starts_with(&q) {
            Some(1)
        } else if n.split_whitespace().any(|w| w.starts_with(&q)) {
            Some(2)
        } else if n.contains(&q) {
            Some(3)
        } else {
            None
        }
    };
    let mut found: Vec<(u8, usize, Node)> = vec![];
    let all: Vec<u32> = (0..idx.facets.len() as u32).collect();
    let v = visible(idx, &all, vis);
    for c in CATEGORIES.iter().filter(|c| c.group != Group::More) {
        let Some(r) = rank(c.name) else { continue };
        let Some(set) = members(idx, c.id) else {
            continue;
        };
        let n = visible(idx, &set, vis).len();
        if n > 0 {
            found.push((
                r,
                n,
                node(idx, c.id.into(), c.name.into(), n, 1, vec![], hidden),
            ));
        }
    }
    let mut matching: HashSet<u32> = HashSet::new();
    for (k, s) in idx.slugs.iter().enumerate() {
        let Some(r) = rank(&s.name) else { continue };
        matching.insert(k as u32);
        let n = s
            .post
            .iter()
            .filter(|&&p| vis.1.ok(&idx.facets[p as usize]) && (vis.0)(idx.facets[p as usize].id))
            .count();
        if n >= MIN_TITLES {
            found.push((
                r,
                n,
                node(
                    idx,
                    format!("kw-{}", s.key),
                    s.name.clone(),
                    n,
                    1,
                    vec![],
                    hidden,
                ),
            ));
        }
    }
    let _ = v;
    let mut d = 1900;
    while d <= 2020 {
        let name = format!("{d}s");
        if let Some(r) = rank(&name) {
            if let Some(dn) = decades(idx, vis, hidden)
                .into_iter()
                .find(|n| n.id == format!("d-{d}s"))
            {
                found.push((r, dn.count, dn));
            }
        }
        d += 10;
    }
    // one level down, under each sheet category
    if q.len() >= 3 && !matching.is_empty() {
        for c in CATEGORIES
            .iter()
            .filter(|c| c.group != Group::More && hideable(c))
        {
            let Some(set) = members(idx, c.id) else {
                continue;
            };
            let vv = visible(idx, &set, vis);
            let mut n: HashMap<u32, usize> = HashMap::new();
            for &p in &vv {
                for &k in &idx.facets[p as usize].kw {
                    if matching.contains(&k) {
                        *n.entry(k).or_default() += 1;
                    }
                }
            }
            for (k, cnt) in n {
                if cnt >= MIN_TITLES && cnt < vv.len() {
                    let s = &idx.slugs[k as usize];
                    let r = rank(&s.name).unwrap_or(3) + 4;
                    found.push((
                        r,
                        cnt,
                        node(
                            idx,
                            format!("{}.kw-{}", c.id, s.key),
                            s.name.clone(),
                            cnt,
                            2,
                            vec![c.name.into()],
                            hidden,
                        ),
                    ));
                }
            }
        }
    }
    found.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(b.1.cmp(&a.1))
            .then(a.2.name.cmp(&b.2.name))
    });
    found.into_iter().take(limit).map(|f| f.2).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_become_plain_slugs_and_junk_is_left_out() {
        assert_eq!(
            kw_slug("Time Travel").unwrap(),
            ("time-travel".into(), "Time travel".into())
        );
        assert_eq!(kw_slug("heists").unwrap().0, "heist");
        assert_eq!(kw_slug("comedies").unwrap().0, "comedy");
        assert_eq!(kw_slug("sci-fi").unwrap().0, "science-fiction");
        assert_eq!(kw_slug("scifi").unwrap().0, "science-fiction");
        assert_eq!(kw_slug("WWII").unwrap().0, "world-war-ii");
        assert!(kw_slug("1984").is_none());
        assert!(kw_slug("ab").is_none());
        assert!(kw_slug("aftercreditsstinger").is_none());
        assert!(kw_slug("woman director").is_none());
        assert!(kw_slug("日本").is_none());
    }

    fn small() -> Index {
        let mut idx = Index::default();
        let crime = 1 << genre_index("crime").unwrap();
        let comedy = 1 << genre_index("comedy").unwrap();
        for i in 0..40i64 {
            let mut kw = vec!["heist".to_string()];
            if i < 20 {
                kw.push("bank robbery".into());
            }
            if i < 8 {
                kw.push("vault".into());
            }
            if i % 2 == 0 {
                kw.push("friendship".into());
            }
            let kw = intern(&mut idx, &kw);
            idx.by_id.insert(i + 1, idx.facets.len());
            idx.facets.push(Facet {
                id: i + 1,
                show: i % 4 == 3,
                year: Some(1990 + (i % 20) as i32),
                genres: if i < 30 { crime } else { comedy },
                kw,
                ..Facet::default()
            });
        }
        finish(&mut idx);
        idx
    }

    fn all(_: i64) -> bool {
        true
    }

    #[test]
    fn a_parent_holds_everything_under_it() {
        let idx = small();
        let parent = members(&idx, "crime").unwrap();
        assert_eq!(parent.len(), 30);
        let child = members(&idx, "crime.kw-heist.kw-bank-robbery").unwrap();
        assert_eq!(child.len(), 20);
        assert!(child.iter().all(|p| parent.contains(p)));
        let deeper = members(&idx, "crime.kw-heist.kw-bank-robbery.kw-vault").unwrap();
        assert_eq!(deeper.len(), 8);
        assert!(members(&idx, "crime.kw-nope").is_none());
        assert!(members(&idx, "nope").is_none());
        assert!(
            members(
                &idx,
                "crime.kw-heist.kw-bank-robbery.kw-vault.kw-friendship"
            )
            .is_none(),
            "five levels is too deep"
        );
        // a keyword is its own top-level category
        assert_eq!(members(&idx, "kw-heist").unwrap().len(), 40);
    }

    #[test]
    fn children_are_narrower_big_enough_and_most_titles_first() {
        let idx = small();
        let vis: Visible = (&all, Kind::All);
        let none = HashSet::new();
        let (kids, total) = children(&idx, "crime", vis, &none, 0, 50).unwrap();
        let names: Vec<&str> = kids.iter().map(|n| n.name.as_str()).collect();
        // heist is in all 30 crime titles: not narrower, so not offered
        assert_eq!(names, ["Bank robbery", "Friendship", "Vault"], "{names:?}");
        assert_eq!(total, 3);
        assert_eq!(kids[0].id, "crime.kw-bank-robbery");
        assert_eq!(kids[0].count, 20);
        let (kids, _) = children(&idx, "crime.kw-bank-robbery", vis, &none, 0, 50).unwrap();
        assert!(kids.iter().any(|n| n.name == "Vault"), "{kids:?}");
        // fewer than five titles share it: no child
        let (kids, _) = children(&idx, "crime.kw-vault", vis, &none, 0, 50).unwrap();
        assert!(kids.iter().all(|n| n.count >= MIN_TITLES));
        // the fourth level has no more
        let deepest = "crime.kw-bank-robbery.kw-vault.kw-friendship";
        assert_eq!(children(&idx, deepest, vis, &none, 0, 5).unwrap().1, 0);
        assert!(children(&idx, &format!("{deepest}.kw-heist"), vis, &none, 0, 5).is_none());
        // the caller only counts what it can see
        let few = |id: i64| id <= 10;
        let (kids, _) = children(&idx, "crime", (&few, Kind::All), &none, 0, 50).unwrap();
        // all ten visible crime titles are in "bank robbery", so it no longer narrows anything and drops out
        assert_eq!(kids[0].name, "Vault", "{kids:?}");
        assert_eq!(kids[0].count, 8);
        assert!(kids.iter().all(|n| n.name != "Bank robbery"));
        // shows only
        let (kids, _) = children(&idx, "kw-heist", (&all, Kind::Shows), &none, 0, 50).unwrap();
        assert!(kids.iter().all(|n| n.count <= 10));
    }

    #[test]
    fn a_decade_lists_its_years_and_hiding_a_parent_marks_what_is_under_it() {
        let idx = small();
        let vis: Visible = (&all, Kind::All);
        let hidden: HashSet<String> = ["crime".to_string()].into();
        let (kids, _) = children(&idx, "d-1990s", vis, &HashSet::new(), 0, 50).unwrap();
        assert_eq!(kids[0].id, "d-1990s.y-1999", "newest year first");
        let (kids, _) = children(&idx, "crime", vis, &hidden, 0, 50).unwrap();
        assert!(kids.iter().all(|n| n.hidden_above && !n.hidden));
        assert_eq!(is_hidden(&hidden, "crime"), (true, false));
        assert_eq!(is_hidden(&hidden, "comedy.kw-heist"), (false, false));
        assert!(hideable_node(&idx, "crime.kw-heist"));
        assert!(hideable_node(&idx, "kw-heist"));
        assert!(!hideable_node(&idx, "under-90"));
    }

    #[test]
    fn search_finds_names_at_every_level() {
        let idx = small();
        let vis: Visible = (&all, Kind::All);
        let none = HashSet::new();
        let found = search(&idx, "vault", vis, &none, 20);
        let ids: Vec<&str> = found.iter().map(|n| n.id.as_str()).collect();
        assert!(ids.contains(&"kw-vault"), "{ids:?}");
        assert!(ids.contains(&"crime.kw-vault"), "{ids:?}");
        let crime = found.iter().find(|n| n.id == "crime.kw-vault").unwrap();
        assert_eq!(crime.path, ["Crime"]);
        assert!(search(&idx, "zzz", vis, &none, 20).is_empty());
    }
}
