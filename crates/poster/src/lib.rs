//! Posters for titles that have none: home videos, rare releases, anything TMDB doesn't know.
//!
//! Not a random still with the name on it. The frames of the video are scored (sharp, well
//! exposed, colourful, someone in shot), the best are cropped around their subject and graded,
//! and the title is set in one of a handful of real poster layouts, with grain and a vignette.
//! The layout follows the frames (a strong face gets a full-bleed one-sheet, three good scenes
//! an ensemble stack, a quiet frame a framed print) and stays the same for a title, so the
//! poster doesn't change from one run to the next.

pub mod card;
mod compose;
pub mod focus;
pub mod score;

use compose::*;
use image::{imageops, GrayImage, Rgb, RgbImage};

pub use compose::{H, W};
pub use score::{measure, rank, trim_bars, Metrics};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Movie,
    Show,
}

/// What the poster says.
#[derive(Debug, Clone)]
pub struct Info {
    pub title: String,
    pub year: Option<i32>,
    pub kind: Kind,
    /// A line under the title ("Season 2"); for shows without one, nothing.
    pub label: Option<String>,
    /// A line at the top (an AI-written tagline, say).
    pub tagline: Option<String>,
}

/// The layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Full-bleed frame, condensed capitals across the bottom: the action one-sheet.
    OneSheet,
    /// Frame over the top two-thirds fading into a deep colour, a black serif title: the drama.
    Prestige,
    /// Three scenes stacked in bands, the title on a bar below: the ensemble.
    Ensemble,
    /// A duotone frame with a heavy title top-left: the graphic indie.
    Duotone,
    /// The frame as a print with a margin on paper, a refined title below: the festival poster.
    Framed,
}

impl Style {
    pub const ALL: [Style; 5] = [
        Style::OneSheet,
        Style::Prestige,
        Style::Ensemble,
        Style::Duotone,
        Style::Framed,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Style::OneSheet => "one-sheet",
            Style::Prestige => "prestige",
            Style::Ensemble => "ensemble",
            Style::Duotone => "duotone",
            Style::Framed => "framed",
        }
    }

    pub fn from_name(s: &str) -> Option<Style> {
        Style::ALL.into_iter().find(|x| x.name() == s)
    }
}

/// A stable number from the title, so a title keeps its layout and grain.
pub fn seed_of(title: &str, year: Option<i32>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in title
        .to_lowercase()
        .bytes()
        .chain(year.unwrap_or(0).to_le_bytes())
    {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    // splitmix64 finish, so every bit depends on every byte
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

/// The layout that suits these frames (already ranked best first).
pub fn choose_style(ranked: &[(usize, Metrics)], seed: u64) -> Style {
    let Some((_, best)) = ranked.first() else {
        return Style::Duotone;
    };
    let good = ranked.iter().filter(|(_, m)| m.score > 0.45).count();
    let pick = |opts: &[Style]| opts[(seed % opts.len() as u64) as usize];
    if best.skin > 0.05 && best.score > 0.55 {
        if good >= 3 {
            pick(&[
                Style::OneSheet,
                Style::Prestige,
                Style::Ensemble,
                Style::OneSheet,
            ])
        } else {
            pick(&[Style::OneSheet, Style::Prestige])
        }
    } else if good >= 3 {
        pick(&[Style::Ensemble, Style::Framed, Style::Prestige])
    } else if best.colour < 0.18 {
        pick(&[Style::Duotone, Style::Framed])
    } else {
        pick(&[Style::Framed, Style::Prestige, Style::Duotone])
    }
}

/// Choices made by someone looking at the frames (an art director, or a model that can see):
/// which frames to prefer, which to leave out, the layout and the colour of the title.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Direction {
    /// Frame numbers (indexes into `frames`), best first. Frames not named follow, by score.
    pub order: Vec<usize>,
    /// Frames never to use: type on screen, spoilers, blur.
    pub reject: Vec<usize>,
    pub style: Option<Style>,
    /// The title's colour, when the frame suggests a better one than the palette's light tone.
    pub title_colour: Option<[u8; 3]>,
}

/// Makes a 1000×1500 poster from a video's frames. `frames` can be in any order and include bad
/// ones; `None` when none of them is usable.
pub fn make(frames: &[RgbImage], info: &Info, style: Option<Style>) -> Option<RgbImage> {
    make_directed(
        frames,
        info,
        &Direction {
            style,
            ..Direction::default()
        },
    )
}

/// [`make`], following `dir`. A frame this crate finds unusable (black, blown out, covered in
/// type) stays out even when `dir` prefers it.
pub fn make_directed(frames: &[RgbImage], info: &Info, dir: &Direction) -> Option<RgbImage> {
    let trimmed: Vec<RgbImage> = frames.iter().map(trim_bars).collect();
    let mut ranked: Vec<(usize, Metrics)> = rank(&trimmed)
        .into_iter()
        .filter(|(i, _)| !dir.reject.contains(i))
        .collect();
    if ranked.is_empty() {
        return None;
    }
    if !dir.order.is_empty() {
        let pos = |i: usize| dir.order.iter().position(|&o| o == i).unwrap_or(usize::MAX);
        // stable: frames the direction does not name keep their score order after the named ones
        ranked.sort_by_key(|(i, _)| pos(*i));
    }
    let seed = seed_of(&info.title, info.year);
    let style = dir.style.unwrap_or_else(|| choose_style(&ranked, seed));
    let fonts = Fonts::load();
    let best = &trimmed[ranked[0].0];
    let mut pal = palette(best);
    if let Some(c) = dir.title_colour {
        pal.light = c.map(|v| v as f32 / 255.0);
    }
    let mut img = match style {
        Style::OneSheet => one_sheet(best, &pal, info, &fonts),
        Style::Prestige => prestige(best, &pal, info, &fonts),
        Style::Ensemble => {
            let picks: Vec<&RgbImage> = ranked.iter().take(3).map(|(i, _)| &trimmed[*i]).collect();
            if picks.len() < 3 {
                one_sheet(best, &pal, info, &fonts)
            } else {
                ensemble(&picks, &pal, info, &fonts)
            }
        }
        Style::Duotone => duotone_sheet(best, &pal, info, &fonts),
        Style::Framed => framed(best, &pal, info, &fonts, seed),
    };
    grain(&mut img, 0.022, seed);
    Some(img)
}

fn upper(s: &str) -> String {
    s.to_uppercase()
}

/// The small line under a title: "SEASON 2 · 2019", or just the year.
fn credit_line(info: &Info) -> String {
    let mut parts = Vec::new();
    if let Some(l) = &info.label {
        parts.push(l.to_uppercase());
    }
    if let Some(y) = info.year {
        parts.push(y.to_string());
    }
    parts.join("   ·   ")
}

fn new_mask() -> GrayImage {
    GrayImage::new(W, H)
}

fn tagline(img: &mut RgbImage, info: &Info, fonts: &Fonts, colour: [f32; 3], y: f32) {
    tagline_at(img, info, fonts, colour, y, Align::Centre, 110.0, true);
}

/// The tagline in small spaced capitals; returns where it ends (`y` when there is none).
#[allow(clippy::too_many_arguments)]
fn tagline_at(
    img: &mut RgbImage,
    info: &Info,
    fonts: &Fonts,
    colour: [f32; 3],
    y: f32,
    align: Align,
    margin: f32,
    shadowed: bool,
) -> f32 {
    let Some(t) = info
        .tagline
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    else {
        return y;
    };
    let mut m = new_mask();
    let text = upper(t);
    let width = W as f32 - 2.0 * margin;
    let b = fit(&fonts.oswald, &text, width, 2, 30.0, 0.18, 1.45);
    let end = draw_block(&mut m, &fonts.oswald, &b, margin, width, y, align, 0.18);
    if shadowed {
        shadow(img, &m, [0.0; 3], 6.0, 0.5);
    }
    paint(img, &m, colour, 0.92);
    end
}

/// Height of the tagline block, or 0.
fn tagline_height(info: &Info, fonts: &Fonts, margin: f32) -> f32 {
    match info
        .tagline
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        Some(t) => block_height(
            &fonts.oswald,
            &fit(
                &fonts.oswald,
                &upper(t),
                W as f32 - 2.0 * margin,
                2,
                30.0,
                0.18,
                1.45,
            ),
        ),
        None => 0.0,
    }
}

fn one_sheet(frame: &RgbImage, pal: &Palette, info: &Info, fonts: &Fonts) -> RgbImage {
    let mut img = cover(frame, W, H);
    grade(&mut img, pal, 1.0);
    fade_down(&mut img, pal.shadow, 0.52, 0.93);
    fade_up(&mut img, pal.shadow, 0.22, 0.55);
    vignette(&mut img, 0.35);
    tagline(&mut img, info, fonts, pal.light, 70.0);

    let margin = 80.0;
    let width = W as f32 - margin * 2.0;
    let title = upper(&info.title);
    let tracking = 0.02;
    let b = fit_within(
        &fonts.bebas,
        &title,
        width,
        H as f32 * 0.42,
        3,
        400.0,
        tracking,
        0.88,
    );
    let credit = credit_line(info);
    let bottom = H as f32 - 120.0;
    let block_h = block_height(&fonts.bebas, &b);
    let top = bottom - block_h - if credit.is_empty() { 0.0 } else { 70.0 };
    let mut m = new_mask();
    let end = draw_block(
        &mut m,
        &fonts.bebas,
        &b,
        margin,
        width,
        top,
        Align::Centre,
        tracking,
    );
    shadow(&mut img, &m, [0.0; 3], 14.0, 0.55);
    paint(&mut img, &m, pal.light, 1.0);
    if !credit.is_empty() {
        let mut c = new_mask();
        let size = 36.0;
        let cw = text_width(&fonts.oswald, size, &credit, 0.32);
        draw_mask(
            &mut c,
            &fonts.oswald,
            size,
            &credit,
            (W as f32 - cw) / 2.0,
            end + 66.0,
            0.32,
        );
        paint(&mut img, &c, mix_f(pal.light, pal.accent, 0.5), 0.95);
    }
    img
}

fn prestige(frame: &RgbImage, pal: &Palette, info: &Info, fonts: &Fonts) -> RgbImage {
    let mut img = RgbImage::from_pixel(W, H, to_rgb(pal.shadow));
    let pic_h = (H as f32 * 0.72) as u32;
    let mut pic = cover(frame, W, pic_h);
    grade(&mut pic, pal, 0.9);
    fade_down(&mut pic, pal.shadow, 0.55, 1.0);
    imageops::overlay(&mut img, &pic, 0, 0);
    vignette(&mut img, 0.3);
    tagline(&mut img, info, fonts, pal.light, 70.0);

    let margin = 90.0;
    let width = W as f32 - margin * 2.0;
    let b = fit_within(
        &fonts.playfair,
        &info.title,
        width,
        H as f32 * 0.2,
        3,
        210.0,
        -0.005,
        1.02,
    );
    let top = H as f32 * 0.66;
    let mut m = new_mask();
    let end = draw_block(
        &mut m,
        &fonts.playfair,
        &b,
        margin,
        width,
        top,
        Align::Centre,
        -0.005,
    );
    shadow(&mut img, &m, [0.0; 3], 10.0, 0.5);
    paint(&mut img, &m, pal.light, 1.0);
    // a short accent rule, then the year in italics
    let rule_y = (end + 52.0) as u32;
    for y in rule_y..rule_y + 3 {
        for x in (W / 2 - 46)..(W / 2 + 46) {
            img.put_pixel(x, y, to_rgb(pal.accent));
        }
    }
    let credit = match (&info.label, info.year) {
        (Some(l), Some(y)) => format!("{l} · {y}"),
        (Some(l), None) => l.clone(),
        (None, Some(y)) => y.to_string(),
        (None, None) => String::new(),
    };
    if !credit.is_empty() {
        let mut c = new_mask();
        let size = 46.0;
        let cw = text_width(&fonts.playfair_italic, size, &credit, 0.02);
        draw_mask(
            &mut c,
            &fonts.playfair_italic,
            size,
            &credit,
            (W as f32 - cw) / 2.0,
            rule_y as f32 + 66.0,
            0.02,
        );
        paint(&mut img, &c, mix_f(pal.light, pal.accent, 0.35), 0.95);
    }
    img
}

fn ensemble(frames: &[&RgbImage], pal: &Palette, info: &Info, fonts: &Fonts) -> RgbImage {
    let mut img = RgbImage::from_pixel(W, H, to_rgb(pal.shadow));
    let margin = 70.0;
    let width = W as f32 - margin * 2.0;
    let title = upper(&info.title);
    let b = fit_within(
        &fonts.oswald,
        &title,
        width,
        H as f32 * 0.2,
        2,
        230.0,
        0.06,
        1.0,
    );
    let credit = credit_line(info);
    // The type sits at the bottom; the three bands share what is above it.
    let type_h = block_height(&fonts.oswald, &b) + if credit.is_empty() { 0.0 } else { 70.0 };
    let bottom_pad = 80.0;
    let title_top = H as f32 - bottom_pad - type_h;
    let tag_h = tagline_height(info, fonts, 110.0);
    if tag_h > 0.0 {
        tagline_at(
            &mut img,
            info,
            fonts,
            mix_f(pal.light, pal.accent, 0.3),
            44.0,
            Align::Centre,
            110.0,
            false,
        );
    }
    let (top, gap) = (
        if tag_h > 0.0 {
            (44.0 + tag_h + 30.0) as u32
        } else {
            40u32
        },
        10u32,
    );
    let band_h = (((title_top - 60.0) as u32).saturating_sub(top + 2 * gap) / 3).max(120);
    for (i, f) in frames.iter().enumerate() {
        let mut band = cover(f, W - 2 * 40, band_h);
        grade(&mut band, pal, 0.9);
        imageops::overlay(
            &mut img,
            &band,
            40,
            (top + i as u32 * (band_h + gap)) as i64,
        );
    }
    vignette(&mut img, 0.25);
    let mut m = new_mask();
    let end = draw_block(
        &mut m,
        &fonts.oswald,
        &b,
        margin,
        width,
        title_top,
        Align::Centre,
        0.06,
    );
    paint(&mut img, &m, pal.light, 1.0);
    if !credit.is_empty() {
        let mut c = new_mask();
        let size = 34.0;
        let cw = text_width(&fonts.oswald, size, &credit, 0.4);
        draw_mask(
            &mut c,
            &fonts.oswald,
            size,
            &credit,
            (W as f32 - cw) / 2.0,
            end + 66.0,
            0.4,
        );
        paint(&mut img, &c, mix_f(pal.light, pal.accent, 0.5), 0.95);
    }
    img
}

fn duotone_sheet(frame: &RgbImage, pal: &Palette, info: &Info, fonts: &Fonts) -> RgbImage {
    let mut img = cover(frame, W, H);
    let dark = mix_f(pal.shadow, [0.02, 0.02, 0.04], 0.4);
    let light = mix_f(pal.accent, [1.0, 0.97, 0.9], 0.25);
    duotone(&mut img, dark, light);
    vignette(&mut img, 0.25);
    let margin = 80.0;
    let width = W as f32 - margin * 2.0;
    let title = upper(&info.title);
    let b = fit_within(
        &fonts.archivo,
        &title,
        width,
        H as f32 * 0.5,
        4,
        260.0,
        -0.01,
        0.95,
    );
    let mut m = new_mask();
    let end = draw_block(
        &mut m,
        &fonts.archivo,
        &b,
        margin,
        width,
        110.0,
        Align::Left,
        -0.01,
    );
    shadow(&mut img, &m, dark, 12.0, 0.6);
    paint(&mut img, &m, [0.98, 0.97, 0.94], 1.0);
    let credit = credit_line(info);
    let credit_y = (end + 70.0).max(H as f32 - 90.0).min(H as f32 - 70.0);
    let tag_h = tagline_height(info, fonts, margin);
    if tag_h > 0.0 {
        // above the credit line, clear of the title
        let y = credit_y - 60.0 - tag_h;
        if y > end + 40.0 {
            tagline_at(
                &mut img,
                info,
                fonts,
                [0.98, 0.97, 0.94],
                y,
                Align::Left,
                margin,
                true,
            );
        }
    }
    if !credit.is_empty() {
        let mut c = new_mask();
        draw_mask(&mut c, &fonts.oswald, 38.0, &credit, margin, credit_y, 0.3);
        paint(&mut img, &c, [0.98, 0.97, 0.94], 0.95);
    }
    img
}

fn framed(frame: &RgbImage, pal: &Palette, info: &Info, fonts: &Fonts, seed: u64) -> RgbImage {
    // Paper: warm off-white, or near-black for every other title.
    let light_paper = seed.is_multiple_of(2);
    let paper = if light_paper {
        [0.93, 0.91, 0.86]
    } else {
        mix_f(pal.shadow, [0.05, 0.05, 0.06], 0.5)
    };
    let ink = if light_paper {
        mix_f([0.10, 0.09, 0.08], pal.shadow, 0.3)
    } else {
        [0.93, 0.91, 0.86]
    };
    let mut img = RgbImage::from_pixel(W, H, to_rgb(paper));
    let margin = 84u32;
    let pic_w = W - 2 * margin;
    let pic_h = (pic_w as f32 * 1.22) as u32;
    let mut pic = cover(frame, pic_w, pic_h);
    grade(&mut pic, pal, 0.7);
    vignette(&mut pic, 0.2);
    if tagline_height(info, fonts, 140.0) > 0.0 {
        fade_up(&mut pic, pal.shadow, 0.0, 0.5);
    }
    imageops::overlay(&mut img, &pic, margin as i64, margin as i64);
    tagline_at(
        &mut img,
        info,
        fonts,
        [0.95, 0.93, 0.88],
        margin as f32 + 50.0,
        Align::Centre,
        140.0,
        true,
    );
    let text_top = (margin + pic_h) as f32 + 90.0;
    let width = W as f32 - 2.0 * margin as f32;
    let title = upper(&info.title);
    let tracking = 0.16;
    let credit = credit_line(info);
    let room = H as f32 - text_top - if credit.is_empty() { 60.0 } else { 120.0 };
    let b = fit_within(
        &fonts.cormorant,
        &title,
        width,
        room,
        2,
        150.0,
        tracking,
        1.08,
    );
    let mut m = new_mask();
    let end = draw_block(
        &mut m,
        &fonts.cormorant,
        &b,
        margin as f32,
        width,
        text_top,
        Align::Centre,
        tracking,
    );
    paint(&mut img, &m, ink, 1.0);
    if !credit.is_empty() {
        let mut c = new_mask();
        let size = 30.0;
        let cw = text_width(&fonts.oswald, size, &credit, 0.45);
        draw_mask(
            &mut c,
            &fonts.oswald,
            size,
            &credit,
            (W as f32 - cw) / 2.0,
            end + 66.0,
            0.45,
        );
        paint(&mut img, &c, ink, 0.75);
    }
    img
}

/// The frames on one sheet, four across, each numbered in its corner as its index in `frames`,
/// for a model to look at all of them at once. About 1280 pixels wide.
pub fn contact_sheet(frames: &[RgbImage]) -> RgbImage {
    let (cw, ch, gap) = (320u32, 180u32, 4u32);
    let cols = 4u32;
    let rows = (frames.len() as u32).div_ceil(cols).max(1);
    let mut sheet = RgbImage::from_pixel(
        cols * cw + (cols - 1) * gap,
        rows * ch + (rows - 1) * gap,
        Rgb([0, 0, 0]),
    );
    let fonts = Fonts::load();
    for (i, f) in frames.iter().enumerate() {
        let (x, y) = (
            (i as u32 % cols) * (cw + gap),
            (i as u32 / cols) * (ch + gap),
        );
        let cell = cover(f, cw, ch);
        imageops::overlay(&mut sheet, &cell, x as i64, y as i64);
        // a black tab with the number in white
        let label = i.to_string();
        let size = 34.0;
        let tw = text_width(&fonts.bebas, size, &label, 0.0);
        for yy in y..y + 40 {
            for xx in x..x + (tw as u32 + 18).min(cw) {
                sheet.put_pixel(xx, yy, Rgb([0, 0, 0]));
            }
        }
        let mut m = GrayImage::new(sheet.width(), sheet.height());
        draw_mask(
            &mut m,
            &fonts.bebas,
            size,
            &label,
            x as f32 + 9.0,
            y as f32 + 34.0,
            0.0,
        );
        paint(&mut sheet, &m, [1.0, 1.0, 1.0], 1.0);
    }
    sheet
}

fn to_rgb(c: [f32; 3]) -> Rgb<u8> {
    Rgb(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
}

fn mix_f(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(seed: u32) -> RgbImage {
        let mut img = RgbImage::new(640, 360);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let v = ((x * (7 + seed) + y * (3 + seed)) % 256) as u8;
            *p = Rgb([v, (v / 2).wrapping_add((seed * 40) as u8), 255 - v / 3]);
        }
        img
    }

    #[test]
    fn every_layout_makes_a_poster_of_the_right_size() {
        let frames: Vec<RgbImage> = (0..4).map(scene).collect();
        let info = Info {
            title: "The Long Way Home".into(),
            year: Some(2004),
            kind: Kind::Movie,
            label: None,
            tagline: Some("Some roads lead back".into()),
        };
        for s in Style::ALL {
            let p = make(&frames, &info, Some(s)).expect("poster");
            assert_eq!(p.dimensions(), (W, H), "{s:?}");
        }
    }

    #[test]
    fn nothing_usable_means_no_poster() {
        let black = vec![RgbImage::new(640, 360); 3];
        let info = Info {
            title: "X".into(),
            year: None,
            kind: Kind::Movie,
            label: None,
            tagline: None,
        };
        assert!(make(&black, &info, None).is_none());
    }

    #[test]
    fn a_title_keeps_its_seed() {
        assert_eq!(seed_of("Sintel", Some(2010)), seed_of("sintel", Some(2010)));
        assert_ne!(seed_of("Sintel", Some(2010)), seed_of("Sintel", Some(2011)));
    }

    #[test]
    fn a_direction_picks_and_rejects_frames() {
        let frames: Vec<RgbImage> = (0..4).map(scene).collect();
        let info = Info {
            title: "Pick".into(),
            year: None,
            kind: Kind::Movie,
            label: None,
            tagline: None,
        };
        // rejecting every frame leaves nothing to use
        let none = Direction {
            reject: vec![0, 1, 2, 3],
            ..Direction::default()
        };
        assert!(make_directed(&frames, &info, &none).is_none());
        // a preferred frame is the picture: framed style with frame 2 first matches frame 2 alone
        let dir = Direction {
            order: vec![2],
            style: Some(Style::OneSheet),
            ..Direction::default()
        };
        let a = make_directed(&frames, &info, &dir).unwrap();
        let b = make_directed(
            &frames[2..3],
            &info,
            &Direction {
                style: Some(Style::OneSheet),
                ..Direction::default()
            },
        )
        .unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn a_contact_sheet_has_every_frame() {
        let frames: Vec<RgbImage> = (0..12).map(scene).collect();
        let sheet = contact_sheet(&frames);
        assert_eq!(sheet.dimensions(), (4 * 320 + 3 * 4, 3 * 180 + 2 * 4));
        // the number tab is black with white figures in it
        assert!((0..40).any(|x| (0..40).any(|y| sheet.get_pixel(x, y).0[0] > 200)));
    }
}
