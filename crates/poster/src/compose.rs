//! Laying a poster out: grading the frame, the type, the finish.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{imageops, GrayImage, Luma, Rgb, RgbImage};

pub const W: u32 = 1000;
pub const H: u32 = 1500;

pub(crate) struct Fonts {
    pub bebas: FontRef<'static>,
    pub oswald: FontRef<'static>,
    pub playfair: FontRef<'static>,
    pub playfair_italic: FontRef<'static>,
    pub cormorant: FontRef<'static>,
    pub archivo: FontRef<'static>,
}

impl Fonts {
    pub fn load() -> Self {
        let f = |b: &'static [u8]| FontRef::try_from_slice(b).expect("bundled font");
        Self {
            bebas: f(include_bytes!("../fonts/BebasNeue_400Regular.ttf")),
            oswald: f(include_bytes!("../fonts/Oswald_600SemiBold.ttf")),
            playfair: f(include_bytes!("../fonts/PlayfairDisplay_900Black.ttf")),
            playfair_italic: f(include_bytes!(
                "../fonts/PlayfairDisplay_500Medium_Italic.ttf"
            )),
            cormorant: f(include_bytes!("../fonts/CormorantGaramond_500Medium.ttf")),
            archivo: f(include_bytes!("../fonts/ArchivoBlack_400Regular.ttf")),
        }
    }
}

// ---- colour --------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// The darkest common colour: backgrounds and the bottom of gradients.
    pub shadow: [f32; 3],
    /// A strong colour from the frame for accents and coloured titles.
    pub accent: [f32; 3],
    /// A light colour for type on dark.
    pub light: [f32; 3],
}

fn to_f(p: [u8; 3]) -> [f32; 3] {
    p.map(|c| c as f32 / 255.0)
}

fn to_u8(c: [f32; 3]) -> Rgb<u8> {
    Rgb(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
}

fn lum(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn sat(c: [f32; 3]) -> f32 {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    if mx <= 0.0 {
        0.0
    } else {
        (mx - mn) / mx
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

pub fn palette(img: &RgbImage) -> Palette {
    let s = imageops::resize(img, 96, 54, imageops::FilterType::Triangle);
    // Coarse colour histogram (4 bits a channel).
    let mut bins: std::collections::HashMap<u16, (u32, [f32; 3])> =
        std::collections::HashMap::new();
    let mut px: Vec<[f32; 3]> = Vec::with_capacity((s.width() * s.height()) as usize);
    for p in s.pixels() {
        let c = to_f(p.0);
        px.push(c);
        let k = ((p.0[0] as u16 >> 4) << 8) | ((p.0[1] as u16 >> 4) << 4) | (p.0[2] as u16 >> 4);
        let e = bins.entry(k).or_insert((0, [0.0; 3]));
        e.0 += 1;
        for i in 0..3 {
            e.1[i] += c[i];
        }
    }
    let mut common: Vec<(u32, [f32; 3])> = bins
        .into_values()
        .map(|(n, s)| (n, s.map(|v| v / n as f32)))
        .collect();
    common.sort_by_key(|c| std::cmp::Reverse(c.0));
    common.truncate(24);
    px.sort_by(|a, b| lum(*a).total_cmp(&lum(*b)));
    let dark_n = (px.len() / 5).max(1);
    let mut shadow = [0.0; 3];
    for c in &px[..dark_n] {
        for i in 0..3 {
            shadow[i] += c[i] / dark_n as f32;
        }
    }
    // Keep the shadow's hue but make it deep enough to set type on.
    let sl = lum(shadow).max(0.001);
    let target = sl.clamp(0.03, 0.09);
    shadow = shadow.map(|v| (v * target / sl).min(0.25));
    let accent = common
        .iter()
        .filter(|(_, c)| lum(*c) > 0.25 && lum(*c) < 0.85)
        .max_by(|a, b| {
            (sat(a.1) * (a.0 as f32).sqrt()).total_cmp(&(sat(b.1) * (b.0 as f32).sqrt()))
        })
        .map(|(_, c)| *c)
        .unwrap_or([0.85, 0.75, 0.55]);
    // Push the accent to a confident, readable tone.
    let accent = {
        let l = lum(accent).max(0.01);
        let lifted = accent.map(|v| (v * 0.62 / l).min(1.0));
        mix(lifted, [1.0, 1.0, 1.0], 0.08)
    };
    let light = mix([0.96, 0.95, 0.92], accent, 0.08);
    Palette {
        shadow,
        accent,
        light,
    }
}

/// A filmic grade: a gentle S-curve, shadows pulled towards the palette's shadow colour and
/// highlights warmed slightly, a little more saturation.
pub fn grade(img: &mut RgbImage, pal: &Palette, strength: f32) {
    let tint_low = mix([0.08, 0.16, 0.20], pal.shadow.map(|v| v * 3.0), 0.5);
    let tint_high = [1.0, 0.93, 0.82];
    for p in img.pixels_mut() {
        let c = to_f(p.0);
        let l = lum(c);
        let curve = |v: f32| {
            let s = v * v * (3.0 - 2.0 * v);
            v + (s - v) * 0.55 * strength
        };
        let mut o = c.map(curve);
        // saturation
        let lo = lum(o);
        o = o.map(|v| lo + (v - lo) * (1.0 + 0.18 * strength));
        let shadow_w = ((0.45 - l) / 0.45).clamp(0.0, 1.0) * 0.22 * strength;
        let high_w = ((l - 0.6) / 0.4).clamp(0.0, 1.0) * 0.12 * strength;
        o = mix(o, mix(o, tint_low, 1.0), shadow_w);
        o = [
            o[0] * mix([1.0; 3], tint_high, high_w)[0],
            o[1] * mix([1.0; 3], tint_high, high_w)[1],
            o[2] * mix([1.0; 3], tint_high, high_w)[2],
        ];
        *p = to_u8(o);
    }
}

/// Darkens the corners.
pub fn vignette(img: &mut RgbImage, amount: f32) {
    let (w, h) = img.dimensions();
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let r = (cx * cx + cy * cy).sqrt();
    for (x, y, p) in img.enumerate_pixels_mut() {
        let d = (((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / r).powf(2.2);
        let k = 1.0 - amount * d;
        *p = Rgb(p.0.map(|c| (c as f32 * k).clamp(0.0, 255.0) as u8));
    }
}

/// Fine film grain.
pub fn grain(img: &mut RgbImage, amount: f32, seed: u64) {
    let mut s = seed | 1;
    for p in img.pixels_mut() {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        let n = ((s % 1000) as f32 / 1000.0 - 0.5) * 2.0 * amount * 255.0;
        *p = Rgb(p.0.map(|c| (c as f32 + n).clamp(0.0, 255.0) as u8));
    }
}

/// Fades the image into `colour` between rows `from` and `to` (fraction of the height), and
/// solid below.
pub fn fade_down(img: &mut RgbImage, colour: [f32; 3], from: f32, to: f32) {
    let h = img.height() as f32;
    for (_, y, p) in img.enumerate_pixels_mut() {
        let t = ((y as f32 / h - from) / (to - from)).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        if t > 0.0 {
            *p = to_u8(mix(to_f(p.0), colour, t));
        }
    }
}

pub fn fade_up(img: &mut RgbImage, colour: [f32; 3], to: f32, strength: f32) {
    let h = img.height() as f32;
    for (_, y, p) in img.enumerate_pixels_mut() {
        let t = (1.0 - (y as f32 / h) / to).clamp(0.0, 1.0);
        let t = t * t * strength;
        if t > 0.0 {
            *p = to_u8(mix(to_f(p.0), colour, t));
        }
    }
}

/// Maps brightness onto two colours (a duotone).
pub fn duotone(img: &mut RgbImage, dark: [f32; 3], light: [f32; 3]) {
    for p in img.pixels_mut() {
        let l = lum(to_f(p.0));
        let l = (l - 0.08).max(0.0) / 0.84;
        let l = l.clamp(0.0, 1.0);
        let l = l * l * (3.0 - 2.0 * l);
        *p = to_u8(mix(dark, light, l));
    }
}

/// Scales `img` to cover `w`×`h` (cropping what overhangs, around the interesting part).
pub fn cover(img: &RgbImage, w: u32, h: u32) -> RgbImage {
    let cropped = crate::score::best_crop(img, w as f32 / h as f32);
    imageops::resize(&cropped, w, h, imageops::FilterType::Lanczos3)
}

// ---- type ----------------------------------------------------------------------------------

/// Width of `text` in pixels at `size`, with `tracking` extra space per letter (in ems).
pub fn text_width(font: &FontRef, size: f32, text: &str, tracking: f32) -> f32 {
    let f = font.as_scaled(PxScale::from(size));
    let mut w = 0.0;
    let mut prev = None;
    let n = text.chars().count();
    for (i, c) in text.chars().enumerate() {
        let g = f.glyph_id(c);
        if let Some(p) = prev {
            w += f.kern(p, g);
        }
        w += f.h_advance(g);
        if i + 1 < n {
            w += tracking * size;
        }
        prev = Some(g);
    }
    w
}

/// Draws `text` into a coverage mask with its left edge at `x` and its baseline at `y`.
pub fn draw_mask(
    mask: &mut GrayImage,
    font: &FontRef,
    size: f32,
    text: &str,
    x: f32,
    y: f32,
    tracking: f32,
) {
    let f = font.as_scaled(PxScale::from(size));
    let mut pen = x;
    let mut prev = None;
    for c in text.chars() {
        let id = f.glyph_id(c);
        if let Some(p) = prev {
            pen += f.kern(p, id);
        }
        let glyph = id.with_scale_and_position(PxScale::from(size), ab_glyph::point(pen, y));
        if let Some(o) = font.outline_glyph(glyph) {
            let b = o.px_bounds();
            o.draw(|gx, gy, cov| {
                let px = b.min.x as i32 + gx as i32;
                let py = b.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && (px as u32) < mask.width() && (py as u32) < mask.height() {
                    let cur = mask.get_pixel(px as u32, py as u32).0[0] as f32 / 255.0;
                    let v = (cur + cov * (1.0 - cur)).min(1.0);
                    mask.put_pixel(px as u32, py as u32, Luma([(v * 255.0) as u8]));
                }
            });
        }
        pen += f.h_advance(id) + tracking * size;
        prev = Some(id);
    }
}

/// Paints `colour` through `mask` (with `opacity`).
pub fn paint(img: &mut RgbImage, mask: &GrayImage, colour: [f32; 3], opacity: f32) {
    for (x, y, p) in img.enumerate_pixels_mut() {
        let a = mask.get_pixel(x, y).0[0] as f32 / 255.0 * opacity;
        if a > 0.0 {
            *p = to_u8(mix(to_f(p.0), colour, a));
        }
    }
}

/// A soft shadow behind type: the mask, blurred and darkened under it.
pub fn shadow(img: &mut RgbImage, mask: &GrayImage, colour: [f32; 3], radius: f32, opacity: f32) {
    let soft = imageops::blur(mask, radius);
    paint(img, &soft, colour, opacity);
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Centre,
}

/// One block of type: lines fitted to a width.
pub struct Block {
    pub lines: Vec<String>,
    pub size: f32,
    pub line_height: f32,
}

/// `fit`, then smaller if the block would be taller than `max_height`.
#[allow(clippy::too_many_arguments)]
pub fn fit_within(
    font: &FontRef,
    text: &str,
    width: f32,
    max_height: f32,
    max_lines: usize,
    max_size: f32,
    tracking: f32,
    leading: f32,
) -> Block {
    let mut b = fit(font, text, width, max_lines, max_size, tracking, leading);
    let h = block_height(font, &b);
    if h > max_height && h > 0.0 {
        let k = max_height / h;
        b.size *= k;
        b.line_height *= k;
    }
    b
}

/// Breaks `text` into at most `max_lines` balanced lines and finds the largest size (up to
/// `max_size`) at which every line fits `width`. Fewer lines win unless more are much bigger.
pub fn fit(
    font: &FontRef,
    text: &str,
    width: f32,
    max_lines: usize,
    max_size: f32,
    tracking: f32,
    leading: f32,
) -> Block {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut best: Option<(f32, Vec<String>)> = None;
    for lines in 1..=max_lines.min(words.len().max(1)) {
        let split = balanced(font, &words, lines, tracking);
        let widest = split
            .iter()
            .map(|l| text_width(font, 100.0, l, tracking))
            .fold(0.0, f32::max)
            .max(1.0);
        let size = (width / widest * 100.0).min(max_size);
        // A line more only if it buys at least a fifth more size.
        if best.as_ref().is_none_or(|(s, _)| size > s * 1.2) {
            best = Some((size, split));
        }
    }
    let (size, lines) = best.unwrap_or((max_size, vec![text.to_string()]));
    Block {
        lines,
        size,
        line_height: size * leading,
    }
}

/// Splits words into `n` lines of as even a width as possible.
fn balanced(font: &FontRef, words: &[&str], n: usize, tracking: f32) -> Vec<String> {
    if n <= 1 || words.len() <= 1 {
        return vec![words.join(" ")];
    }
    let n = n.min(words.len());
    // Small inputs: try every split point combination (titles are short).
    let mut best: (f32, Vec<String>) = (f32::MAX, vec![words.join(" ")]);
    let mut cuts = vec![0usize; n - 1];
    fn rec(
        font: &FontRef,
        words: &[&str],
        cuts: &mut Vec<usize>,
        i: usize,
        start: usize,
        tracking: f32,
        best: &mut (f32, Vec<String>),
    ) {
        if i == cuts.len() {
            let mut lines = Vec::new();
            let mut s = 0;
            for &c in cuts.iter() {
                lines.push(words[s..c].join(" "));
                s = c;
            }
            lines.push(words[s..].join(" "));
            let widest = lines
                .iter()
                .map(|l| text_width(font, 100.0, l, tracking))
                .fold(0.0, f32::max);
            if widest < best.0 {
                *best = (widest, lines);
            }
            return;
        }
        for c in start + 1..=words.len() - (cuts.len() - i) {
            cuts[i] = c;
            rec(font, words, cuts, i + 1, c, tracking, best);
        }
    }
    rec(font, words, &mut cuts, 0, 0, tracking, &mut best);
    best.1
}

/// Draws a fitted block; `top` is the top of the first line's capitals. Returns the bottom.
#[allow(clippy::too_many_arguments)]
pub fn draw_block(
    mask: &mut GrayImage,
    font: &FontRef,
    b: &Block,
    x: f32,
    width: f32,
    top: f32,
    align: Align,
    tracking: f32,
) -> f32 {
    let cap = cap_height(font, b.size);
    let mut baseline = top + cap;
    for line in &b.lines {
        let lw = text_width(font, b.size, line, tracking);
        let lx = match align {
            Align::Left => x,
            Align::Centre => x + (width - lw) / 2.0,
        };
        draw_mask(mask, font, b.size, line, lx, baseline, tracking);
        baseline += b.line_height;
    }
    baseline - b.line_height
}

/// Height of capital letters at `size` (from the "H" glyph).
pub fn cap_height(font: &FontRef, size: f32) -> f32 {
    let g = font.glyph_id('H').with_scale(PxScale::from(size));
    font.outline_glyph(g)
        .map(|o| o.px_bounds().height())
        .unwrap_or(size * 0.7)
}

/// Height of a block from the top of its first capitals to its last baseline.
pub fn block_height(font: &FontRef, b: &Block) -> f32 {
    cap_height(font, b.size) + b.line_height * (b.lines.len().saturating_sub(1)) as f32
}
