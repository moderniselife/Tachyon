//! Second-pass title clean-up: what a title still carries after the main parser has cut the
//! technical tags off. Episode markers that slipped into the title ("Oshin 068", "#064",
//! "Ep. 43", "SP01", "Week 13"), resolution tokens ("450p"), subtitle/censorship notes,
//! "Nth Season" tails, edition tokens ("DC") and stray brackets.
//!
//! [`tidy`] reports what it removed so the parser can fill in the episode fields; the metadata
//! matcher calls [`tidy_title`] on titles stored by older parser versions.

use crate::patterns::num;
use regex::Regex;
use std::sync::LazyLock;

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).expect(concat!("bad regex ", stringify!($name))));
    };
}

re!(RE_LEAD_DATE, r"^(\d{6}|\d{8})\s+(\S.*)$");
re!(RE_TRAIL_DATE, r"^(.*\D)\s+(\d{6})$");
re!(RE_CJK_EP, r"\s*第\s*(\d{1,4})\s*[週周话話回集]\s*(?:[「『]([^」』]*)[」』])?");
re!(RE_HASH_EP, r"\s*#\s*(\d{1,4})\b");
re!(RE_EP_WORD, r"(?i)\s+ep(?:isode)?\.?\s*(\d{1,4})\b");
re!(RE_SP, r"(?i)\s+sp(\d{1,3})\b");
re!(RE_SXE, r"(?i)\s+s(\d{1,2})[ ._]?e(\d{1,4})\b");
re!(RE_WEEK, r"(?i)\s+week\s+(\d{1,3})$");
re!(RE_PADDED, r"\s+(0\d{2,3})$");
re!(RE_RES, r"(?i)\s+\d{3,4}[pi]\b");
re!(RE_SUBS, r"(?i)[\s\-–]*\b(?:english|eng|chinese|korean|japanese|multi)[\s\-]*sub(?:title)?s?\b\s*$");
re!(RE_CENSORED, r"(?i)\s+(?:un)?censored\s*$");
re!(RE_ORD_SEASON, r"(?i)\s+(\d{1,2})(?:st|nd|rd|th)\s+season\s*$");
re!(RE_SEASON_N, r"(?i)\s+season\s+(\d{1,2})\s*$");
re!(
    RE_EDITION_TAIL,
    r"(?i)\s+(?:director[’']?s?\s+cut|final\s+cut|extended(?:\s+(?:cut|edition|version))?|unrated(?:\s+(?:cut|edition))?|uncut|theatrical(?:\s+(?:cut|edition))?|special\s+edition|remastered|ultimate\s+(?:cut|edition))\s*$"
);
re!(RE_DC, r"\s+DC\s*$");
re!(RE_TRAIL_YEAR, r"\s+((?:19|20)\d\d)\s*$");
re!(RE_CHANNEL, r"^(?:SBS|KBS|MBC|tvN|JTBC|NHK|EBS|TBS|CCTV)\s+(\S.*)$");
re!(RE_SEP_TAIL, r"[\s\-–:,~_]+$");

/// What was found in, and removed from, a title.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tidied {
    pub title: String,
    pub year: Option<u16>,
    pub season: Option<u32>,
    pub episodes: Vec<u32>,
    pub absolute: Option<u32>,
    pub special: bool,
    pub air_date: Option<(u16, u8, u8)>,
    pub episode_title: Option<String>,
    pub edition: Option<String>,
}

/// The title with episode markers, resolution tokens, "English subtitles", "Censored",
/// "Nth Season" / "Season N" tails, edition tokens and stray brackets removed.
pub fn tidy_title(title: &str) -> String {
    tidy(title).title
}

/// Close or cut unbalanced brackets: a lone closer is dropped, an unclosed opener ends the title.
fn fix_brackets(s: &str) -> String {
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut drop_at: Vec<usize> = Vec::new();
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' | '{' => stack.push((c, i)),
            ')' | ']' | '}' => {
                let want = match c {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if stack.last().is_some_and(|&(o, _)| o == want) {
                    stack.pop();
                } else {
                    drop_at.push(i);
                }
            }
            _ => {}
        }
    }
    let mut out: String = s.char_indices().filter(|(i, _)| !drop_at.contains(i)).map(|(_, c)| c).collect();
    if let Some(&(_, at)) = stack.first() {
        // Indices were taken on `s`; recompute on `out` (only closers before `at` shifted it).
        let shift = drop_at.iter().filter(|&&d| d < at).count();
        let cut = at - shift;
        if cut > 0 {
            out.truncate(cut);
        } else {
            out = out.chars().skip(1).collect();
        }
    }
    out
}

fn trim_seps(s: &str) -> String {
    let t = RE_SEP_TAIL.replace(s.trim_start_matches([' ', '-', '–', ':', ',', '~', '.', '_']), "");
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn ymd(six: &str) -> Option<(u16, u8, u8)> {
    let (y, m, d): (u16, u8, u8) = if six.len() == 8 {
        (six[..4].parse().ok()?, six[4..6].parse().ok()?, six[6..].parse().ok()?)
    } else {
        let yy: u16 = six[..2].parse().ok()?;
        (if yy < 70 { 2000 + yy } else { 1900 + yy }, six[2..4].parse().ok()?, six[4..].parse().ok()?)
    };
    ((1900..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

/// Clean `title` and report what was in it.
pub fn tidy(title: &str) -> Tidied {
    let mut out = Tidied::default();
    let mut s = fix_brackets(title).split_whitespace().collect::<Vec<_>>().join(" ");

    // Variety shows: "090412 SBS Family Outing Ep. 43 - Kim Won-hee", "공주의 남자 스페셜 110815".
    if let Some(c) = RE_LEAD_DATE.captures(&s) {
        if let Some(d) = ymd(&c[1]) {
            out.air_date = Some(d);
            s = c[2].to_string();
            if let Some(c) = RE_CHANNEL.captures(&s) {
                s = c[1].to_string();
            }
        }
    }
    if let Some(c) = RE_TRAIL_DATE.captures(&s) {
        if let Some(d) = ymd(&c[2]) {
            out.air_date = Some(d);
            s = c[1].trim().to_string();
            if let Some(rest) = s.strip_suffix("스페셜") {
                s = rest.trim().to_string();
                out.special = true;
            }
        }
    }

    // Episode markers. Whatever follows the marker is the episode's own title.
    let cut_after = |s: &mut String, re: &Regex, out: &mut Tidied, f: &dyn Fn(&regex::Captures, &mut Tidied)| {
        let Some(c) = re.captures(s) else { return };
        let m = c.get(0).expect("group 0");
        if m.start() == 0 {
            return;
        }
        f(&c, out);
        let tail = trim_seps(&s[m.end()..]);
        if out.episode_title.is_none() && !tail.is_empty() {
            out.episode_title = Some(tail);
        }
        s.truncate(m.start());
    };
    if let Some(c) = RE_CJK_EP.captures(&s) {
        let m = c.get(0).expect("group 0");
        if m.start() > 0 {
            if let Some(t) = c.get(2) {
                out.episode_title = Some(t.as_str().trim().to_string());
            }
            let after = s[m.end()..].to_string();
            let cut = m.start();
            let week = num(&c, 1);
            s.truncate(cut);
            if let Some(h) = RE_HASH_EP.captures(&after) {
                out.absolute = num(&h, 1);
            }
            if out.absolute.is_none() {
                out.absolute = week;
            }
        }
    }
    cut_after(&mut s, &RE_SXE, &mut out, &|c, o| {
        o.season = num(c, 1);
        o.episodes = num(c, 2).into_iter().collect();
    });
    cut_after(&mut s, &RE_HASH_EP, &mut out, &|c, o| o.absolute = o.absolute.or(num(c, 1)));
    cut_after(&mut s, &RE_EP_WORD, &mut out, &|c, o| o.absolute = o.absolute.or(num(c, 1)));
    cut_after(&mut s, &RE_SP, &mut out, &|c, o| {
        o.special = true;
        o.season = Some(0);
        o.episodes = num(c, 1).into_iter().collect();
    });
    if let Some(c) = RE_WEEK.captures(&s) {
        let m = c.get(0).expect("group 0");
        if m.start() > 0 {
            out.absolute = out.absolute.or(num(&c, 1));
            s.truncate(m.start());
        }
    }
    if out.absolute.is_none() && out.episodes.is_empty() {
        if let Some(c) = RE_PADDED.captures(&s) {
            let m = c.get(0).expect("group 0");
            if m.start() > 0 {
                out.absolute = c[1].parse().ok();
                s.truncate(m.start());
            }
        }
    }

    // Tails, in any order, until nothing more comes off.
    let mut stripped_after_year = false;
    s = RE_RES.replace_all(&s, "").into_owned();
    loop {
        let before = s.len();
        s = trim_seps(&s);
        for re in [&*RE_SUBS, &*RE_CENSORED] {
            s = re.replace(&s, "").into_owned();
        }
        if let Some(c) = RE_ORD_SEASON.captures(&s).or_else(|| RE_SEASON_N.captures(&s)) {
            let m = c.get(0).expect("group 0");
            if m.start() > 0 {
                out.season = out.season.or(num(&c, 1));
                s.truncate(m.start());
            }
        }
        for re in [&*RE_EDITION_TAIL, &*RE_DC] {
            if let Some(m) = re.find(&s) {
                if m.start() > 0 {
                    out.edition.get_or_insert_with(|| m.as_str().trim().to_string());
                    s.truncate(m.start());
                    stripped_after_year = true;
                }
            }
        }
        // "Nightbreed 1990 DC": a year left dangling at the end once the edition is gone.
        if stripped_after_year {
            if let Some(c) = RE_TRAIL_YEAR.captures(&s) {
                let m = c.get(0).expect("group 0");
                if m.start() > 0 {
                    out.year = c[1].parse().ok();
                    s.truncate(m.start());
                }
            }
        }
        if s.len() == before {
            break;
        }
    }
    out.title = trim_seps(&fix_brackets(&s));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidy_title_table() {
        for (raw, want) in [
            ("Becoming Witch S01E06", "Becoming Witch"),
            ("Love After Divorce S04E12", "Love After Divorce"),
            ("Coffee Prince 450p", "Coffee Prince"),
            ("Strongest Deliveryman - English subtitles", "Strongest Deliveryman"),
            ("Queen Woo Censored", "Queen Woo"),
            ("Golden Kamuy 3rd Season", "Golden Kamuy"),
            ("Hiyokko Week 13", "Hiyokko"),
            ("Oshin 068", "Oshin"),
            ("Gto SP01", "Gto"),
            ("Kamen Rider Black 37 (US", "Kamen Rider Black 37"),
            ("Chinese]", "Chinese"),
            ("Nightbreed 1990 DC", "Nightbreed"),
            ("Blade Runner Director's Cut", "Blade Runner"),
            ("夏空-なつぞら- 第11週「なつよ、アニメーターは君だ」#064", "夏空-なつぞら"),
            ("090412 SBS Family Outing Ep. 43 - Kim Won-hee", "Family Outing"),
            ("S.W.A.T.", "S.W.A.T."),
            ("Wonder Woman 1984", "Wonder Woman 1984"),
            ("Blade Runner 2049", "Blade Runner 2049"),
            ("Apollo 13", "Apollo 13"),
            ("Pirates Of The Caribbean 3 At Worlds End", "Pirates Of The Caribbean 3 At Worlds End"),
        ] {
            assert_eq!(tidy_title(raw), want, "{raw}");
        }
    }

    #[test]
    fn tidy_reports_what_it_found() {
        let t = tidy("Gto SP01");
        assert_eq!((t.special, t.season, t.episodes), (true, Some(0), vec![1]));
        assert_eq!(tidy("Golden Kamuy 3rd Season").season, Some(3));
        assert_eq!(tidy("Nightbreed 1990 DC").year, Some(1990));
        assert_eq!(tidy("공주의 남자 스페셜 110815").air_date, Some((2011, 8, 15)));
    }
}
