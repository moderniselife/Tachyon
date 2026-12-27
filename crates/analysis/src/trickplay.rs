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

    /// How much of the file one sheet shows, in milliseconds.
    pub fn sheet_span_ms(&self) -> u64 {
        u64::from(self.per_sheet()) * u64::from(self.interval_ms)
    }

    /// Where in the file sheet `n` starts, in milliseconds.
    pub fn sheet_start_ms(&self, n: u32) -> u64 {
        u64::from(n) * self.sheet_span_ms()
    }

    /// A line that says which layout sheets were cut for: sheets made for another one (the file
    /// was replaced by a different cut) must not be continued.
    pub fn plan_key(&self) -> String {
        format!(
            "{}x{}x{}x{}x{}x{}",
            self.interval_ms,
            self.tile_width,
            self.tile_height,
            self.columns,
            self.rows,
            self.thumb_count
        )
    }

    /// ffmpeg arguments (after `-hide_banner -nostdin`) that read sheet `n` of `input` and
    /// write it to `out`. The read starts with a seek to the sheet's first second (`-ss` before
    /// `-i`: the container's index finds the place, nothing before it is read), covers only that
    /// sheet's stretch of the file, and decodes only keyframes; the fps filter picks the frame
    /// nearest each interval. A sheet is a job of its own, so a job can stop after any sheet
    /// and go on from the next.
    pub fn sheet_args(&self, input: &str, n: u32, out: &Path) -> Vec<String> {
        let secs = self.interval_ms as f64 / 1000.0;
        let mut a: Vec<String> = [
            "-loglevel",
            "error",
            "-threads",
            "1",
            "-skip_frame",
            "nokey",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        if n > 0 {
            a.push("-ss".into());
            a.push(format!("{}", self.sheet_start_ms(n) as f64 / 1000.0));
        }
        a.extend([
            "-t".into(),
            format!("{}", self.sheet_span_ms() as f64 / 1000.0),
            "-i".into(),
            input.into(),
            "-an".into(),
            "-sn".into(),
            "-dn".into(),
            "-vf".into(),
            format!(
                "fps=1/{secs}:start_time=0:eof_action=pass,scale={}:{},tile={}x{}",
                self.tile_width, self.tile_height, self.columns, self.rows
            ),
            "-fps_mode".into(),
            "vfr".into(),
            "-frames:v".into(),
            "1".into(),
            "-q:v".into(),
            "6".into(),
            "-f".into(),
            "image2".into(),
            "-update".into(),
            "1".into(),
            "-y".into(),
            out.to_string_lossy().into_owned(),
        ]);
        a
    }
}

const PLAN_FILE: &str = "plan.txt";

fn sheet_path(dir: &Path, n: u32) -> PathBuf {
    dir.join(format!("sheet-{n}.jpg"))
}

/// How many sheets from the first are already in `dir` for `layout` (zero when the folder holds
/// sheets of another plan, or none).
pub async fn sheets_kept(dir: &Path, layout: &Layout) -> u32 {
    match tokio::fs::read_to_string(dir.join(PLAN_FILE)).await {
        Ok(k) if k.trim() == layout.plan_key() => count_sheets(dir).await,
        _ => 0,
    }
}

/// Makes the sheets of `layout` in `dir`, one `make(n, path)` call per sheet, carrying on from the
/// sheets an earlier, interrupted run left there. A sheet is written under a temporary name and
/// moved into place when whole, so dropping this future at any point loses at most the sheet being
/// cut. `make` writes sheet `n` to `path`; leaving no file there means the file has no more
/// pictures (it is shorter than its length said). Returns the layout of what exists.
pub async fn generate<M, Fut>(layout: Layout, dir: &Path, mut make: M) -> Result<Layout>
where
    M: FnMut(u32, PathBuf) -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    let mut done = sheets_kept(dir, &layout).await;
    if done == 0 {
        // nothing usable there: sheets of another plan, or leftovers without one
        let _ = tokio::fs::remove_dir_all(dir).await;
    }
    tokio::fs::create_dir_all(dir)
        .await
        .with_context(|| format!("creating {}", dir.display()))?;
    tokio::fs::write(dir.join(PLAN_FILE), layout.plan_key())
        .await
        .with_context(|| format!("writing {}", dir.display()))?;
    // leftovers of the plan after the last whole sheet (a stray sheet, a half-moved one)
    for k in done..layout.sheet_count {
        let _ = tokio::fs::remove_file(sheet_path(dir, k)).await;
    }
    while done < layout.sheet_count {
        let tmp = dir.join(format!("sheet-{done}.jpg.tmp"));
        let _ = tokio::fs::remove_file(&tmp).await;
        make(done, tmp.clone()).await?;
        let whole = tokio::fs::metadata(&tmp).await.is_ok_and(|m| m.len() > 0);
        if !whole {
            let _ = tokio::fs::remove_file(&tmp).await;
            if done == 0 {
                bail!("ffmpeg produced no thumbnails");
            }
            break;
        }
        tokio::fs::rename(&tmp, sheet_path(dir, done))
            .await
            .with_context(|| format!("moving sheet {done} into {}", dir.display()))?;
        done += 1;
    }
    Ok(layout.truncated(done))
}

/// Cuts sheet `n` of `input` (a stream URL) with ffmpeg, for [`generate`].
pub async fn cut_sheet(
    ffmpeg: &str,
    input: &str,
    layout: &Layout,
    n: u32,
    out: &Path,
    timeout: Duration,
) -> Result<()> {
    crate::ffmpeg::run(ffmpeg, &layout.sheet_args(input, n, out), timeout, 0).await?;
    Ok(())
}

async fn count_sheets(dir: &Path) -> u32 {
    let mut n = 0;
    while tokio::fs::try_exists(sheet_path(dir, n))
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
    fn args_seek_to_the_sheet_before_opening_it() {
        let l = Layout::plan(40 * 60_000, Some(1920), Some(1080)).unwrap();
        let a = l.sheet_args("http://x/y.mkv", 2, Path::new("/t/1/sheet-2.jpg.tmp"));
        assert!(
            a.contains(
                &"fps=1/10:start_time=0:eof_action=pass,scale=160:90,tile=10x10".to_string()
            ),
            "{a:?}"
        );
        // sheet 2 of 1000 s each starts at 2000 s, and -ss comes before -i
        let ss = a.iter().position(|x| x == "-ss").unwrap();
        assert_eq!(a[ss + 1], "2000");
        assert!(ss < a.iter().position(|x| x == "-i").unwrap());
        let t = a.iter().position(|x| x == "-t").unwrap();
        assert_eq!(a[t + 1], "1000");
        assert_eq!(a.last().unwrap(), "/t/1/sheet-2.jpg.tmp");
        // the first sheet needs no seek
        let a = l.sheet_args("http://x/y.mkv", 0, Path::new("/t/1/s.tmp"));
        assert!(!a.contains(&"-ss".to_string()));
    }

    #[test]
    fn sheets_start_where_the_last_one_ended() {
        let l = Layout::plan(40 * 60_000, None, None).unwrap();
        assert_eq!(l.sheet_span_ms(), 1_000_000);
        assert_eq!(l.sheet_start_ms(0), 0);
        assert_eq!(l.sheet_start_ms(2), 2_000_000);
        // 3 sheets cover the 2 400 000 ms of the file
        assert!(l.sheet_start_ms(l.sheet_count - 1) < 40 * 60_000);
        assert!(l.sheet_start_ms(l.sheet_count) >= 40 * 60_000);
    }

    /// A fake source: every sheet takes `secs` seconds to read (the clock is paused, so this is
    /// instant), and `calls` records which sheets were asked for.
    fn slow_source(
        calls: std::sync::Arc<std::sync::Mutex<Vec<u32>>>,
        secs: u64,
    ) -> impl FnMut(
        u32,
        PathBuf,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>> {
        move |n, out| {
            let calls = calls.clone();
            Box::pin(async move {
                tokio::time::sleep(Duration::from_secs(secs)).await;
                calls.lock().unwrap().push(n);
                tokio::fs::write(out, format!("sheet {n}")).await?;
                Ok(())
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_interrupted_slow_job_keeps_its_sheets_and_the_next_run_carries_on() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("7");
        // 80 minutes: 5 sheets of 1000 s... plan says 480 thumbs = 5 sheets
        let layout = Layout::plan(80 * 60_000, Some(1920), Some(1080)).unwrap();
        assert_eq!(layout.sheet_count, 5);
        let calls: std::sync::Arc<std::sync::Mutex<Vec<u32>>> = Default::default();
        // each sheet takes 100 s to read; the job is cut off at 250 s: two sheets are done and
        // the third is half read
        let cut = tokio::time::timeout(
            Duration::from_secs(250),
            generate(layout, &out, slow_source(calls.clone(), 100)),
        )
        .await;
        assert!(cut.is_err(), "interrupted");
        assert_eq!(*calls.lock().unwrap(), vec![0, 1]);
        assert_eq!(sheets_kept(&out, &layout).await, 2, "two whole sheets kept");
        assert!(out.join("sheet-0.jpg").exists() && out.join("sheet-1.jpg").exists());
        assert!(
            !out.join("sheet-2.jpg").exists(),
            "a half-cut sheet is never shown"
        );
        // the next run starts with the third, not the first
        calls.lock().unwrap().clear();
        let made = generate(layout, &out, slow_source(calls.clone(), 100))
            .await
            .unwrap();
        assert_eq!(*calls.lock().unwrap(), vec![2, 3, 4]);
        assert_eq!(made, layout);
        assert_eq!(sheets_kept(&out, &layout).await, 5);
        // the sheets of the first run are the ones still there
        assert_eq!(std::fs::read(out.join("sheet-1.jpg")).unwrap(), b"sheet 1");
        // and a finished job has nothing left to do
        calls.lock().unwrap().clear();
        generate(layout, &out, slow_source(calls.clone(), 100))
            .await
            .unwrap();
        assert!(calls.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn sheets_of_another_plan_are_not_carried_on_from() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("7");
        let old = Layout::plan(80 * 60_000, Some(1920), Some(1080)).unwrap();
        let calls: std::sync::Arc<std::sync::Mutex<Vec<u32>>> = Default::default();
        let _ = tokio::time::timeout(
            Duration::from_secs(250),
            generate(old, &out, slow_source(calls.clone(), 100)),
        )
        .await;
        // the file was replaced by a different cut of 40 minutes
        let new = Layout::plan(40 * 60_000, Some(1920), Some(1080)).unwrap();
        assert_eq!(sheets_kept(&out, &new).await, 0);
        calls.lock().unwrap().clear();
        generate(new, &out, slow_source(calls.clone(), 1))
            .await
            .unwrap();
        assert_eq!(*calls.lock().unwrap(), vec![0, 1, 2], "from the start");
        // sheets with no plan file (made before plans were written) are not trusted either
        let legacy = dir.path().join("8");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("sheet-0.jpg"), "x").unwrap();
        assert_eq!(sheets_kept(&legacy, &new).await, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_file_shorter_than_its_length_said_ends_with_the_sheets_it_has() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("7");
        let layout = Layout::plan(80 * 60_000, None, None).unwrap();
        let made = generate(layout, &out, |n, path| async move {
            if n < 2 {
                tokio::fs::write(path, "x").await?;
            }
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(made.sheet_count, 2);
        assert_eq!(made.thumb_count, 200);
        // nothing at all is an error
        let err = generate(layout, &dir.path().join("9"), |_, _| async { Ok(()) }).await;
        assert!(err.is_err());
    }

    #[tokio::test]
    async fn cuts_sheets_with_ffmpeg_one_seek_each() {
        if !crate::ffmpeg::available("ffmpeg").await {
            eprintln!("SKIP: no ffmpeg");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("in.mp4");
        // 2100 s would be slow: a 125 s test pattern (keyframe every 2 s) is cut with a
        // 4-thumbnail sheet (3 sheets of 40 s each) so a seek into the middle is exercised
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
        let mut layout = Layout::plan(125_000, Some(320), Some(136)).unwrap();
        layout.columns = 2;
        layout.rows = 2;
        layout.thumb_count = 13;
        layout.sheet_count = 4;
        let out = dir.path().join("sheets");
        let input = video.to_string_lossy().into_owned();
        let made =
            generate(layout, &out, |n, path| {
                let input = input.clone();
                async move {
                    cut_sheet("ffmpeg", &input, &layout, n, &path, Duration::from_secs(60)).await
                }
            })
            .await
            .unwrap();
        assert_eq!(made.sheet_count, 4);
        for n in 0..4 {
            let jpg = std::fs::read(out.join(format!("sheet-{n}.jpg"))).unwrap();
            assert_eq!(&jpg[..2], &[0xFF, 0xD8], "sheet {n} is a JPEG");
        }
        // a sheet from a seek is not the same picture as the first one
        assert_ne!(
            std::fs::read(out.join("sheet-0.jpg")).unwrap(),
            std::fs::read(out.join("sheet-2.jpg")).unwrap()
        );
    }
}
