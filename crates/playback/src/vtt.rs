//! Subtitle text to WebVTT, in Rust, for the cases ffmpeg can't or doesn't need to do:
//! sidecar files, and the fallback when ffmpeg's own conversion fails.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextFormat {
    Vtt,
    Srt,
    Ass,
}

/// Guesses the format from the content.
pub fn sniff(text: &str) -> TextFormat {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    if t.starts_with("WEBVTT") {
        TextFormat::Vtt
    } else if t.starts_with("[Script Info]")
        || t.contains("\n[Events]")
        || t.starts_with("[Events]")
    {
        TextFormat::Ass
    } else {
        TextFormat::Srt
    }
}

pub fn from_extension(ext: &str) -> TextFormat {
    match ext.to_ascii_lowercase().as_str() {
        "vtt" => TextFormat::Vtt,
        "ass" | "ssa" => TextFormat::Ass,
        _ => TextFormat::Srt,
    }
}

/// Converts any supported subtitle text to WebVTT.
pub fn to_vtt(text: &str) -> String {
    match sniff(text) {
        TextFormat::Vtt => text.trim_start_matches('\u{feff}').replace("\r\n", "\n"),
        TextFormat::Srt => srt_to_vtt(text),
        TextFormat::Ass => ass_to_vtt(text),
    }
}

/// `{\an8}`, `{\pos(..)}` and other SSA override blocks.
fn strip_overrides(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Drops `<font ...>` (WebVTT has no font tag) and keeps `<i> <b> <u>`.
fn clean_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('>') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let tag = &rest[i..i + j + 1];
        let name = tag
            .trim_matches(|c| c == '<' || c == '>' || c == '/')
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(name.as_str(), "i" | "b" | "u") {
            out.push_str(&tag.to_ascii_lowercase());
        } else if name == "br" {
            out.push('\n');
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out
}

fn vtt_time(ms: i64) -> String {
    let ms = ms.max(0);
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// `00:01:02,500`, `1:02.5`, `00:01:02.500` → milliseconds.
fn parse_clock(s: &str) -> Option<i64> {
    let s = s.trim().replace(',', ".");
    let (hms, frac) = match s.split_once('.') {
        Some((a, b)) => (a, b),
        None => (s.as_str(), ""),
    };
    let parts: Vec<&str> = hms.split(':').collect();
    let nums: Vec<i64> = parts
        .iter()
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    let secs = match nums.as_slice() {
        [h, m, s] => h * 3600 + m * 60 + s,
        [m, s] => m * 60 + s,
        _ => return None,
    };
    let ms = if frac.is_empty() {
        0
    } else {
        format!("{:0<3}", &frac[..frac.len().min(3)])
            .parse::<i64>()
            .ok()?
    };
    Some(secs * 1000 + ms)
}

pub fn srt_to_vtt(text: &str) -> String {
    let text = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut out = String::from("WEBVTT\n\n");
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block
            .lines()
            .filter(|l| !l.trim().is_empty() || false)
            .collect();
        let Some(ti) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        let Some((a, b)) = lines[ti].split_once("-->") else {
            continue;
        };
        // the end may carry positioning after a space
        let b = b.trim();
        let (b_time, _) = b.split_once(' ').unwrap_or((b, ""));
        let (Some(start), Some(end)) = (parse_clock(a), parse_clock(b_time)) else {
            continue;
        };
        let body: Vec<String> = lines[ti + 1..]
            .iter()
            .map(|l| clean_markup(&strip_overrides(l)))
            .collect();
        let body = body.join("\n");
        if body.trim().is_empty() {
            continue;
        }
        out += &format!(
            "{} --> {}\n{}\n\n",
            vtt_time(start),
            vtt_time(end.max(start)),
            body.trim()
        );
    }
    out
}

pub fn ass_to_vtt(text: &str) -> String {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut in_events = false;
    let (mut start_i, mut end_i, mut text_i, mut nfields) = (1usize, 2usize, 9usize, 10usize);
    let mut cues: Vec<(i64, i64, String)> = vec![];
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_events = l.eq_ignore_ascii_case("[Events]");
            continue;
        }
        if !in_events {
            continue;
        }
        if let Some(fmt) = l.strip_prefix("Format:") {
            let names: Vec<String> = fmt
                .split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .collect();
            nfields = names.len();
            start_i = names.iter().position(|n| n == "start").unwrap_or(1);
            end_i = names.iter().position(|n| n == "end").unwrap_or(2);
            text_i = names
                .iter()
                .position(|n| n == "text")
                .unwrap_or(nfields - 1);
        } else if let Some(d) = l.strip_prefix("Dialogue:") {
            let f: Vec<&str> = d.splitn(nfields, ',').collect();
            if f.len() < nfields {
                continue;
            }
            let (Some(s), Some(e)) = (parse_clock(f[start_i]), parse_clock(f[end_i])) else {
                continue;
            };
            let raw = f[text_i];
            if raw.contains("\\p1") {
                continue; // vector drawing
            }
            let body = strip_overrides(raw)
                .replace("\\N", "\n")
                .replace("\\n", "\n")
                .replace("\\h", " ");
            let body = body.trim();
            if !body.is_empty() {
                cues.push((s, e.max(s), body.to_string()));
            }
        }
    }
    cues.sort_by_key(|c| c.0);
    let mut out = String::from("WEBVTT\n\n");
    for (s, e, b) in cues {
        out += &format!("{} --> {}\n{}\n\n", vtt_time(s), vtt_time(e), b);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_basic() {
        let srt = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500\r\nHello <i>there</i>\r\n<font color=\"red\">Red</font>\r\n\r\n2\r\n00:01:02,5 --> 00:01:03,000 X1:1\r\n{\\an8}Top\r\n\r\n";
        let v = srt_to_vtt(srt);
        assert!(v.starts_with("WEBVTT\n\n"));
        assert!(
            v.contains("00:00:01.000 --> 00:00:02.500\nHello <i>there</i>\nRed\n"),
            "{v}"
        );
        assert!(v.contains("00:01:02.500 --> 00:01:03.000\nTop\n"), "{v}");
        assert!(!v.contains(','));
    }

    #[test]
    fn srt_skips_garbage_blocks() {
        let v = srt_to_vtt(
            "junk\n\n1\n00:00:01,000 --> 00:00:02,000\n\n\n2\n00:00:03,000 --> 00:00:04,000\nok\n",
        );
        assert_eq!(v.matches("-->").count(), 1);
        assert!(v.contains("ok"));
    }

    #[test]
    fn ass_dialogue() {
        let ass = "[Script Info]\nTitle: x\n\n[V4+ Styles]\nStyle: Default\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:05.50,0:00:07.00,Default,,0,0,0,,{\\i1}Second{\\i0}, with comma\\Nline two\nDialogue: 0,0:00:01.00,0:00:02.25,Default,,0,0,0,,First\nComment: 0,0:00:03.00,0:00:04.00,Default,,0,0,0,,hidden\nDialogue: 0,0:00:08.00,0:00:09.00,Default,,0,0,0,,{\\p1}m 0 0 l 10 10{\\p0}\n";
        let v = ass_to_vtt(ass);
        let first = v.find("00:00:01.000 --> 00:00:02.250\nFirst").expect(&v);
        let second = v
            .find("00:00:05.500 --> 00:00:07.000\nSecond, with comma\nline two")
            .expect(&v);
        assert!(first < second, "cues are sorted by start");
        assert!(!v.contains("hidden") && !v.contains("m 0 0"));
    }

    #[test]
    fn dispatch_by_content() {
        assert_eq!(sniff("WEBVTT\n\n"), TextFormat::Vtt);
        assert_eq!(sniff("[Script Info]\n"), TextFormat::Ass);
        assert_eq!(
            sniff("1\n00:00:01,000 --> 00:00:02,000\nhi"),
            TextFormat::Srt
        );
        assert!(to_vtt("WEBVTT\r\n\r\n00:00:01.000 --> 00:00:02.000\r\nhi\r\n").contains("hi\n"));
        assert_eq!(from_extension("SSA"), TextFormat::Ass);
    }

    #[test]
    fn clocks() {
        assert_eq!(parse_clock("1:02:03.5"), Some(3_723_500));
        assert_eq!(parse_clock("02:03,45"), Some(123_450));
        assert_eq!(parse_clock("nope"), None);
        assert_eq!(vtt_time(3_723_500), "01:02:03.500");
    }
}
