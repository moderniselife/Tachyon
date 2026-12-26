//! Which frames of a video are worth putting on a poster.
//!
//! A good poster frame is sharp, well exposed, has contrast and colour, and usually a person in
//! it. Bad ones are black or white flashes, motion blur, fades, title cards and credits. Each
//! frame gets a score from a few cheap measurements on a small copy, plus a map of where the
//! interesting part is, used to crop it.

use image::{imageops, GrayImage, RgbImage};

/// What was measured on one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// Mean brightness, 0 to 1.
    pub mean: f32,
    /// Spread of brightness (standard deviation), 0 to ~0.5.
    pub contrast: f32,
    /// Variance of the Laplacian on the small copy: higher is sharper.
    pub sharpness: f32,
    /// Hasler and Süsstrunk's colourfulness, 0 to ~1.
    pub colour: f32,
    /// Share of pixels that look like skin.
    pub skin: f32,
    /// Share of near-black pixels.
    pub dark: f32,
    /// Faces found, and the share of the frame the biggest one covers.
    pub faces: u32,
    pub face_area: f32,
    /// Lines of on-screen text found (titles, credits, captions, signs).
    pub text_lines: u32,
    /// Overall, 0 to 1; 0 for frames that shouldn't be used at all.
    pub score: f32,
}

/// Removes black bars (letterbox and pillarbox) from a frame.
pub fn trim_bars(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let row_dark = |y: u32| {
        (0..w)
            .step_by(4)
            .map(|x| luma(img.get_pixel(x, y).0))
            .sum::<f32>()
            / (w as f32 / 4.0).ceil()
            < 0.045
    };
    let col_dark = |x: u32| {
        (0..h)
            .step_by(4)
            .map(|y| luma(img.get_pixel(x, y).0))
            .sum::<f32>()
            / (h as f32 / 4.0).ceil()
            < 0.045
    };
    let (mut top, mut bottom) = (0, h);
    while top < h / 3 && row_dark(top) {
        top += 1;
    }
    while bottom > h - h / 3 && row_dark(bottom - 1) {
        bottom -= 1;
    }
    let (mut left, mut right) = (0, w);
    while left < w / 3 && col_dark(left) {
        left += 1;
    }
    while right > w - w / 3 && col_dark(right - 1) {
        right -= 1;
    }
    if top == 0 && bottom == h && left == 0 && right == w {
        return img.clone();
    }
    imageops::crop_imm(img, left, top, right - left, bottom - top).to_image()
}

pub(crate) fn luma(p: [u8; 3]) -> f32 {
    (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0
}

fn is_skin(p: [u8; 3]) -> bool {
    let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    let cb = 128.0 - 0.168_736 * r - 0.331_264 * g + 0.5 * b;
    let cr = 128.0 + 0.5 * r - 0.418_688 * g - 0.081_312 * b;
    y > 50.0 && (80.0..=125.0).contains(&cb) && (135.0..=170.0).contains(&cr)
}

/// A copy about 320 pixels wide, for measuring.
fn small(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let nw = 320.min(w).max(1);
    let nh = ((h as f32 * nw as f32 / w as f32).round() as u32).max(1);
    imageops::resize(img, nw, nh, imageops::FilterType::Triangle)
}

pub fn measure(img: &RgbImage) -> Metrics {
    let s = small(img);
    let n = (s.width() * s.height()) as f32;
    let (mut sum, mut sq, mut skin, mut dark) = (0.0f32, 0.0f32, 0usize, 0usize);
    let (mut rg_s, mut rg_q, mut yb_s, mut yb_q) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for p in s.pixels() {
        let l = luma(p.0);
        sum += l;
        sq += l * l;
        if l < 0.07 {
            dark += 1;
        }
        if is_skin(p.0) {
            skin += 1;
        }
        let (r, g, b) = (
            p.0[0] as f32 / 255.0,
            p.0[1] as f32 / 255.0,
            p.0[2] as f32 / 255.0,
        );
        let rg = r - g;
        let yb = 0.5 * (r + g) - b;
        rg_s += rg;
        rg_q += rg * rg;
        yb_s += yb;
        yb_q += yb * yb;
    }
    let mean = sum / n;
    let contrast = (sq / n - mean * mean).max(0.0).sqrt();
    let (rg_m, yb_m) = (rg_s / n, yb_s / n);
    let rg_sd = (rg_q / n - rg_m * rg_m).max(0.0).sqrt();
    let yb_sd = (yb_q / n - yb_m * yb_m).max(0.0).sqrt();
    let colour = (rg_sd * rg_sd + yb_sd * yb_sd).sqrt() + 0.3 * (rg_m * rg_m + yb_m * yb_m).sqrt();

    let g: GrayImage = imageops::grayscale(&s);
    let (w, h) = g.dimensions();
    let (mut ls, mut lq, mut ln) = (0.0f64, 0.0f64, 0.0f64);
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let c = g.get_pixel(x, y).0[0] as f64;
            let lap = g.get_pixel(x - 1, y).0[0] as f64
                + g.get_pixel(x + 1, y).0[0] as f64
                + g.get_pixel(x, y - 1).0[0] as f64
                + g.get_pixel(x, y + 1).0[0] as f64
                - 4.0 * c;
            ls += lap;
            lq += lap * lap;
            ln += 1.0;
        }
    }
    let sharpness = if ln > 0.0 {
        (lq / ln - (ls / ln).powi(2)) as f32
    } else {
        0.0
    };

    let found = faces(img);
    let (iw, ih) = img.dimensions();
    let face_area = found
        .iter()
        .map(|f| (f.2 * f.3) as f32 / (iw * ih) as f32)
        .fold(0.0, f32::max);
    let text_lines = text_lines(img);
    let mut m = Metrics {
        mean,
        contrast,
        sharpness,
        colour,
        skin: skin as f32 / n,
        dark: dark as f32 / n,
        faces: found.len() as u32,
        face_area,
        text_lines,
        score: 0.0,
    };
    m.score = score(&m);
    m
}

/// The overall score: 0 for frames not to use, otherwise 0 to 1.
pub fn score(m: &Metrics) -> f32 {
    // Flashes, fades, near-black frames and flat ones (a sky, a wall, a title card on black).
    if m.mean < 0.09 || m.mean > 0.88 || m.contrast < 0.05 || m.dark > 0.72 {
        return 0.0;
    }
    let exposure = (1.0 - ((m.mean - 0.42).abs() * 2.2)).clamp(0.0, 1.0);
    let contrast = (m.contrast / 0.24).clamp(0.0, 1.0);
    // Laplacian variance is very spread out: compare on a log scale (blurred ~<60, crisp ~>600).
    let sharp =
        ((m.sharpness.max(1.0).ln() - 60f32.ln()) / (900f32.ln() - 60f32.ln())).clamp(0.0, 1.0);
    let colour = (m.colour / 0.45).clamp(0.0, 1.0);
    // Some skin means someone is in shot; a frame that is mostly skin is a close-up of a hand.
    // Posters are about people: a face in shot counts for most.
    // Skin over most of the frame is warm light, not a face.
    // A face the detector is sure of, best when it fills a good part of the frame (a close-up,
    // not a crowd); without one, a little credit for skin tones (drawn or masked faces).
    let people = if m.faces > 0 {
        0.75 + 0.25 * (m.face_area / 0.04).clamp(0.0, 1.0)
    } else if m.skin > 0.35 {
        0.1
    } else {
        (m.skin / 0.06).clamp(0.0, 1.0) * 0.45
    };
    let s = (0.20 * exposure + 0.16 * contrast + 0.24 * sharp + 0.10 * colour + 0.30 * people)
        .clamp(0.0, 1.0);
    // Credits, title cards, captions: a poster with someone else's type on it looks wrong.
    match m.text_lines {
        0 => s,
        1 => s * 0.55,
        _ => s * 0.15,
    }
}

/// Lines of type in a frame. Type is short, dense, high-contrast strokes on an even ground,
/// laid out in rows: count cells with many sharp light-dark changes over a mostly flat
/// background (foliage and hair have the changes but no flat ground), then rows of such cells
/// running side by side.
pub fn text_lines(img: &RgbImage) -> u32 {
    let (w, h) = img.dimensions();
    let nw = 640.min(w).max(1);
    let nh = ((h as f32 * nw as f32 / w as f32).round() as u32).max(1);
    let g = imageops::grayscale(&imageops::resize(
        img,
        nw,
        nh,
        imageops::FilterType::Triangle,
    ));
    let (cw, ch) = (16u32, 8u32);
    let cols = nw / cw;
    let rows = nh / ch;
    let mut texty = vec![false; (cols * rows) as usize];
    for r in 0..rows {
        for c in 0..cols {
            let mut px: Vec<u8> = Vec::with_capacity((cw * ch) as usize);
            let mut changes = 0u32;
            for y in r * ch..(r + 1) * ch {
                let mut prev: Option<u8> = None;
                for x in c * cw..(c + 1) * cw {
                    let v = g.get_pixel(x, y).0[0];
                    px.push(v);
                    if let Some(p) = prev {
                        if (v as i32 - p as i32).abs() > 48 {
                            changes += 1;
                        }
                    }
                    prev = Some(v);
                }
            }
            px.sort_unstable();
            let median = px[px.len() / 2] as i32;
            let flat = px
                .iter()
                .filter(|&&v| (v as i32 - median).abs() <= 14)
                .count() as f32
                / px.len() as f32;
            let spread = px[px.len() * 95 / 100] as i32 - px[px.len() * 5 / 100] as i32;
            // strokes: several sharp changes per pixel row, strong contrast, mostly flat ground
            texty[(r * cols + c) as usize] = changes >= 2 * ch && spread > 90 && flat >= 0.5;
        }
    }
    // A line: three or more texty cells close together in one cell row (gaps of one allowed).
    let mut lines = 0;
    let mut prev_row_had = false;
    for r in 0..rows {
        let mut run = 0;
        let mut gap = 0;
        let mut found = false;
        for c in 0..cols {
            if texty[(r * cols + c) as usize] {
                run += 1;
                gap = 0;
                if run >= 3 {
                    found = true;
                }
            } else {
                gap += 1;
                if gap > 1 {
                    run = 0;
                }
            }
        }
        // a line of type spans about two cell rows: count each band once
        if found && !prev_row_had {
            lines += 1;
        }
        prev_row_had = found;
    }
    lines
}

/// Faces in a frame, as (x, y, width, height) in the frame's pixels. Frontal faces of real people;
/// drawn ones are mostly missed, which the skin measure stands in for.
pub fn faces(img: &RgbImage) -> Vec<(u32, u32, u32, u32)> {
    use std::sync::OnceLock;
    static MODEL: OnceLock<Option<rustface::Model>> = OnceLock::new();
    let Some(model) = MODEL
        .get_or_init(|| {
            rustface::read_model(std::io::Cursor::new(
                &include_bytes!("../models/seeta_fd_frontal_v1.0.bin")[..],
            ))
            .ok()
        })
        .clone()
    else {
        return Vec::new();
    };
    let (w, h) = img.dimensions();
    let nw = 480.min(w).max(1);
    let nh = ((h as f32 * nw as f32 / w as f32).round() as u32).max(1);
    let g = imageops::grayscale(&imageops::resize(
        img,
        nw,
        nh,
        imageops::FilterType::Triangle,
    ));
    let mut d = rustface::create_detector_with_model(model);
    d.set_min_face_size(28);
    d.set_score_thresh(3.0);
    d.set_pyramid_scale_factor(0.8);
    d.set_slide_window_step(4, 4);
    let k = w as f32 / nw as f32;
    d.detect(&rustface::ImageData::new(g.as_raw(), nw, nh))
        .into_iter()
        .map(|f| {
            let b = f.bbox();
            (
                (b.x().max(0) as f32 * k) as u32,
                (b.y().max(0) as f32 * k) as u32,
                (b.width() as f32 * k) as u32,
                (b.height() as f32 * k) as u32,
            )
        })
        .collect()
}

/// Where the interesting part of a frame is: edges, skin and faces, smoothed. Values 0 to 255.
pub fn interest(img: &RgbImage) -> GrayImage {
    interest_with(img, &faces(img))
}

/// `interest`, with the faces already found (so they are not looked for twice).
pub fn interest_with(img: &RgbImage, faces: &[(u32, u32, u32, u32)]) -> GrayImage {
    let s = small(img);
    let g = imageops::grayscale(&s);
    let (w, h) = g.dimensions();
    let mut out = GrayImage::new(w, h);
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let p = |dx: i32, dy: i32| {
                g.get_pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32)
                    .0[0] as f32
            };
            let gx = p(1, -1) + 2.0 * p(1, 0) + p(1, 1) - p(-1, -1) - 2.0 * p(-1, 0) - p(-1, 1);
            let gy = p(-1, 1) + 2.0 * p(0, 1) + p(1, 1) - p(-1, -1) - 2.0 * p(0, -1) - p(1, -1);
            let mut v = (gx * gx + gy * gy).sqrt() / 4.0;
            if is_skin(s.get_pixel(x, y).0) {
                v += 90.0;
            }
            out.put_pixel(x, y, image::Luma([v.min(255.0) as u8]));
        }
    }
    // Faces outweigh everything else: the crop keeps them in.
    let k = w as f32 / img.width() as f32;
    for &(fx, fy, fw, fh) in faces {
        let (x0, y0) = ((fx as f32 * k) as u32, (fy as f32 * k) as u32);
        let (x1, y1) = (((fx + fw) as f32 * k) as u32, ((fy + fh) as f32 * k) as u32);
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                out.put_pixel(x, y, image::Luma([255]));
            }
        }
    }
    imageops::blur(&out, 6.0)
}

/// The best crop of `img` with aspect `w:h`, placed over the most interesting part.
pub fn best_crop(img: &RgbImage, aspect: f32) -> RgbImage {
    let (iw, ih) = img.dimensions();
    let (cw, ch) = if iw as f32 / ih as f32 > aspect {
        (((ih as f32) * aspect) as u32, ih)
    } else {
        (iw, ((iw as f32) / aspect) as u32)
    };
    let cw = cw.clamp(1, iw);
    let ch = ch.clamp(1, ih);
    let map = interest(img);
    let (mw, mh) = map.dimensions();
    let sx = mw as f32 / iw as f32;
    let sy = mh as f32 / ih as f32;
    // Column (or row) sums of interest, then the window with the most of it.
    let horizontal = cw < iw;
    let len = if horizontal { mw } else { mh };
    let mut line = vec![0f32; len as usize];
    for y in 0..mh {
        for x in 0..mw {
            let v = map.get_pixel(x, y).0[0] as f32;
            if horizontal {
                line[x as usize] += v;
            } else {
                line[y as usize] += v;
            }
        }
    }
    let win = if horizontal {
        ((cw as f32) * sx) as usize
    } else {
        ((ch as f32) * sy) as usize
    }
    .max(1)
    .min(line.len());
    let mut best = (0usize, f32::MIN);
    let mut acc: f32 = line[..win].iter().sum();
    let centre = (line.len() - win) as f32 / 2.0;
    for start in 0..=(line.len() - win) {
        if start > 0 {
            acc += line[start + win - 1] - line[start - 1];
        }
        // A slight pull towards the middle, so ties don't hug an edge.
        let v = acc * (1.0 - 0.15 * ((start as f32 - centre).abs() / centre.max(1.0)));
        if v > best.1 {
            best = (start, v);
        }
    }
    let (x, y) = if horizontal {
        (((best.0 as f32) / sx) as u32, 0)
    } else {
        (0, ((best.0 as f32) / sy) as u32)
    };
    let x = x.min(iw - cw);
    let y = y.min(ih - ch);
    imageops::crop_imm(img, x, y, cw, ch).to_image()
}

/// Frames ordered best first, leaving out unusable ones and near-duplicates of a better one.
pub fn rank(frames: &[RgbImage]) -> Vec<(usize, Metrics)> {
    let mut scored: Vec<(usize, Metrics)> = frames
        .iter()
        .enumerate()
        .map(|(i, f)| (i, measure(f)))
        .filter(|(_, m)| m.score > 0.0)
        .collect();
    scored.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
    let thumbs: Vec<Vec<f32>> = frames.iter().map(thumb).collect();
    let mut kept: Vec<(usize, Metrics)> = Vec::new();
    for (i, m) in scored {
        if kept
            .iter()
            .all(|(j, _)| distance(&thumbs[i], &thumbs[*j]) > 0.06)
        {
            kept.push((i, m));
        }
    }
    kept
}

fn thumb(img: &RgbImage) -> Vec<f32> {
    imageops::resize(img, 16, 9, imageops::FilterType::Triangle)
        .pixels()
        .flat_map(|p| p.0.map(|c| c as f32 / 255.0))
        .collect()
}

fn distance(a: &[f32], b: &[f32]) -> f32 {
    (a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>() / a.len() as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(v: u8) -> RgbImage {
        RgbImage::from_pixel(320, 180, image::Rgb([v, v, v]))
    }

    #[test]
    fn black_white_and_flat_frames_are_unusable() {
        assert_eq!(measure(&solid(0)).score, 0.0);
        assert_eq!(measure(&solid(250)).score, 0.0);
        assert_eq!(measure(&solid(120)).score, 0.0);
    }

    #[test]
    fn a_busy_frame_beats_a_soft_one() {
        let mut busy = RgbImage::new(320, 180);
        for (x, y, p) in busy.enumerate_pixels_mut() {
            *p = image::Rgb([
                ((x * 7 + y * 3) % 256) as u8,
                ((x * 13) % 200) as u8 + 30,
                ((y * 11) % 180) as u8 + 40,
            ]);
        }
        let soft = imageops::blur(&busy, 8.0);
        assert!(measure(&busy).score > measure(&soft).score);
    }

    #[test]
    fn letterbox_bars_are_trimmed() {
        let mut img = RgbImage::from_pixel(400, 300, image::Rgb([0, 0, 0]));
        for y in 50..250 {
            for x in 0..400 {
                img.put_pixel(x, y, image::Rgb([200, 120, 60]));
            }
        }
        let t = trim_bars(&img);
        assert_eq!(t.dimensions(), (400, 200));
    }

    #[test]
    fn rows_of_type_are_found_and_scenes_are_not() {
        let mut card = RgbImage::from_pixel(1280, 720, image::Rgb([8, 8, 10]));
        // three lines of "letters": thin bright strokes in rows on a flat dark ground
        for (row, y0) in [200u32, 330, 460].iter().enumerate() {
            for x0 in (300..980).step_by(22) {
                if (x0 / 22 + row as u32).is_multiple_of(7) {
                    continue; // word gaps
                }
                for y in *y0..y0 + 48 {
                    for x in x0..x0 + 4 {
                        card.put_pixel(x, y, image::Rgb([240, 240, 240]));
                    }
                    if y % 24 < 4 {
                        for x in x0..x0 + 14 {
                            card.put_pixel(x, y, image::Rgb([240, 240, 240]));
                        }
                    }
                }
            }
        }
        assert!(text_lines(&card) >= 2, "{}", text_lines(&card));
        // a smooth gradient with a soft shape is a picture, not type
        let mut scene = RgbImage::new(1280, 720);
        for (x, y, p) in scene.enumerate_pixels_mut() {
            let d = (((x as f32 - 640.0).powi(2) + (y as f32 - 360.0).powi(2)).sqrt() / 4.0) as u8;
            *p = image::Rgb([200u8.saturating_sub(d), 120, 60u8.saturating_add(d / 2)]);
        }
        assert_eq!(text_lines(&scene), 0);
        // and type costs a frame its place
        let mut m = Metrics {
            mean: 0.45,
            contrast: 0.22,
            sharpness: 0.5,
            colour: 0.4,
            skin: 0.1,
            dark: 0.1,
            faces: 1,
            face_area: 0.05,
            text_lines: 0,
            score: 0.0,
        };
        let clean = score(&m);
        assert!(clean > 0.3, "{clean}");
        m.text_lines = 1;
        assert!(score(&m) < clean * 0.6);
        m.text_lines = 3;
        assert!(score(&m) < clean * 0.2);
    }
}
