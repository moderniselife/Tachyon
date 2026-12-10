//! WebVTT cues: reading what the playback crate produced, writing what we generate.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub start_ms: i64,
    pub end_ms: i64,
    /// Lines joined with `\n`; inline tags (`<i>`) stay.
    pub text: String,
}

/// `00:01:02.345` (or `01:02.345`) → milliseconds.
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim().replace(',', ".");
    let (hms, frac) = s.split_once('.').unwrap_or((s.as_str(), "0"));
    let parts: Vec<&str> = hms.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [m, s] => (0, m.parse::<i64>().ok()?, s.parse::<i64>().ok()?),
        [h, m, s] => (
            h.parse::<i64>().ok()?,
            m.parse::<i64>().ok()?,
            s.parse::<i64>().ok()?,
        ),
        _ => return None,
    };
    let frac: String = frac.chars().take(3).collect();
    let ms: i64 = format!("{frac:0<3}").parse().ok()?;
    Some(((h * 60 + m) * 60 + sec) * 1000 + ms)
}

pub fn format_time(ms: i64) -> String {
    let ms = ms.max(0);
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

pub fn parse(text: &str) -> Vec<Cue> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut cues = vec![];
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(ti) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        if lines.first().is_some_and(|l| {
            l.starts_with("NOTE") || l.starts_with("STYLE") || l.starts_with("REGION")
        }) {
            continue;
        }
        let (a, b) = lines[ti].split_once("-->").unwrap_or(("", ""));
        let b = b.split_whitespace().next().unwrap_or("");
        let (Some(start_ms), Some(end_ms)) = (parse_time(a), parse_time(b)) else {
            continue;
        };
        let body = lines[ti + 1..].join("\n");
        let body = body.trim();
        if body.is_empty() {
            continue;
        }
        cues.push(Cue {
            start_ms,
            end_ms,
            text: body.to_owned(),
        });
    }
    cues
}

pub fn write(cues: &[Cue]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for c in cues {
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            format_time(c.start_ms),
            format_time(c.end_ms),
            c.text.trim()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let src = "WEBVTT\n\nNOTE hi\n\n1\n00:00:01.000 --> 00:00:02.500 align:start\nHello\nthere\n\n00:01:00.000 --> 00:01:01.000\n<i>Bye</i>\n";
        let cues = parse(src);
        assert_eq!(
            cues,
            vec![
                Cue {
                    start_ms: 1000,
                    end_ms: 2500,
                    text: "Hello\nthere".into()
                },
                Cue {
                    start_ms: 60_000,
                    end_ms: 61_000,
                    text: "<i>Bye</i>".into()
                },
            ]
        );
        assert_eq!(parse(&write(&cues)), cues);
        assert!(write(&[]).starts_with("WEBVTT"));
    }

    #[test]
    fn times() {
        assert_eq!(parse_time("01:02:03.004"), Some(3_723_004));
        assert_eq!(parse_time("02:03.5"), Some(123_500));
        assert_eq!(parse_time("00:00:01,250"), Some(1250));
        assert_eq!(format_time(3_723_004), "01:02:03.004");
        assert_eq!(parse_time("nope"), None);
    }
}
