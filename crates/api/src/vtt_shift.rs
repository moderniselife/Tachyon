//! Moving WebVTT cues in time: subtitles that are out of step with the picture.

/// Every cue in `vtt` shown `ms` later (negative: earlier). Cues that would end before 0 are
/// dropped; ones that would start before 0 start at 0. Everything else is kept as it was.
pub(crate) fn shift(vtt: &str, ms: i64) -> String {
    let mut out = String::with_capacity(vtt.len());
    let mut skip = false;
    for line in vtt.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let end = &line[body.len()..];
        if let Some((a, rest)) = body.split_once(" --> ") {
            let (b, settings) = rest.split_once(' ').map_or((rest, ""), |(b, s)| (b, s));
            if let (Some(s), Some(e)) = (parse(a.trim()), parse(b.trim())) {
                let (s, e) = (s + ms, e + ms);
                if e <= 0 {
                    skip = true;
                    // drop the cue's id line, if any, already written
                    trim_cue_id(&mut out);
                    continue;
                }
                skip = false;
                out.push_str(&fmt(s.max(0)));
                out.push_str(" --> ");
                out.push_str(&fmt(e));
                if !settings.is_empty() {
                    out.push(' ');
                    out.push_str(settings);
                }
                out.push_str(end);
                continue;
            }
        }
        if skip {
            if body.trim().is_empty() {
                skip = false;
                out.push_str(line);
            }
            continue;
        }
        out.push_str(line);
    }
    out
}

/// Removes a cue identifier line just written (the line before a dropped cue's timing).
fn trim_cue_id(out: &mut String) {
    let without_nl = out.trim_end_matches(['\r', '\n']).len();
    if without_nl == 0 {
        return;
    }
    let start = out[..without_nl].rfind('\n').map_or(0, |i| i + 1);
    let last = &out[start..without_nl];
    if !last.trim().is_empty() && !last.starts_with("WEBVTT") && !last.contains("-->") {
        out.truncate(start);
    }
}

/// `hh:mm:ss.mmm` or `mm:ss.mmm` in ms.
fn parse(t: &str) -> Option<i64> {
    let (hms, frac) = t.split_once('.').or_else(|| t.split_once(','))?;
    let ms: i64 = format!("{frac:0<3}")[..3].parse().ok()?;
    let parts: Vec<i64> = hms
        .split(':')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let secs = match parts.as_slice() {
        [h, m, s] => h * 3600 + m * 60 + s,
        [m, s] => m * 60 + s,
        _ => return None,
    };
    Some(secs * 1000 + ms)
}

fn fmt(ms: i64) -> String {
    let (h, rem) = (ms / 3_600_000, ms % 3_600_000);
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        h,
        rem / 60_000,
        (rem % 60_000) / 1000,
        rem % 1000
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const VTT: &str = "WEBVTT\n\n1\n00:00:00.500 --> 00:00:02.000\nFirst\n\n2\n00:01:00.000 --> 00:01:02.250 line:90%\nSecond\nline two\n\n";

    #[test]
    fn later_and_earlier() {
        let l = shift(VTT, 1500);
        assert!(l.contains("00:00:02.000 --> 00:00:03.500\nFirst"), "{l}");
        assert!(l.contains("00:01:01.500 --> 00:01:03.750 line:90%"), "{l}");
        let e = shift(VTT, -1000);
        // the first cue would end at 1 s: it starts at 0 instead
        assert!(e.contains("00:00:00.000 --> 00:00:01.000\nFirst"), "{e}");
        assert!(e.contains("00:00:59.000 --> 00:01:01.250"), "{e}");
    }

    #[test]
    fn cues_before_the_start_go() {
        let e = shift(VTT, -3000);
        assert!(!e.contains("First") && !e.contains("\n1\n"), "{e}");
        assert!(e.starts_with("WEBVTT\n\n"), "{e}");
        assert!(
            e.contains("2\n00:00:57.000 --> 00:00:59.250 line:90%\nSecond\nline two"),
            "{e}"
        );
    }

    #[test]
    fn short_forms_and_crlf() {
        let v = "WEBVTT\r\n\r\n01:02.5 --> 01:03.000\r\nHi\r\n";
        assert_eq!(
            shift(v, 500),
            "WEBVTT\r\n\r\n00:01:03.000 --> 00:01:03.500\r\nHi\r\n"
        );
        assert_eq!(shift(VTT, 0), VTT);
    }
}
