//! Where to keep in view when a wide picture is cropped to a tall (or any other) shape: one
//! point, `x` and `y` from 0 (left, top) to 1 (right, bottom).
//!
//! Faces first: frontal faces the detector finds, the biggest ones weighted by their area. A
//! picture with none (animation, creatures, landscapes, faces turned away) falls back to the
//! most detailed part: edges and skin tones, smoothed, the same map posters are cropped with. That
//! is a heuristic, not understanding: it finds where the picture is busiest, which is usually the
//! subject, and keeps a slight pull towards the middle so a flat picture stays centred.

use image::RgbImage;

use crate::score;

/// How a focus point was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Faces,
    Detail,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Method::Faces => "faces",
            Method::Detail => "detail",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Focus {
    pub x: f32,
    pub y: f32,
    pub method: Method,
}

/// Faces smaller than this share of the biggest one are ignored (a face in the background must
/// not drag the point away from the one in front).
const MIN_SHARE: f32 = 0.4;

/// The focus point of a picture.
pub fn focus_of(img: &RgbImage) -> Focus {
    let (w, h) = img.dimensions();
    let faces = score::faces(img);
    if let Some((x, y)) = from_faces(&faces, w, h) {
        return Focus {
            x,
            y,
            method: Method::Faces,
        };
    }
    let (x, y) = from_interest(&score::interest_with(img, &[]));
    Focus {
        x,
        y,
        method: Method::Detail,
    }
}

/// The middle of the faces (`x, y, width, height` in pixels) of a `w` x `h` picture, each
/// weighted by its area, leaving out faces much smaller than the biggest. None without faces.
pub fn from_faces(faces: &[(u32, u32, u32, u32)], w: u32, h: u32) -> Option<(f32, f32)> {
    if w == 0 || h == 0 {
        return None;
    }
    let area = |f: &(u32, u32, u32, u32)| f.2 as f32 * f.3 as f32;
    let biggest = faces.iter().map(area).fold(0.0, f32::max);
    if biggest <= 0.0 {
        return None;
    }
    let (mut sum, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32);
    for f in faces.iter().filter(|f| area(f) >= MIN_SHARE * biggest) {
        let a = area(f);
        sum += a;
        sx += a * (f.0 as f32 + f.2 as f32 / 2.0);
        sy += a * (f.1 as f32 + f.3 as f32 / 2.0);
    }
    Some((
        (sx / sum / w as f32).clamp(0.0, 1.0),
        (sy / sum / h as f32).clamp(0.0, 1.0),
    ))
}

/// The busiest part of an interest map (0 to 255 per pixel): the window of 40 % of the width
/// (60 % of the height) holding the most, then the middle of what is in it. Windows nearer the
/// middle win a close call.
pub fn from_interest(map: &image::GrayImage) -> (f32, f32) {
    let (w, h) = map.dimensions();
    if w == 0 || h == 0 {
        return (0.5, 0.5);
    }
    let mut cols = vec![0f32; w as usize];
    let mut rows = vec![0f32; h as usize];
    for y in 0..h {
        for x in 0..w {
            let v = map.get_pixel(x, y).0[0] as f32;
            cols[x as usize] += v;
            rows[y as usize] += v;
        }
    }
    (centre_of_busiest(&cols, 0.4), centre_of_busiest(&rows, 0.6))
}

/// Position, 0 to 1, of the middle of the weight inside the window (`share` of the line) with
/// the most weight.
fn centre_of_busiest(line: &[f32], share: f32) -> f32 {
    let n = line.len();
    let win = ((n as f32 * share).round() as usize).clamp(1, n);
    if line.iter().sum::<f32>() <= 0.0 {
        return 0.5;
    }
    let centre = (n - win) as f32 / 2.0;
    let mut acc: f32 = line[..win].iter().sum();
    let mut best = (0usize, f32::MIN);
    for start in 0..=(n - win) {
        if start > 0 {
            acc += line[start + win - 1] - line[start - 1];
        }
        let v = acc * (1.0 - 0.15 * ((start as f32 - centre).abs() / centre.max(1.0)));
        if v > best.1 {
            best = (start, v);
        }
    }
    let inside = &line[best.0..best.0 + win];
    let total: f32 = inside.iter().sum();
    if total <= 0.0 {
        return 0.5;
    }
    let mid: f32 = inside
        .iter()
        .enumerate()
        .map(|(i, v)| (best.0 + i) as f32 * v)
        .sum::<f32>()
        / total;
    ((mid + 0.5) / n as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma, Rgb};

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 0.01, "{a} is not {b}");
    }

    #[test]
    fn one_face_is_the_focus() {
        // a 1920 x 1080 picture, a face 300 x 300 at (1200, 200): its middle is (1350, 350)
        let (x, y) = from_faces(&[(1200, 200, 300, 300)], 1920, 1080).unwrap();
        close(x, 1350.0 / 1920.0); // 0.703
        close(y, 350.0 / 1080.0); // 0.324
    }

    #[test]
    fn a_small_face_behind_does_not_pull_the_point() {
        // 100 x 100 is 11 % of the 300 x 300 face: left out
        let faces = [(1200, 200, 300, 300), (200, 300, 100, 100)];
        let (x, _) = from_faces(&faces, 1920, 1080).unwrap();
        close(x, 1350.0 / 1920.0);
    }

    #[test]
    fn two_similar_faces_give_the_point_between_them() {
        // middles at x 500 and 1300, y 400 both
        let faces = [(400, 300, 200, 200), (1200, 300, 200, 200)];
        let (x, y) = from_faces(&faces, 1920, 1080).unwrap();
        close(x, 900.0 / 1920.0); // 0.469
        close(y, 400.0 / 1080.0); // 0.370
    }

    #[test]
    fn a_bigger_face_weighs_more() {
        // areas 90000 and 40000 (44 %: kept): x = (90000 * 300 + 40000 * 1000) / 130000 = 515.4
        let faces = [(150, 100, 300, 300), (900, 100, 200, 200)];
        let (x, _) = from_faces(&faces, 1000, 600).unwrap();
        close(x, 0.5154);
    }

    #[test]
    fn no_faces_no_point() {
        assert_eq!(from_faces(&[], 1920, 1080), None);
        assert_eq!(from_faces(&[(1, 1, 0, 0)], 1920, 1080), None);
    }

    #[test]
    fn the_busiest_part_is_the_point() {
        // 100 x 50 map, all quiet but a busy block at x 70..90, y 10..20
        let mut m = GrayImage::new(100, 50);
        for y in 10..20 {
            for x in 70..90 {
                m.put_pixel(x, y, Luma([200]));
            }
        }
        let (x, y) = from_interest(&m);
        // the middle of the block is (80, 15) of (100, 50)
        close(x, 0.805);
        close(y, 0.305);
    }

    #[test]
    fn a_flat_picture_stays_centred() {
        let m = GrayImage::from_pixel(100, 50, Luma([30]));
        let (x, y) = from_interest(&m);
        close(x, 0.5);
        close(y, 0.5);
        assert_eq!(from_interest(&GrayImage::new(100, 50)), (0.5, 0.5));
    }

    #[test]
    fn a_detailed_corner_of_a_whole_picture_is_found() {
        // 640 x 360, dark, with a chequered patch (lots of edges) at x 480..560, y 100..180
        let img = RgbImage::from_fn(640, 360, |x, y| {
            if (480..560).contains(&x) && (100..180).contains(&y) {
                if ((x / 8) + (y / 8)) % 2 == 0 {
                    Rgb([240, 240, 240])
                } else {
                    Rgb([10, 10, 10])
                }
            } else {
                Rgb([20, 20, 20])
            }
        });
        let f = focus_of(&img);
        assert_eq!(f.method, Method::Detail);
        assert!((0.72..0.86).contains(&f.x), "x {}", f.x);
        assert!((0.25..0.45).contains(&f.y), "y {}", f.y);
    }
}
