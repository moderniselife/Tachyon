//! Art direction for generated posters: a model that can see looks at a numbered contact sheet
//! of a video's frames and says which to use, which to leave out, the layout, the title's colour
//! and a tagline. The poster itself is still drawn by `tachyon-poster`; the model only chooses.
//!
//! Its own feature switch and budget, and optionally its own provider, model and key (Settings
//! › AI › Posters), so the cost can be kept apart from the rest.

use serde_json::Value;

use crate::config::Feature;
use crate::error::Result;
use crate::service::AiService;

/// What the model chose. Frame numbers are those on the contact sheet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PosterDirection {
    pub order: Vec<usize>,
    pub reject: Vec<usize>,
    /// One of `tachyon-poster`'s style names.
    pub style: Option<String>,
    pub tagline: Option<String>,
    pub title_colour: Option<[u8; 3]>,
}

/// What the model is told about the title.
pub struct PosterBrief<'a> {
    pub title: &'a str,
    pub year: Option<i32>,
    pub show: bool,
    pub overview: Option<&'a str>,
    /// A tagline the title already has (from TMDB or an NFO): kept, not rewritten.
    pub tagline: Option<&'a str>,
}

const SYSTEM: &str = "You are the art director for a film poster. You are shown a contact sheet of frames from the video, each numbered in its top-left corner. Choose like a studio designer would: strong, clear, well-lit frames with a person or a striking subject; never a frame with words on screen (titles, credits, captions, signs), a blurred or dark frame, or one that gives away the ending. Answer with JSON only.";

/// The layouts the poster crate can draw, as the model is told about them.
pub const STYLES: [(&str, &str); 5] = [
    (
        "one-sheet",
        "one frame full bleed, big condensed title at the bottom (action, thriller, most films)",
    ),
    (
        "prestige",
        "a frame in the top two thirds over a dark ground, serif title (drama, period, awards)",
    ),
    (
        "ensemble",
        "three frames stacked in bands, title below (ensemble casts, comedies, shows)",
    ),
    (
        "duotone",
        "one frame in two tones, heavy title at the top (horror, music, bold or graphic)",
    ),
    (
        "framed",
        "a frame set on paper with a wide border, spaced serif title (indie, documentary, quiet)",
    ),
];

fn prompt(b: &PosterBrief<'_>, frames: usize) -> String {
    let mut p = format!(
        "{} \"{}\"",
        if b.show { "TV show" } else { "Film" },
        b.title
    );
    if let Some(y) = b.year {
        p.push_str(&format!(" ({y})"));
    }
    p.push_str(".\n");
    if let Some(o) = b.overview.filter(|o| !o.trim().is_empty()) {
        p.push_str(&format!(
            "About it: {}\n",
            o.chars().take(600).collect::<String>()
        ));
    }
    p.push_str(&format!(
        "The sheet has frames 0 to {}.\nLayouts:\n",
        frames.saturating_sub(1)
    ));
    for (n, d) in STYLES {
        p.push_str(&format!("- {n}: {d}\n"));
    }
    let tag = match b.tagline {
        Some(_) => "\"tagline\": null (it has one already)",
        None => "\"tagline\": a poster tagline of at most 8 words in the film's spirit, no title, no quotes, no spoilers (null if you cannot write a good one)",
    };
    p.push_str(&format!(
        "Answer: {{\"best\": [frame numbers, best first, up to 4], \"reject\": [frames with on-screen text, blur, darkness or spoilers], \"style\": one layout name, {tag}, \"titleColour\": \"#rrggbb\" that reads well on the best frame (or null)}}"
    ));
    p
}

fn frame_list(v: Option<&Value>, frames: usize) -> Vec<usize> {
    let mut out: Vec<usize> = v
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|n| n as usize)
                .filter(|&n| n < frames)
                .collect()
        })
        .unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    out.retain(|n| seen.insert(*n));
    out
}

fn colour(v: Option<&Value>) -> Option<[u8; 3]> {
    let s = v?.as_str()?.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// Check and tidy the model's answer.
pub fn parse(
    v: &Value,
    frames: usize,
    has_tagline: bool,
) -> std::result::Result<PosterDirection, String> {
    let order = frame_list(v.get("best"), frames);
    if order.is_empty() {
        return Err(format!(
            "\"best\" must list at least one frame number from 0 to {}",
            frames.saturating_sub(1)
        ));
    }
    let reject: Vec<usize> = frame_list(v.get("reject"), frames)
        .into_iter()
        .filter(|n| !order.contains(n))
        .collect();
    let style = v
        .get("style")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .filter(|s| STYLES.iter().any(|(n, _)| n == s));
    let tagline = if has_tagline {
        None
    } else {
        v.get("tagline")
            .and_then(Value::as_str)
            .map(|t| {
                t.trim()
                    .trim_matches(|c| c == '"' || c == '\u{201C}' || c == '\u{201D}')
                    .trim()
                    .to_owned()
            })
            .filter(|t| {
                !t.is_empty() && t.split_whitespace().count() <= 10 && t.chars().count() <= 70
            })
    };
    Ok(PosterDirection {
        order,
        reject,
        style,
        tagline,
        title_colour: colour(v.get("titleColour")),
    })
}

impl AiService {
    /// Whether posters may ask a model now (switch on, a model set up, not killed).
    pub fn posters_on(&self) -> bool {
        self.settings().feature_on(Feature::Posters)
    }

    /// Ask the model to art-direct a poster from `sheet` (a JPEG contact sheet of `frames` frames).
    pub async fn direct_poster(
        &self,
        sheet: Vec<u8>,
        frames: usize,
        brief: &PosterBrief<'_>,
    ) -> Result<PosterDirection> {
        let user = prompt(brief, frames);
        let has = brief.tagline.is_some();
        self.complete_json_seeing(Feature::Posters, SYSTEM, &user, &[sheet], 300, 2, |v| {
            parse(v, frames, has)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_good_answer_is_kept_and_tidied() {
        let v = json!({"best": [3, 7, 3, 40], "reject": [0, 7, 11], "style": "Prestige", "tagline": "\u{201C}Some roads lead back\u{201D}", "titleColour": "#F0e0c0"});
        let d = parse(&v, 12, false).unwrap();
        assert_eq!(d.order, vec![3, 7]);
        assert_eq!(d.reject, vec![0, 11]);
        assert_eq!(d.style.as_deref(), Some("prestige"));
        assert_eq!(d.tagline.as_deref(), Some("Some roads lead back"));
        assert_eq!(d.title_colour, Some([0xf0, 0xe0, 0xc0]));
    }

    #[test]
    fn bad_parts_are_dropped_and_no_frames_is_an_error() {
        let v = json!({"best": [2], "style": "collage", "tagline": "a b c d e f g h i j k l m", "titleColour": "red"});
        let d = parse(&v, 12, false).unwrap();
        assert_eq!((d.style, d.tagline, d.title_colour), (None, None, None));
        assert!(parse(&json!({"best": []}), 12, false).is_err());
        assert!(parse(&json!({"best": [12]}), 12, false).is_err());
        // a title with its own tagline keeps it
        assert_eq!(
            parse(&json!({"best": [1], "tagline": "New words"}), 12, true)
                .unwrap()
                .tagline,
            None
        );
    }

    #[test]
    fn the_prompt_names_every_layout_and_says_when_a_tagline_exists() {
        let b = PosterBrief {
            title: "Sintel",
            year: Some(2010),
            show: false,
            overview: Some("A girl and a dragon."),
            tagline: Some("x"),
        };
        let p = prompt(&b, 12);
        assert!(STYLES.iter().all(|(n, _)| p.contains(n)));
        assert!(
            p.contains("frames 0 to 11")
                && p.contains("it has one already")
                && p.contains("(2010)")
        );
    }
}
