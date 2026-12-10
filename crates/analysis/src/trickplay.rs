//! Trickplay: one JPEG thumbnail every `interval_ms`, packed row by row into sheets of
//! `columns` x `rows` tiles. The layout math is here; the web player uses the same formula to
//! pick a tile for a scrub position.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};

pub const INTERVAL_MS: u32 = 10_000;
pub const TILE_WIDTH: u32 = 160;
pub const COLUMNS: u32 = 10;
pub const ROWS: u32 = 10;
/// Never more thumbnails than this per file: very long files get a longer interval instead.
pub const MAX_THUMBS: u32 = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub interval_ms: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    pub columns: u32,
    pub rows: u32,
    pub thumb_count: u32,
    pub sheet_count: u32,
}

/// Where a thumbnail is: sheet number and the pixel offset inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    pub sheet: u32,
    pub x: u32,
    pub y: u32,
}

fn even(n: u32) -> u32 {
    n.max(2) & !1
}

impl Layout {
    /// The layout for a file of `duration_ms` with a `width` x `height` picture (unknown: 16:9).
    pub fn plan(duration_ms: u64, width: Option<u32>, height: Option<u32>) -> Option<Self> {
        if duration_ms < 1000 {
            return None;
        }
        let tile_height = match (width, height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                even((TILE_WIDTH as f64 * h as f64 / w as f64).round() as u32).clamp(16, 360)
            }
            _ => 90,
        };
        let mut interval_ms = INTERVAL_MS;
        let mut thumbs = duration_ms.div_ceil(interval_ms as u64);
        if thumbs > MAX_THUMBS as u64 {
            interval_ms = (duration_ms.div_ceil(MAX_THUMBS as u64).div_ceil(1000) * 1000) as u32;
            thumbs = duration_ms.div_ceil(interval_ms as u64);
        }
        let thumb_count = thumbs.max(1) as u32;
        let per_sheet = COLUMNS * ROWS;
        Some(Self {
            interval_ms,
            tile_width: TILE_WIDTH,
            tile_height,
            columns: COLUMNS,
            rows: ROWS,
            thumb_count,
            sheet_count: thumb_count.div_ceil(per_sheet),
        })
    }

    pub fn per_sheet(&self) -> u32 {
        self.columns * self.rows
    }

    /// The tile showing position `t_ms` (the thumbnail at or before it; past the end: the last).
    pub fn locate(&self, t_ms: u64) -> Tile {
        let idx = ((t_ms / self.interval_ms as u64) as u32).min(self.thumb_count.saturating_sub(1));
        let within = idx % self.per_sheet();
        Tile {
            sheet: idx / self.per_sheet(),
            x: (within % self.columns) * self.tile_width,
            y: (within / self.columns) * self.tile_height,
        }
    }

    /// Size of one full sheet in pixels.
    pub fn sheet_size(&self) -> (u32, u32) {
        (self.columns * self.tile_width, self.rows * self.tile_height)
    }

    /// Keep only the first `sheets` sheets (ffmpeg produced fewer than planned).
    pub fn truncated(mut self, sheets: u32) -> Self {
        self.sheet_count = sheets.min(self.sheet_count);
        self.thumb_count = self.thumb_count.min(self.sheet_count * self.per_sheet());
        self
    }

    /// ffmpeg arguments (after `-hide_banner -nostdin`) that read `input` and write
    /// `dir/sheet-0.jpg`, `sheet-1.jpg`, ... Only keyframes are decoded; the fps filter picks
    /// the frame nearest each interval.
    pub fn ffmpeg_args(&self, input: &str, dir: &Path) -> Vec<String> {
        let secs = self.interval_ms as f64 / 1000.0;
        vec![
            "-loglevel".into(),
            "error".into(),
            "-threads".into(),
            "1".into(),
            "-skip_frame".into(),
            "nokey".into(),
            "-i".into(),
            input.into(),
            "-an".into(),
            "-sn".into(),
            "-dn".into(),
            "-vf".into(),
            format!(
                "fps=1/{secs},scale={}:{},tile={}x{}",
                self.tile_width, self.tile_height, self.columns, self.rows
            ),
            "-fps_mode".into(),
            "vfr".into(),
            "-q:v".into(),
            "6".into(),
            "-start_number".into(),
            "0".into(),
            "-y".into(),
            dir.join("sheet-%d.jpg").to_string_lossy().into_owned(),
        ]
    }
}

/// Generate the sheets for `input` (a stream URL) into `final_dir` (written to a temporary
/// folder next to it first). Returns the layout actually produced.
pub async fn generate(
    ffmpeg: &str,
    input: &str,
    layout: Layout,
    final_dir: &Path,
    timeout: Duration,
) -> Result<Layout> {
    let tmp: PathBuf = final_dir.with_extension("tmp");
    let _ = tokio::fs::remove_dir_all(&tmp).await;
    tokio::fs::create_dir_all(&tmp)
        .await
        .with_context(|| format!("creating {}", tmp.display()))?;
    let result = crate::ffmpeg::run(ffmpeg, &layout.ffmpeg_args(input, &tmp), timeout, 0).await;
    let produced = count_sheets(&tmp).await;
    if let Err(e) = result {
        let _ = tokio::fs::remove_dir_all(&tmp).await;
        return Err(e);
    }
    if produced == 0 {
        let _ = tokio::fs::remove_dir_all(&tmp).await;
        bail!("ffmpeg produced no thumbnails");
    }
    let _ = tokio::fs::remove_dir_all(final_dir).await;
    tokio::fs::rename(&tmp, final_dir)
        .await
        .with_context(|| format!("moving sheets to {}", final_dir.display()))?;
    Ok(layout.truncated(produced))
}

async fn count_sheets(dir: &Path) -> u32 {
    let mut n = 0;
    while tokio::fs::try_exists(dir.join(format!("sheet-{n}.jpg")))
        .await
        .unwrap_or(false)
    {
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_for_a_forty_minute_episode() {
        let l = Layout::plan(40 * 60_000, Some(1920), Some(1080)).unwrap();
        assert_eq!(
            (l.interval_ms, l.tile_width, l.tile_height),
            (10_000, 160, 90)
        );
        assert_eq!(l.thumb_count, 240);
        assert_eq!(l.sheet_count, 3);
        assert_eq!(l.sheet_size(), (1600, 900));
    }

    #[test]
    fn tile_height_follows_the_aspect_ratio() {
        assert_eq!(
            Layout::plan(60_000, Some(1920), Some(800))
                .unwrap()
                .tile_height,
            67 & !1
        );
        assert_eq!(
            Layout::plan(60_000, Some(720), Some(576))
                .unwrap()
                .tile_height,
            128
        );
        assert_eq!(Layout::plan(60_000, None, None).unwrap().tile_height, 90);
        assert_eq!(
            Layout::plan(60_000, Some(1), Some(1000))
                .unwrap()
                .tile_height,
            360,
            "clamped"
        );
    }

    #[test]
    fn exact_multiples_and_tiny_files() {
        // 100 thumbnails exactly fill one sheet
        let l = Layout::plan(1_000_000, None, None).unwrap();
        assert_eq!((l.thumb_count, l.sheet_count), (100, 1));
        let l = Layout::plan(1_000_001, None, None).unwrap();
        assert_eq!((l.thumb_count, l.sheet_count), (101, 2));
        let l = Layout::plan(1000, None, None).unwrap();
        assert_eq!((l.thumb_count, l.sheet_count), (1, 1));
        assert_eq!(Layout::plan(500, None, None), None);
    }

    #[test]
    fn very_long_files_stretch_the_interval() {
        let l = Layout::plan(20 * 3600 * 1000, None, None).unwrap();
        assert!(l.thumb_count <= MAX_THUMBS, "{l:?}");
        assert_eq!(l.interval_ms % 1000, 0);
        assert!(l.interval_ms > INTERVAL_MS);
        assert!(
            l.thumb_count as u64 * l.interval_ms as u64 >= 20 * 3600 * 1000,
            "covers the whole file"
        );
    }

    #[test]
    fn locate_maps_time_to_sheet_and_offset() {
        let l = Layout::plan(40 * 60_000, Some(1920), Some(1080)).unwrap();
        assert_eq!(
            l.locate(0),
            Tile {
                sheet: 0,
                x: 0,
                y: 0
            }
        );
        assert_eq!(
            l.locate(9_999),
            Tile {
                sheet: 0,
                x: 0,
                y: 0
            }
        );
        assert_eq!(
            l.locate(10_000),
            Tile {
                sheet: 0,
                x: 160,
                y: 0
            }
        );
        assert_eq!(
            l.locate(100_000),
            Tile {
                sheet: 0,
                x: 0,
                y: 90
            },
            "11th thumbnail starts row 2"
        );
        assert_eq!(
            l.locate(990_000),
            Tile {
                sheet: 0,
                x: 1440,
                y: 810
            },
            "last tile of sheet 0"
        );
        assert_eq!(
            l.locate(1_000_000),
            Tile {
                sheet: 1,
                x: 0,
                y: 0
            }
        );
        assert_eq!(
            l.locate(99 * 3_600_000),
            Tile {
                sheet: 2,
                x: 1440,
                y: 270
            },
            "past the end: last thumbnail (index 239)"
        );
    }

    #[test]
    fn truncated_drops_missing_sheets() {
        let l = Layout::plan(40 * 60_000, None, None).unwrap().truncated(2);
        assert_eq!((l.sheet_count, l.thumb_count), (2, 200));
        assert_eq!(
            Layout::plan(60_000, None, None)
                .unwrap()
                .truncated(5)
                .sheet_count,
            1
        );
    }

    #[test]
    fn args_name_the_sheets() {
        let l = Layout::plan(60_000, Some(1920), Some(1080)).unwrap();
        let a = l.ffmpeg_args("http://x/y.mkv", Path::new("/t/1"));
        assert!(
            a.contains(&"fps=1/10,scale=160:90,tile=10x10".to_string()),
            "{a:?}"
        );
        assert_eq!(a.last().unwrap(), "/t/1/sheet-%d.jpg");
    }

    #[tokio::test]
    async fn generates_sheets_with_ffmpeg() {
        if !crate::ffmpeg::available("ffmpeg").await {
            eprintln!("SKIP: no ffmpeg");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("in.mp4");
        // 125 s test pattern with a keyframe every 2 s
        let args: Vec<String> = [
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x136:rate=5:duration=125",
            "-c:v",
            "libx264",
            "-g",
            "10",
            "-pix_fmt",
            "yuv420p",
            "-y",
        ]
        .iter()
        .map(|s| s.to_string())
        .chain([video.to_string_lossy().into_owned()])
        .collect();
        crate::ffmpeg::run("ffmpeg", &args, Duration::from_secs(60), 0)
            .await
            .unwrap();
        let layout = Layout::plan(125_000, Some(320), Some(136)).unwrap();
        assert_eq!((layout.thumb_count, layout.tile_height), (13, 68));
        let out = dir.path().join("sheets");
        let made = generate(
            "ffmpeg",
            video.to_str().unwrap(),
            layout,
            &out,
            Duration::from_secs(60),
        )
        .await
        .unwrap();
        assert_eq!(made.sheet_count, 1);
        let jpg = std::fs::read(out.join("sheet-0.jpg")).unwrap();
        assert_eq!(&jpg[..2], &[0xFF, 0xD8], "a JPEG");
    }
}
