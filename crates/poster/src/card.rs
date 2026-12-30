//! Share cards: the 1200x630 picture a link preview (iMessage, Discord, WhatsApp) shows for a
//! shared film or show. The poster on the left over a blurred, darkened copy of the backdrop; on
//! the right what kind of title it is, its name, a line of facts, genres, the synopsis and who
//! made it. Drawn here, with the bundled fonts, so nothing is fetched while rendering.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{imageops, imageops::FilterType, GrayImage, Luma, Rgb, RgbImage};

pub const CARD_W: u32 = 1200;
pub const CARD_H: u32 = 630;

type C = [f32; 3];
const BG: C = [7.0 / 255.0, 8.0 / 255.0, 12.0 / 255.0];
const TEAL: C = [94.0 / 255.0, 234.0 / 255.0, 212.0 / 255.0];
const WHITE: C = [1.0, 1.0, 1.0];
const SOFT: C = [0.80, 0.83, 0.88];
const MUTED: C = [0.62, 0.66, 0.73];
const GOLD: C = [250.0 / 255.0, 204.0 / 255.0, 21.0 / 255.0];

struct Fonts {
    title: FontRef<'static>,
    label: FontRef<'static>,
    body: FontRef<'static>,
}

fn fonts() -> Fonts {
    let f = |b: &'static [u8]| FontRef::try_from_slice(b).expect("bundled font");
    Fonts {
        title: f(include_bytes!("../fonts/ArchivoBlack_400Regular.ttf")),
        label: f(include_bytes!("../fonts/Oswald_600SemiBold.ttf")),
        body: f(include_bytes!("../fonts/Geist-Variable.ttf")),
    }
}

/// What a card says. Every field is optional text: a line that is empty is left out.
#[derive(Debug, Clone, Default)]
pub struct Card {
    /// "MOVIE", "SHOW", "WATCH TOGETHER".
    pub label: String,
    pub title: String,
    /// The score out of 10, shown as a star before the facts.
    pub rating: Option<f32>,
    /// Year, runtime or seasons, age rating: joined with a dot.
    pub facts: Vec<String>,
    /// Up to three are drawn.
    pub genres: Vec<String>,
    pub synopsis: String,
    /// "Directed by" the names given.
    pub directed_by: String,
    /// "Starring" the names given.
    pub starring: String,
}

fn mix(a: C, b: C, t: f32) -> C {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn px(img: &RgbImage, x: i32, y: i32) -> Option<&Rgb<u8>> {
    (x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height())
        .then(|| img.get_pixel(x as u32, y as u32))
}

/// Paints `colour` over the pixel at (x, y) with `alpha`.
fn blend(img: &mut RgbImage, x: i32, y: i32, colour: C, alpha: f32) {
    if alpha <= 0.0 || px(img, x, y).is_none() {
        return;
    }
    let p = img.get_pixel_mut(x as u32, y as u32);
    let cur = p.0.map(|c| c as f32 / 255.0);
    let out = mix(cur, colour, alpha.min(1.0));
    *p = Rgb(out.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
}

// ---- type ----------------------------------------------------------------------------------

fn has(font: &FontRef, c: char) -> bool {
    font.glyph_id(c).0 != 0
}

/// `text` without the characters the font has no letter for (they would be drawn as boxes).
fn drawable(font: &FontRef, text: &str) -> String {
    let s: String = text
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| *c == ' ' || has(font, *c))
        .collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn width(font: &FontRef, size: f32, text: &str, tracking: f32) -> f32 {
    crate::compose::text_width(font, size, text, tracking)
}

/// Draws `text` with its left edge at `x` and its baseline at `y`.
#[allow(clippy::too_many_arguments)]
fn text(
    img: &mut RgbImage,
    font: &FontRef,
    size: f32,
    s: &str,
    x: f32,
    y: f32,
    colour: C,
    opacity: f32,
    tracking: f32,
) {
    let f = font.as_scaled(PxScale::from(size));
    let mut pen = x;
    let mut prev = None;
    for c in s.chars() {
        let id = f.glyph_id(c);
        if let Some(p) = prev {
            pen += f.kern(p, id);
        }
        let glyph = id.with_scale_and_position(PxScale::from(size), ab_glyph::point(pen, y));
        if let Some(o) = font.outline_glyph(glyph) {
            let b = o.px_bounds();
            o.draw(|gx, gy, cov| {
                blend(
                    img,
                    b.min.x as i32 + gx as i32,
                    b.min.y as i32 + gy as i32,
                    colour,
                    cov * opacity,
                );
            });
        }
        pen += f.h_advance(id) + tracking * size;
        prev = Some(id);
    }
}

/// `s` in lines no wider than `max_w`, at most `max_lines`; the last is cut with an ellipsis when
/// there is more. The flag says whether anything was cut.
fn wrap(
    font: &FontRef,
    size: f32,
    s: &str,
    max_w: f32,
    max_lines: usize,
    tracking: f32,
) -> (Vec<String>, bool) {
    let fits = |t: &str| width(font, size, t, tracking) <= max_w;
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let mut word = word.to_owned();
        loop {
            let trial = if cur.is_empty() {
                word.clone()
            } else {
                format!("{cur} {word}")
            };
            if fits(&trial) {
                cur = trial;
                break;
            }
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                continue;
            }
            // one word wider than the line: break it
            let mut head = String::new();
            for c in word.chars() {
                if fits(&format!("{head}{c}")) {
                    head.push(c);
                } else {
                    break;
                }
            }
            if head.is_empty() {
                return (lines, true);
            }
            word = word[head.len()..].to_owned();
            lines.push(head);
            if word.is_empty() {
                break;
            }
        }
        if lines.len() > max_lines {
            break;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    let cut = lines.len() > max_lines;
    lines.truncate(max_lines);
    if cut {
        if let Some(last) = lines.last_mut() {
            let dots = if has(font, '…') { "…" } else { "..." };
            let mut l = last.clone();
            while !l.is_empty() && !fits(&format!("{l}{dots}")) {
                l.pop();
            }
            *last = format!("{}{dots}", l.trim_end());
        }
    }
    (lines, cut)
}

// ---- shapes --------------------------------------------------------------------------------

/// How much of the pixel at (x, y) lies inside a rounded rectangle, 0 to 1.
fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (cx, cy) = (x + 0.5, y + 0.5);
    if cx < 0.0 || cy < 0.0 || cx > w || cy > h {
        return 0.0;
    }
    let qx = (cx - w / 2.0).abs() - (w / 2.0 - r);
    let qy = (cy - h / 2.0).abs() - (h / 2.0 - r);
    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
    (0.5 - d).clamp(0.0, 1.0)
}

#[allow(clippy::too_many_arguments)]
fn fill_rounded(img: &mut RgbImage, x: i32, y: i32, w: u32, h: u32, r: f32, colour: C, alpha: f32) {
    for yy in 0..h as i32 {
        for xx in 0..w as i32 {
            let c = rounded(xx as f32, yy as f32, w as f32, h as f32, r);
            blend(img, x + xx, y + yy, colour, c * alpha);
        }
    }
}

/// A five-pointed star centred at (cx, cy).
fn star(img: &mut RgbImage, cx: f32, cy: f32, r: f32, colour: C) {
    let pts: Vec<(f32, f32)> = (0..10)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
            let rad = if i % 2 == 0 { r } else { r * 0.40 };
            (cx + rad * a.cos(), cy + rad * a.sin())
        })
        .collect();
    let inside = |x: f32, y: f32| {
        let mut c = false;
        let mut j = pts.len() - 1;
        for i in 0..pts.len() {
            let (xi, yi) = pts[i];
            let (xj, yj) = pts[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                c = !c;
            }
            j = i;
        }
        c
    };
    for y in (cy - r).floor() as i32..=(cy + r).ceil() as i32 {
        for x in (cx - r).floor() as i32..=(cx + r).ceil() as i32 {
            let mut n = 0;
            for sy in 0..3 {
                for sx in 0..3 {
                    if inside(
                        x as f32 + (sx as f32 + 0.5) / 3.0,
                        y as f32 + (sy as f32 + 0.5) / 3.0,
                    ) {
                        n += 1;
                    }
                }
            }
            blend(img, x, y, colour, n as f32 / 9.0);
        }
    }
}

// ---- the card ------------------------------------------------------------------------------

fn decode(bytes: &[u8]) -> Option<RgbImage> {
    image::load_from_memory(bytes).ok().map(|i| i.to_rgb8())
}

/// The blurred, darkened backdrop: `src` cropped to the card's shape, blurred, then dimmed more
/// towards the right and the bottom where the type sits.
fn backdrop(src: &RgbImage) -> RgbImage {
    let (w, h) = src.dimensions();
    let want = CARD_W as f32 / CARD_H as f32;
    let (cw, ch) = if w as f32 / h as f32 > want {
        ((h as f32 * want) as u32, h)
    } else {
        (w, (w as f32 / want) as u32)
    };
    let crop = imageops::crop_imm(src, (w - cw) / 2, (h - ch) / 2, cw.max(1), ch.max(1)).to_image();
    let small = imageops::resize(&crop, 240, 126, FilterType::Triangle);
    let soft = imageops::blur(&small, 7.0);
    let mut out = imageops::resize(&soft, CARD_W, CARD_H, FilterType::Triangle);
    for (x, y, p) in out.enumerate_pixels_mut() {
        let c = p.0.map(|c| c as f32 / 255.0);
        let side = x as f32 / CARD_W as f32;
        let down = y as f32 / CARD_H as f32;
        let dark = (0.50 + 0.30 * side + 0.15 * down).min(0.94);
        *p = Rgb(mix(c, BG, dark).map(|v| (v * 255.0).round() as u8));
    }
    out
}

/// The poster fitted into 400x510, with rounded corners and a soft shadow, at (x, y).
fn place_poster(
    img: &mut RgbImage,
    poster: &RgbImage,
    x: i32,
    y: i32,
    max_w: u32,
    max_h: u32,
) -> (i32, u32) {
    let (pw, ph) = poster.dimensions();
    let scale = (max_w as f32 / pw as f32).min(max_h as f32 / ph as f32);
    let (w, h) = (
        ((pw as f32 * scale).round() as u32).max(1),
        ((ph as f32 * scale).round() as u32).max(1),
    );
    let y = y + (max_h as i32 - h as i32) / 2;
    let small = imageops::resize(poster, w, h, FilterType::Lanczos3);
    // shadow: the shape, blurred, a little lower
    let pad = 60u32;
    let mut m = GrayImage::new(w + 2 * pad, h + 2 * pad);
    for yy in 0..h {
        for xx in 0..w {
            let c = rounded(xx as f32, yy as f32, w as f32, h as f32, 18.0);
            m.put_pixel(xx + pad, yy + pad, Luma([(c * 255.0) as u8]));
        }
    }
    let m = imageops::blur(&m, 16.0);
    for yy in 0..m.height() {
        for xx in 0..m.width() {
            let a = m.get_pixel(xx, yy).0[0] as f32 / 255.0 * 0.65;
            blend(
                img,
                x - pad as i32 + xx as i32,
                y - pad as i32 + yy as i32 + 14,
                [0.0; 3],
                a,
            );
        }
    }
    for yy in 0..h {
        for xx in 0..w {
            let c = rounded(xx as f32, yy as f32, w as f32, h as f32, 18.0);
            if c > 0.0 {
                let p = small.get_pixel(xx, yy).0.map(|v| v as f32 / 255.0);
                blend(img, x + xx as i32, y + yy as i32, p, c);
            }
        }
    }
    (x + w as i32, h)
}

/// Draws the card. `poster` and `backdrop` are encoded images (JPEG, PNG); either may be missing,
/// or unreadable, and the card is drawn without it.
pub fn render(card: &Card, poster: Option<&[u8]>, backdrop_art: Option<&[u8]>) -> RgbImage {
    let f = fonts();
    let poster = poster.and_then(decode);
    let back = backdrop_art.and_then(decode);
    let mut img = match back.as_ref().or(poster.as_ref()) {
        Some(b) => backdrop(b),
        None => {
            // plain: the dark ground with a faint teal glow in the corner
            let mut img = RgbImage::from_pixel(CARD_W, CARD_H, Rgb(BG.map(|c| (c * 255.0) as u8)));
            for (x, y, p) in img.enumerate_pixels_mut() {
                let d = ((x as f32 - 1200.0).hypot(y as f32 - 0.0) / 900.0).min(1.0);
                let c = mix(mix(BG, TEAL, 0.10), BG, d.sqrt());
                *p = Rgb(c.map(|v| (v * 255.0).round() as u8));
            }
            img
        }
    };

    let (col_x, col_w) = match &poster {
        Some(p) => {
            let (right, _) = place_poster(&mut img, p, 64, 60, 400, 510);
            let x = right + 56;
            (x as f32, (CARD_W as i32 - 64 - x) as f32)
        }
        None => (72.0, 820.0),
    };

    // credits sit at the bottom; what is above them flows from the top
    let mut credits: Vec<(&str, String)> = Vec::new();
    for (lead, names) in [
        ("Directed by", &card.directed_by),
        ("Starring", &card.starring),
    ] {
        let n = drawable(&f.body, names);
        if !n.is_empty() {
            credits.push((lead, n));
        }
    }
    let credits_top = CARD_H as f32 - 56.0 - credits.len() as f32 * 32.0;

    let mut y = 92.0;
    let label = drawable(&f.label, &card.label.to_uppercase());
    if !label.is_empty() {
        text(&mut img, &f.label, 24.0, &label, col_x, y, TEAL, 1.0, 0.16);
        y += 18.0;
    }

    let title = {
        let t = drawable(&f.title, &card.title);
        if t.is_empty() {
            "Shared on Tachyon".to_owned()
        } else {
            t
        }
    };
    let mut size = 64.0;
    let mut lines;
    loop {
        let (l, cut) = wrap(&f.title, size, &title, col_w, 2, 0.0);
        lines = l;
        if !cut || size <= 44.0 {
            break;
        }
        size -= 6.0;
    }
    for l in &lines {
        y += size * 1.12;
        text(&mut img, &f.title, size, l, col_x, y, WHITE, 1.0, 0.0);
    }

    // rating star and facts
    let facts = card
        .facts
        .iter()
        .map(|s| drawable(&f.body, s))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let rating = card
        .rating
        .filter(|r| *r > 0.0)
        .map(|r| format!("{:.1}", r.min(10.0)));
    if rating.is_some() || !facts.is_empty() {
        y += 44.0;
        let mut x = col_x;
        if let Some(r) = &rating {
            star(&mut img, x + 11.0, y - 9.0, 11.5, GOLD);
            x += 30.0;
            text(&mut img, &f.body, 27.0, r, x, y, WHITE, 1.0, 0.0);
            x += width(&f.body, 27.0, r, 0.0);
            if !facts.is_empty() {
                text(&mut img, &f.body, 27.0, " · ", x, y, MUTED, 1.0, 0.0);
                x += width(&f.body, 27.0, " · ", 0.0);
            }
        }
        if !facts.is_empty() {
            let (l, _) = wrap(&f.body, 27.0, &facts, col_w - (x - col_x), 1, 0.0);
            if let Some(l) = l.first() {
                text(&mut img, &f.body, 27.0, l, x, y, SOFT, 1.0, 0.0);
            }
        }
    }

    // genre pills
    let genres: Vec<String> = card
        .genres
        .iter()
        .map(|g| drawable(&f.body, g))
        .filter(|g| !g.is_empty() && g.chars().count() <= 24)
        .take(3)
        .collect();
    if !genres.is_empty() {
        y += 26.0;
        let mut x = col_x;
        for g in &genres {
            let w = width(&f.body, 20.0, g, 0.0) + 32.0;
            if x + w > col_x + col_w {
                break;
            }
            fill_rounded(
                &mut img,
                x as i32,
                y as i32,
                w.ceil() as u32,
                36,
                18.0,
                WHITE,
                0.13,
            );
            text(
                &mut img,
                &f.body,
                20.0,
                g,
                x + 16.0,
                y + 25.0,
                WHITE,
                0.92,
                0.0,
            );
            x += w + 10.0;
        }
        y += 36.0;
    }

    // synopsis: up to three lines, fewer when the credits need the room
    let syn = drawable(&f.body, &card.synopsis);
    if !syn.is_empty() {
        y += 22.0;
        let room = ((credits_top - 14.0 - y) / 33.0).floor().clamp(0.0, 3.0) as usize;
        if room > 0 {
            let (l, _) = wrap(&f.body, 23.0, &syn, col_w, room, 0.0);
            for line in l {
                y += 33.0;
                text(
                    &mut img,
                    &f.body,
                    23.0,
                    &line,
                    col_x,
                    y - 8.0,
                    SOFT,
                    0.95,
                    0.0,
                );
            }
        }
    }

    // credits and the mark
    let mark = "Tachyon";
    let mark_w = width(&f.title, 24.0, mark, 0.0);
    let credit_w = (col_w - mark_w - 40.0).max(200.0);
    for (i, (lead, names)) in credits.iter().enumerate() {
        let base = credits_top + 32.0 * (i as f32 + 1.0) - 6.0;
        let lead_w = width(&f.body, 21.0, lead, 0.0) + 10.0;
        text(&mut img, &f.body, 21.0, lead, col_x, base, MUTED, 1.0, 0.0);
        let (l, _) = wrap(&f.body, 21.0, names, credit_w - lead_w, 1, 0.0);
        if let Some(l) = l.first() {
            text(
                &mut img,
                &f.body,
                21.0,
                l,
                col_x + lead_w,
                base,
                WHITE,
                0.95,
                0.0,
            );
        }
    }
    text(
        &mut img,
        &f.title,
        24.0,
        mark,
        CARD_W as f32 - 64.0 - mark_w,
        CARD_H as f32 - 50.0,
        TEAL,
        0.9,
        0.0,
    );
    img
}

/// The card as a JPEG (small enough for every chat app's limit).
pub fn render_jpeg(card: &Card, poster: Option<&[u8]>, backdrop_art: Option<&[u8]>) -> Vec<u8> {
    jpeg(&render(card, poster, backdrop_art))
}

fn jpeg(img: &RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 84)
        .encode_image(img)
        .expect("encoding to memory");
    out
}

/// The card for a link that has nothing to show: the name and a line, no title.
pub fn generic_jpeg() -> Vec<u8> {
    jpeg(&render(
        &Card {
            title: "Tachyon".into(),
            synopsis: "Open this link in Tachyon to watch.".into(),
            ..Card::default()
        },
        None,
        None,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(w: u32, h: u32) -> Vec<u8> {
        let img = RgbImage::from_fn(w, h, |x, y| {
            Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 120])
        });
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn full() -> Card {
        Card {
            label: "Movie".into(),
            title: "Everything Everywhere All at Once and Other Long Names".into(),
            rating: Some(7.4),
            facts: vec!["2015".into(), "2h 47m".into(), "R 18+".into()],
            genres: vec!["Drama".into(), "Science Fiction".into(), "Comedy".into(), "Fourth".into()],
            synopsis: "An aging Chinese immigrant is swept up in an insane adventure in which she alone can save the world by exploring other universes connecting with the lives she could have led. ".repeat(2),
            directed_by: "Daniel Kwan, Daniel Scheinert".into(),
            starring: "Michelle Yeoh, Stephanie Hsu, Ke Huy Quan".into(),
        }
    }

    #[test]
    fn a_card_is_a_1200_by_630_jpeg() {
        let bytes = render_jpeg(&full(), Some(&photo(300, 450)), Some(&photo(640, 360)));
        let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (CARD_W, CARD_H));
        assert!(bytes.len() < 300_000, "{} bytes", bytes.len());
    }

    #[test]
    fn a_card_without_art_is_still_drawn() {
        let img = render(&full(), None, None);
        assert_eq!(img.dimensions(), (CARD_W, CARD_H));
        // type was drawn: not a flat picture
        let first = img.get_pixel(5, 600).0;
        assert!(
            img.pixels().any(|p| p.0[0] > 200 && p.0[1] > 200),
            "{first:?}"
        );
    }

    #[test]
    fn unreadable_art_is_left_out() {
        let img = render(&full(), Some(b"not an image"), Some(b"nor this"));
        assert_eq!(img.dimensions(), (CARD_W, CARD_H));
    }

    #[test]
    fn missing_lines_are_skipped() {
        let bare = Card {
            title: "Alone".into(),
            ..Card::default()
        };
        let img = render(&bare, None, None);
        assert_eq!(img.dimensions(), (CARD_W, CARD_H));
        assert!(!generic_jpeg().is_empty());
    }

    #[test]
    fn letters_the_font_lacks_are_dropped() {
        let f = fonts();
        assert_eq!(drawable(&f.body, "Ab 映画 cd"), "Ab cd");
        assert_eq!(drawable(&f.body, "映画"), "");
    }

    #[test]
    fn wrapping_cuts_with_an_ellipsis() {
        let f = fonts();
        let (l, cut) = wrap(
            &f.body,
            23.0,
            "one two three four five six seven eight nine ten",
            100.0,
            2,
            0.0,
        );
        assert_eq!(l.len(), 2);
        assert!(
            cut && (l[1].ends_with('…') || l[1].ends_with("...")),
            "{l:?}"
        );
        let (l, cut) = wrap(&f.body, 23.0, "short", 100.0, 2, 0.0);
        assert_eq!((l, cut), (vec!["short".to_owned()], false));
        let (l, _) = wrap(
            &f.body,
            23.0,
            "Supercalifragilisticexpialidocious_and_more_and_more_and_more",
            150.0,
            3,
            0.0,
        );
        assert!(l.iter().all(|x| width(&f.body, 23.0, x, 0.0) <= 150.0));
    }
}
