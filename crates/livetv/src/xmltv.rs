//! XMLTV guide parsing: streaming (quick-xml), so a large file never has to fit a DOM, and
//! tolerant of the odd formats real feeds produce.

use std::io::BufRead;

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct XmltvChannel {
    pub id: String,
    pub names: Vec<String>,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct XmltvProgramme {
    pub channel: String,
    pub start: DateTime<Utc>,
    /// None when the feed gives no stop time; [`fill_missing_stops`] derives it.
    pub stop: Option<DateTime<Utc>>,
    pub title: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    /// Display form: "S02E05" when a season and episode are known, else the feed's text.
    pub episode_num: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub categories: Vec<String>,
    pub icon: Option<String>,
    pub is_new: bool,
    pub is_premiere: bool,
    pub previously_shown: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Channel(XmltvChannel),
    Programme(XmltvProgramme),
}

/// `20261209063000 +1100`, `20261209063000+1100`, `20261209063000` (UTC), `202612090630 -0500`,
/// `20261209063000 Z`, `2026-12-09T06:30:00+11:00` and date-only `20261209`.
pub fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if s.contains('-') && s.contains('T') {
        return DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|d| d.with_timezone(&Utc));
    }
    let digits_end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let (digits, rest) = s.split_at(digits_end);
    if !matches!(digits.len(), 8 | 10 | 12 | 14) {
        return None;
    }
    let n = |a: usize, b: usize| -> Option<u32> { digits.get(a..b)?.parse().ok() };
    let date = NaiveDate::from_ymd_opt(digits.get(0..4)?.parse().ok()?, n(4, 6)?, n(6, 8)?)?;
    let time = NaiveTime::from_hms_opt(
        n(8, 10).unwrap_or(0),
        n(10, 12).unwrap_or(0),
        n(12, 14).unwrap_or(0),
    )?;
    let rest = rest.trim();
    let offset_secs: i64 = if rest.is_empty()
        || rest.eq_ignore_ascii_case("z")
        || rest.eq_ignore_ascii_case("utc")
        || rest.eq_ignore_ascii_case("gmt")
    {
        0
    } else {
        let sign = match rest.as_bytes()[0] {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        let body: String = rest[1..].chars().filter(|c| *c != ':').collect();
        if !body.chars().all(|c| c.is_ascii_digit()) || !matches!(body.len(), 2 | 4) {
            return None;
        }
        let h: i64 = body[0..2].parse().ok()?;
        let m: i64 = if body.len() == 4 {
            body[2..4].parse().ok()?
        } else {
            0
        };
        sign * (h * 3600 + m * 60)
    };
    let naive = NaiveDateTime::new(date, time);
    Some(DateTime::from_naive_utc_and_offset(
        naive - chrono::Duration::seconds(offset_secs),
        Utc,
    ))
}

/// `xmltv_ns`: "season.episode.part" (zero based, each optionally "n/total"), e.g. "1.4." is S02E05.
pub fn parse_xmltv_ns(s: &str) -> (Option<i32>, Option<i32>) {
    let mut parts = s.split('.');
    let num = |p: Option<&str>| {
        p.and_then(|p| p.split('/').next())
            .and_then(|p| p.trim().parse::<i32>().ok())
            .map(|n| n + 1)
    };
    (num(parts.next()), num(parts.next()))
}

/// "S02E05", "s2e5", "S2 E5" and "Ep 5" in an onscreen episode number.
pub fn parse_onscreen(s: &str) -> (Option<i32>, Option<i32>) {
    let l = s.to_ascii_lowercase();
    let digits_after = |at: usize| -> Option<i32> {
        let t: String = l[at..]
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit())
            .collect();
        t.parse().ok()
    };
    let season = l
        .find('s')
        .filter(|i| l[i + 1..].starts_with(|c: char| c.is_ascii_digit() || c == ' '))
        .and_then(|i| digits_after(i + 1));
    let episode = l.find('e').and_then(|i| digits_after(i + 1));
    (season, episode)
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    None,
    Title,
    Sub,
    Desc,
    Category,
    Display,
    EpisodeNs,
    EpisodeOnscreen,
    EpisodeOther,
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name.as_bytes())
        .and_then(|a| a.unescape_value().ok())
        .map(|v| v.into_owned())
}

fn finish_episode(
    p: &mut XmltvProgramme,
    ns: Option<String>,
    onscreen: Option<String>,
    other: Option<String>,
) {
    let from_ns = ns.as_deref().map(parse_xmltv_ns).unwrap_or((None, None));
    let from_screen = onscreen
        .as_deref()
        .map(parse_onscreen)
        .unwrap_or((None, None));
    let (mut season, mut episode) = from_ns;
    if episode.is_none() {
        episode = from_screen.1;
        season = season.or(from_screen.0);
    }
    p.season = season;
    p.episode = episode;
    p.episode_num = match (season, episode) {
        (Some(s), Some(e)) => Some(format!("S{s:02}E{e:02}")),
        (None, Some(e)) => Some(format!("E{e}")),
        _ => onscreen
            .or(other)
            .or(ns)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !looks_like_a_date(s)),
    };
}

/// An "episode number" that is a date or a timestamp (`2026-11-23 14:47:29`, `20181123000000
/// +0000`: FAST guides put the air date there): nothing to show a viewer.
fn looks_like_a_date(s: &str) -> bool {
    let digits = s.chars().filter(char::is_ascii_digit).count();
    let b = s.as_bytes();
    (b.len() >= 10 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[7] == b'-')
        || (digits >= 12
            && s.chars()
                .all(|c| c.is_ascii_digit() || " +-:TZ".contains(c)))
}

/// Streams the XML, calling `on_item` for every channel and programme. Programmes without a
/// title or a parsable start time are skipped. Returns how many programmes were skipped.
pub fn parse_xmltv<R: BufRead>(
    input: R,
    mut on_item: impl FnMut(Item),
) -> Result<usize, quick_xml::Error> {
    let mut reader = Reader::from_reader(input);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut skipped = 0usize;

    let mut chan: Option<XmltvChannel> = None;
    let mut prog: Option<XmltvProgramme> = None;
    let mut bad_prog = false;
    let (mut ns, mut onscreen, mut other): (Option<String>, Option<String>, Option<String>) =
        (None, None, None);
    let mut field = Field::None;
    let mut text = String::new();
    let mut have_title = false;
    let mut have_sub = false;
    let mut have_desc = false;

    loop {
        let ev = reader.read_event_into(&mut buf)?;
        let (start, empty) = match &ev {
            Event::Start(e) => (Some(e), false),
            Event::Empty(e) => (Some(e), true),
            _ => (None, false),
        };
        if let Some(e) = start {
            let name = e.name();
            match name.as_ref() {
                b"channel" => {
                    chan = Some(XmltvChannel {
                        id: attr(e, "id").unwrap_or_default(),
                        ..Default::default()
                    });
                }
                b"programme" => {
                    let start = attr(e, "start").as_deref().and_then(parse_time);
                    let stop = attr(e, "stop").as_deref().and_then(parse_time);
                    match start {
                        Some(start) => {
                            bad_prog = false;
                            prog = Some(XmltvProgramme {
                                channel: attr(e, "channel").unwrap_or_default(),
                                start,
                                stop,
                                ..Default::default()
                            });
                        }
                        None => {
                            bad_prog = true;
                            prog = None;
                        }
                    }
                    (ns, onscreen, other) = (None, None, None);
                    (have_title, have_sub, have_desc) = (false, false, false);
                }
                b"icon" => {
                    let src = attr(e, "src");
                    if let Some(p) = prog.as_mut() {
                        if p.icon.is_none() {
                            p.icon = src;
                        }
                    } else if let Some(c) = chan.as_mut() {
                        if c.icon.is_none() {
                            c.icon = src;
                        }
                    }
                }
                b"new" if prog.is_some() => prog.as_mut().unwrap().is_new = true,
                b"premiere" if prog.is_some() => prog.as_mut().unwrap().is_premiere = true,
                b"previously-shown" if prog.is_some() => {
                    prog.as_mut().unwrap().previously_shown = true
                }
                b"title" if prog.is_some() => field = Field::Title,
                b"sub-title" if prog.is_some() => field = Field::Sub,
                b"desc" if prog.is_some() => field = Field::Desc,
                b"category" if prog.is_some() => field = Field::Category,
                b"display-name" if chan.is_some() => field = Field::Display,
                b"episode-num" if prog.is_some() => {
                    field = match attr(e, "system").as_deref() {
                        Some("xmltv_ns") => Field::EpisodeNs,
                        Some("onscreen") | Some("SxxExx") => Field::EpisodeOnscreen,
                        _ => Field::EpisodeOther,
                    }
                }
                _ => {}
            }
            if empty {
                field = Field::None;
            } else if field != Field::None {
                text.clear();
            }
        }
        match ev {
            Event::Text(t) if field != Field::None => match t.unescape() {
                Ok(s) => text.push_str(&s),
                Err(_) => text.push_str(&String::from_utf8_lossy(&t)),
            },
            Event::CData(t) if field != Field::None => text.push_str(&String::from_utf8_lossy(&t)),
            Event::End(e) => {
                let name = e.name();
                match name.as_ref() {
                    b"title" | b"sub-title" | b"desc" | b"category" | b"display-name"
                    | b"episode-num"
                        if field != Field::None =>
                    {
                        let t = text.trim().to_string();
                        text.clear();
                        if !t.is_empty() {
                            match (field, prog.as_mut(), chan.as_mut()) {
                                (Field::Title, Some(p), _) if !have_title => {
                                    p.title = t;
                                    have_title = true;
                                }
                                (Field::Sub, Some(p), _) if !have_sub => {
                                    p.subtitle = Some(t);
                                    have_sub = true;
                                }
                                (Field::Desc, Some(p), _) if !have_desc => {
                                    p.description = Some(t);
                                    have_desc = true;
                                }
                                (Field::Category, Some(p), _) => {
                                    if !p.categories.contains(&t) {
                                        p.categories.push(t)
                                    }
                                }
                                (Field::Display, _, Some(c)) => c.names.push(t),
                                (Field::EpisodeNs, ..) => ns = ns.or(Some(t)),
                                (Field::EpisodeOnscreen, ..) => onscreen = onscreen.or(Some(t)),
                                (Field::EpisodeOther, ..) => other = other.or(Some(t)),
                                _ => {}
                            }
                        }
                        field = Field::None;
                    }
                    b"channel" => {
                        if let Some(c) = chan.take() {
                            if !c.id.is_empty() {
                                on_item(Item::Channel(c));
                            }
                        }
                    }
                    b"programme" => {
                        if let Some(mut p) = prog.take() {
                            if p.title.is_empty() {
                                skipped += 1;
                            } else {
                                finish_episode(&mut p, ns.take(), onscreen.take(), other.take());
                                on_item(Item::Programme(p));
                            }
                        } else if bad_prog {
                            skipped += 1;
                            bad_prog = false;
                        }
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(skipped)
}

/// Programmes with no stop time end when the next one on the channel starts (or after 30
/// minutes for the last). Programmes must be sorted by (channel, start).
pub fn fill_missing_stops(programmes: &mut [XmltvProgramme]) {
    for i in 0..programmes.len() {
        if programmes[i].stop.is_some_and(|s| s > programmes[i].start) {
            continue;
        }
        let next = programmes
            .get(i + 1)
            .filter(|n| n.channel == programmes[i].channel && n.start > programmes[i].start)
            .map(|n| n.start);
        programmes[i].stop =
            Some(next.unwrap_or(programmes[i].start + chrono::Duration::minutes(30)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap()
    }

    #[test]
    fn times_with_offsets() {
        assert_eq!(
            parse_time("20261209063000 +1100"),
            Some(utc(2026, 12, 8, 19, 30, 0))
        );
        assert_eq!(
            parse_time("20261209063000+1100"),
            Some(utc(2026, 12, 8, 19, 30, 0))
        );
        assert_eq!(
            parse_time("20261209063000 -0500"),
            Some(utc(2026, 12, 9, 11, 30, 0))
        );
        assert_eq!(
            parse_time("20261209063000 +0930"),
            Some(utc(2026, 12, 8, 21, 0, 0))
        );
        assert_eq!(
            parse_time("20261209063000"),
            Some(utc(2026, 12, 9, 6, 30, 0))
        );
        assert_eq!(
            parse_time("20261209063000 Z"),
            Some(utc(2026, 12, 9, 6, 30, 0))
        );
        assert_eq!(
            parse_time("202612090630 +1000"),
            Some(utc(2026, 12, 8, 20, 30, 0))
        );
        assert_eq!(parse_time("20261209"), Some(utc(2026, 12, 9, 0, 0, 0)));
        assert_eq!(
            parse_time("2026-12-09T06:30:00+11:00"),
            Some(utc(2026, 12, 8, 19, 30, 0))
        );
        assert_eq!(
            parse_time("20261209063000 +11:00"),
            Some(utc(2026, 12, 8, 19, 30, 0))
        );
        assert_eq!(parse_time("garbage"), None);
        assert_eq!(parse_time("20261340063000"), None);
        assert_eq!(parse_time(""), None);
    }

    #[test]
    fn a_date_is_no_episode_number() {
        assert!(looks_like_a_date("2026-11-23 14:47:29"));
        assert!(looks_like_a_date("20181123000000 +0000"));
        assert!(!looks_like_a_date("EP0123.0001"));
        assert!(!looks_like_a_date("S2 E5"));
        assert!(!looks_like_a_date("2026"));
    }

    #[test]
    fn episode_numbers() {
        assert_eq!(parse_xmltv_ns("1.4."), (Some(2), Some(5)));
        assert_eq!(parse_xmltv_ns("0.0.0/2"), (Some(1), Some(1)));
        assert_eq!(parse_xmltv_ns(".12/20."), (None, Some(13)));
        assert_eq!(parse_onscreen("S02E05"), (Some(2), Some(5)));
        assert_eq!(parse_onscreen("s2 e5"), (Some(2), Some(5)));
        assert_eq!(parse_onscreen("E7"), (None, Some(7)));
    }

    pub const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE tv SYSTEM "xmltv.dtd">
<tv generator-info-name="test">
  <channel id="10.pe"><display-name>10 Peach</display-name><display-name lang="en">Peach</display-name><icon src="http://x/peach.png"/></channel>
  <channel id="nine.gem"><display-name>9Gem</display-name></channel>
  <programme start="20261209063000 +1100" stop="20261209070000 +1100" channel="10.pe">
    <title lang="en">Neighbours &amp; Friends</title>
    <sub-title>The Reckoning</sub-title>
    <desc>Things <![CDATA[happen & stuff]]>.</desc>
    <category lang="en">Drama</category><category>Soap</category><category>Drama</category>
    <icon src="http://x/n.jpg" />
    <episode-num system="xmltv_ns">1.4.</episode-num>
    <episode-num system="onscreen">S2 E5</episode-num>
    <new />
  </programme>
  <programme start="20261209070000 +1100" channel="10.pe">
    <title>Morning Show</title>
    <premiere><value>Pilot</value></premiere>
    <previously-shown start="20200101"/>
    <episode-num system="dd_progid">EP0123.0001</episode-num>
  </programme>
  <programme start="20261209073000 +1100" stop="20261209080000 +1100" channel="10.pe"><title>   </title></programme>
  <programme start="oops" stop="20261209080000 +1100" channel="10.pe"><title>Bad time</title></programme>
  <programme start="20261209080000 +1100" stop="20261209090000 +1100" channel="nine.gem"><title>Movie</title></programme>
</tv>"#;

    #[test]
    fn parses_a_feed() {
        let mut channels = vec![];
        let mut progs = vec![];
        let skipped = parse_xmltv(SAMPLE.as_bytes(), |i| match i {
            Item::Channel(c) => channels.push(c),
            Item::Programme(p) => progs.push(p),
        })
        .unwrap();
        assert_eq!(skipped, 2);
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].names, ["10 Peach", "Peach"]);
        assert_eq!(channels[0].icon.as_deref(), Some("http://x/peach.png"));
        assert_eq!(progs.len(), 3);
        let p = &progs[0];
        assert_eq!(p.title, "Neighbours & Friends");
        assert_eq!(p.subtitle.as_deref(), Some("The Reckoning"));
        assert_eq!(p.description.as_deref(), Some("Things happen & stuff."));
        assert_eq!(p.categories, ["Drama", "Soap"]);
        assert_eq!(p.icon.as_deref(), Some("http://x/n.jpg"));
        assert_eq!((p.season, p.episode), (Some(2), Some(5)));
        assert_eq!(p.episode_num.as_deref(), Some("S02E05"));
        assert!(p.is_new && !p.is_premiere);
        assert_eq!(p.start, utc(2026, 12, 8, 19, 30, 0));
        assert_eq!(p.stop, Some(utc(2026, 12, 8, 20, 0, 0)));
        let q = &progs[1];
        assert!(q.is_premiere && q.previously_shown);
        assert_eq!(q.stop, None);
        assert_eq!(q.episode_num.as_deref(), Some("EP0123.0001"));
    }

    #[test]
    fn missing_stops_are_filled() {
        let mk = |ch: &str, h: u32, stop: Option<u32>| XmltvProgramme {
            channel: ch.into(),
            start: utc(2026, 1, 1, h, 0, 0),
            stop: stop.map(|s| utc(2026, 1, 1, s, 0, 0)),
            title: "t".into(),
            ..Default::default()
        };
        let mut v = vec![
            mk("a", 1, None),
            mk("a", 2, Some(3)),
            mk("a", 4, None),
            mk("b", 5, None),
        ];
        fill_missing_stops(&mut v);
        assert_eq!(v[0].stop, Some(utc(2026, 1, 1, 2, 0, 0)));
        assert_eq!(v[1].stop, Some(utc(2026, 1, 1, 3, 0, 0)));
        assert_eq!(
            v[2].stop,
            Some(utc(2026, 1, 1, 4, 30, 0)),
            "last of channel a: 30 minutes"
        );
        assert_eq!(v[3].stop, Some(utc(2026, 1, 1, 5, 30, 0)));
    }

    #[test]
    fn large_feed_streams() {
        let mut xml = String::from("<tv>");
        for c in 0..50 {
            for i in 0..400 {
                xml.push_str(&format!(
                    "<programme start=\"2026120{}{:02}0000 +1100\" channel=\"c{c}\"><title>Show {i}</title></programme>",
                    1 + i / 24 % 9,
                    i % 24
                ));
            }
        }
        xml.push_str("</tv>");
        let mut n = 0;
        parse_xmltv(xml.as_bytes(), |_| n += 1).unwrap();
        assert_eq!(n, 20_000);
    }
}
