//! A background and ink colour picked from artwork. The ink always passes 4.5:1 on the background.

use image::DynamicImage;

/// WCAG relative luminance of an sRGB colour.
pub fn luminance(c: [u8; 3]) -> f64 {
    let f = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}

/// WCAG contrast ratio (1..21).
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

pub fn hex(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([v(0)?, v(2)?, v(4)?])
}

const INK_DARK: [u8; 3] = [0x14, 0x14, 0x14];
const INK_LIGHT: [u8; 3] = [0xFF, 0xF4, 0xE6];
const MIN_CONTRAST: f64 = 4.5;

fn mix(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    let m = |i: usize| {
        (a[i] as f64 + (b[i] as f64 - a[i] as f64) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [m(0), m(1), m(2)]
}

/// Pair an ink with `bg`, nudging the background lighter or darker until it reads at 4.5:1.
pub fn bg_and_ink(bg: [u8; 3]) -> ([u8; 3], [u8; 3]) {
    let ink = if contrast(bg, INK_DARK) >= contrast(bg, INK_LIGHT) {
        INK_DARK
    } else {
        INK_LIGHT
    };
    let towards = if ink == INK_DARK {
        [255, 255, 255]
    } else {
        [0, 0, 0]
    };
    let mut bg = bg;
    for _ in 0..40 {
        if contrast(bg, ink) >= MIN_CONTRAST {
            break;
        }
        bg = mix(bg, towards, 0.06);
    }
    (bg, ink)
}

/// The dominant colour of an image (favouring saturated, mid-tone pixels so a mostly black
/// poster with a red title yields red), as `(bg, ink)` hex strings.
pub fn from_image(img: &DynamicImage) -> (String, String) {
    let small = img.thumbnail(48, 48).to_rgb8();
    // 4 bits per channel buckets: (weight, r, g, b sums)
    let mut buckets = vec![(0f64, 0f64, 0f64, 0f64); 4096];
    for p in small.pixels() {
        let [r, g, b] = p.0;
        let (mx, mn) = (r.max(g).max(b) as f64, r.min(g).min(b) as f64);
        let sat = if mx == 0.0 { 0.0 } else { (mx - mn) / mx };
        let lum = luminance(p.0);
        // Near-white and near-black pixels are usually borders and letterboxing.
        let tone = if !(0.02..=0.9).contains(&lum) {
            0.25
        } else {
            1.0
        };
        let w = (0.3 + sat) * tone;
        let i = ((r >> 4) as usize) << 8 | ((g >> 4) as usize) << 4 | (b >> 4) as usize;
        let e = &mut buckets[i];
        e.0 += w;
        e.1 += r as f64 * w;
        e.2 += g as f64 * w;
        e.3 += b as f64 * w;
    }
    let best = buckets
        .iter()
        .filter(|b| b.0 > 0.0)
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let bg = match best {
        Some(b) => [
            (b.1 / b.0).round() as u8,
            (b.2 / b.0).round() as u8,
            (b.3 / b.0).round() as u8,
        ],
        None => [0x2B, 0x2B, 0x2E],
    };
    let (bg, ink) = bg_and_ink(bg);
    (hex(bg), hex(ink))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn contrast_known_values() {
        assert!((contrast([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 1e-9);
        assert!((contrast([255, 255, 255], [255, 255, 255]) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn every_colour_pairs_with_readable_ink() {
        // Sweep the RGB cube coarsely, including the awkward mid-tones.
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    let (bg, ink) = bg_and_ink([r as u8, g as u8, b as u8]);
                    assert!(
                        contrast(bg, ink) >= 4.5,
                        "{bg:?} {ink:?} {}",
                        contrast(bg, ink)
                    );
                }
            }
        }
    }

    #[test]
    fn picks_the_dominant_colour_and_readable_ink() {
        let mut img = RgbImage::from_pixel(100, 150, Rgb([200, 30, 40]));
        for x in 0..100 {
            for y in 0..10 {
                img.put_pixel(x, y, Rgb([0, 0, 0]));
            }
        }
        let (bg, ink) = from_image(&DynamicImage::ImageRgb8(img));
        let b = parse_hex(&bg).unwrap();
        assert!(b[0] > b[1] && b[0] > b[2], "red-ish background, got {bg}");
        assert!(contrast(b, parse_hex(&ink).unwrap()) >= 4.5);
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(parse_hex("#E8DCC4"), Some([0xE8, 0xDC, 0xC4]));
        assert_eq!(hex([0xE8, 0xDC, 0xC4]), "#E8DCC4");
        assert_eq!(parse_hex("E8DCC4"), None);
        assert_eq!(parse_hex("#E8DC"), None);
    }
}
