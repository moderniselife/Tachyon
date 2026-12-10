//! Content-addressed artwork cache on disk.
//!
//! Originals are stored once under their SHA-256 (`orig/ab/<key>`), downloaded at most once per
//! source URL (`urls/…` remembers which key a URL produced). Resized variants are produced on
//! demand at a few fixed widths and cached next to the originals (`var/<w>/ab/<key>.<ext>`).
//! Because a key is the hash of the bytes, every response is immutable and cacheable forever.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageFormat};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::palette;

/// Widths a variant can be rendered at; a requested width snaps up to the next one.
pub const WIDTHS: [u32; 6] = [160, 320, 480, 780, 1280, 1920];
const JPEG_QUALITY: u8 = 82;
const MAX_BYTES: usize = 40 << 20;
/// Widths photos can be rendered at (the art widths plus a screen-sized one).
pub const PHOTO_WIDTHS: [u32; 7] = [160, 320, 480, 780, 1280, 1920, 2560];

/// Longest key we accept: the hex of a SHA-256.
pub const KEY_LEN: usize = 40;

#[derive(Debug, thiserror::Error)]
pub enum ArtError {
    #[error("not an image: {0}")]
    NotAnImage(String),
    #[error("no such artwork")]
    NotFound,
    #[error("download failed: {0}")]
    Download(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, ArtError>;

/// One servable image.
#[derive(Debug, Clone)]
pub struct Variant {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
    /// Strong ETag including quotes.
    pub etag: String,
}

#[derive(Clone)]
pub struct ArtStore {
    dir: Arc<PathBuf>,
    http: reqwest::Client,
    resize_slots: Arc<Semaphore>,
}

impl std::fmt::Debug for ArtStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArtStore").field("dir", &self.dir).finish()
    }
}

/// Snap a requested width up to one of [`WIDTHS`] (the largest for anything bigger).
pub fn snap_width(w: u32) -> u32 {
    WIDTHS
        .iter()
        .copied()
        .find(|&s| s >= w)
        .unwrap_or(WIDTHS[WIDTHS.len() - 1])
}

/// The API URL a stored key is served from.
pub fn url_for(key: &str) -> String {
    format!("/api/v1/art/{key}")
}

/// The key inside `/api/v1/art/<key>`, if it is one of ours.
pub fn key_from_url(url: &str) -> Option<&str> {
    url.strip_prefix("/api/v1/art/").filter(|k| valid_key(k))
}

pub fn valid_key(key: &str) -> bool {
    key.len() == KEY_LEN
        && key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn key_of(bytes: &[u8]) -> String {
    hex::encode(&Sha256::digest(bytes)[..KEY_LEN / 2])
}

fn content_type(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
        ImageFormat::WebP => "image/webp",
        _ => "application/octet-stream",
    }
}

impl ArtStore {
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(45))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| ArtError::Download(e.to_string()))?;
        Ok(Self {
            dir: Arc::new(dir),
            http,
            resize_slots: Arc::new(Semaphore::new(2)),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn orig_path(&self, key: &str) -> PathBuf {
        self.dir.join("orig").join(&key[..2]).join(key)
    }

    fn variant_path(&self, key: &str, w: u32, ext: &str) -> PathBuf {
        self.dir
            .join("var")
            .join(w.to_string())
            .join(&key[..2])
            .join(format!("{key}.{ext}"))
    }

    fn url_index_path(&self, cache_id: &str) -> PathBuf {
        let h = hex::encode(Sha256::digest(cache_id.as_bytes()));
        self.dir.join("urls").join(&h[..2]).join(h)
    }

    pub fn has(&self, key: &str) -> bool {
        valid_key(key) && self.orig_path(key).is_file()
    }

    /// Store an original (validated as an image); returns its key. Idempotent.
    pub async fn put(&self, bytes: &[u8]) -> Result<String> {
        if bytes.len() > MAX_BYTES {
            return Err(ArtError::NotAnImage("too large".into()));
        }
        image::guess_format(bytes).map_err(|e| ArtError::NotAnImage(e.to_string()))?;
        let key = key_of(bytes);
        let path = self.orig_path(&key);
        if !path.is_file() {
            write_atomic(&path, bytes).await?;
        }
        Ok(key)
    }

    /// Download `url` once. `cache_id` identifies the source independent of tokens in the URL.
    pub async fn fetch(
        &self,
        cache_id: &str,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<String> {
        let idx = self.url_index_path(cache_id);
        if let Ok(k) = tokio::fs::read_to_string(&idx).await {
            if self.has(k.trim()) {
                return Ok(k.trim().to_owned());
            }
        }
        let mut req = self.http.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = req
            .send()
            .await
            .map_err(|e| ArtError::Download(e.to_string()))?;
        if !res.status().is_success() {
            return Err(ArtError::Download(format!(
                "{} for {}",
                res.status(),
                strip_query(url)
            )));
        }
        let bytes = res
            .bytes()
            .await
            .map_err(|e| ArtError::Download(e.to_string()))?;
        let key = self.put(&bytes).await?;
        write_atomic(&idx, key.as_bytes()).await?;
        Ok(key)
    }

    /// The original bytes of a stored image, with its content type.
    pub async fn original(&self, key: &str) -> Result<Variant> {
        if !valid_key(key) {
            return Err(ArtError::NotFound);
        }
        let bytes = tokio::fs::read(self.orig_path(key))
            .await
            .map_err(|_| ArtError::NotFound)?;
        let fmt = image::guess_format(&bytes).map_err(|e| ArtError::NotAnImage(e.to_string()))?;
        Ok(Variant {
            etag: format!("\"{key}\""),
            content_type: content_type(fmt),
            bytes,
        })
    }

    /// The image at (at most) the snapped width. No width, or an original already narrower than
    /// the snapped width, serves the original untouched. Photos become JPEG q82; images with
    /// transparency (logos) stay PNG.
    pub async fn variant(&self, key: &str, width: Option<u32>) -> Result<Variant> {
        if !valid_key(key) {
            return Err(ArtError::NotFound);
        }
        let Some(want) = width.filter(|&w| w > 0) else {
            return self.original(key).await;
        };
        let w = snap_width(want);
        for (ext, ct) in [("jpg", "image/jpeg"), ("png", "image/png")] {
            if let Ok(bytes) = tokio::fs::read(self.variant_path(key, w, ext)).await {
                return Ok(Variant {
                    bytes,
                    content_type: ct,
                    etag: format!("\"{key}-{w}\""),
                });
            }
        }
        let orig = self.original(key).await?;
        let _slot = self.resize_slots.acquire().await.expect("semaphore open");
        let bytes = orig.bytes;
        let rendered = tokio::task::spawn_blocking(move || render(&bytes, w))
            .await
            .map_err(|e| ArtError::NotAnImage(e.to_string()))??;
        let Some((out, ext, ct)) = rendered else {
            // Already narrow enough.
            return self.original(key).await.map(|mut v| {
                v.etag = format!("\"{key}-{w}\"");
                v
            });
        };
        write_atomic(&self.variant_path(key, w, ext), &out).await?;
        Ok(Variant {
            bytes: out,
            content_type: ct,
            etag: format!("\"{key}-{w}\""),
        })
    }

    fn photo_path(&self, hash: &str, w: u32) -> PathBuf {
        self.dir
            .join("photos")
            .join(w.to_string())
            .join(&hash[..2])
            .join(format!("{hash}.jpg"))
    }

    /// A resized, upright JPEG of a photo that lives on a source (not in the store). `id` names
    /// the exact file version (`<file id>-<size>-<mtime>`), so a changed file gets new variants.
    /// `load` reads the original; it only runs on a cache miss, after a resize slot is free.
    /// The EXIF `orientation` (1..=8) is applied, so the result needs no rotation by the client.
    pub async fn photo_variant<F>(
        &self,
        id: &str,
        width: u32,
        orientation: u8,
        load: F,
    ) -> Result<Variant>
    where
        F: std::future::Future<Output = Result<Vec<u8>>>,
    {
        let w = PHOTO_WIDTHS
            .iter()
            .copied()
            .find(|&s| s >= width)
            .unwrap_or(PHOTO_WIDTHS[PHOTO_WIDTHS.len() - 1]);
        let hash = hex::encode(&Sha256::digest(id.as_bytes())[..KEY_LEN / 2]);
        let path = self.photo_path(&hash, w);
        let etag = format!("\"p{hash}-{w}\"");
        if let Ok(bytes) = tokio::fs::read(&path).await {
            return Ok(Variant {
                bytes,
                content_type: "image/jpeg",
                etag,
            });
        }
        let _slot = self.resize_slots.acquire().await.expect("semaphore open");
        if let Ok(bytes) = tokio::fs::read(&path).await {
            return Ok(Variant {
                bytes,
                content_type: "image/jpeg",
                etag,
            });
        }
        let original = load.await?;
        let out = tokio::task::spawn_blocking(move || render_photo(&original, w, orientation))
            .await
            .map_err(|e| ArtError::NotAnImage(e.to_string()))??;
        write_atomic(&path, &out).await?;
        Ok(Variant {
            bytes: out,
            content_type: "image/jpeg",
            etag,
        })
    }

    /// Dominant colours of a stored image, as `(bg, ink)` hex.
    pub async fn palette(&self, key: &str) -> Result<(String, String)> {
        let orig = self.original(key).await?;
        tokio::task::spawn_blocking(move || {
            let img = image::load_from_memory(&orig.bytes)
                .map_err(|e| ArtError::NotAnImage(e.to_string()))?;
            Ok(palette::from_image(&img))
        })
        .await
        .map_err(|e| ArtError::NotAnImage(e.to_string()))?
    }
}

fn strip_query(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}

/// Resize to `w` (never upscaling). `None` when the original is already no wider.
#[allow(clippy::type_complexity)]
fn render(bytes: &[u8], w: u32) -> Result<Option<(Vec<u8>, &'static str, &'static str)>> {
    let img = image::load_from_memory(bytes).map_err(|e| ArtError::NotAnImage(e.to_string()))?;
    if img.width() <= w {
        return Ok(None);
    }
    let h = ((img.height() as f64) * (w as f64) / (img.width() as f64))
        .round()
        .max(1.0) as u32;
    let small = img.resize_exact(w, h, image::imageops::FilterType::Triangle);
    let mut out = Vec::new();
    if small.color().has_alpha() {
        DynamicImage::ImageRgba8(small.to_rgba8())
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .map_err(|e| ArtError::NotAnImage(e.to_string()))?;
        Ok(Some((out, "png", "image/png")))
    } else {
        let rgb = small.to_rgb8();
        JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
            .encode_image(&rgb)
            .map_err(|e| ArtError::NotAnImage(e.to_string()))?;
        Ok(Some((out, "jpg", "image/jpeg")))
    }
}

/// Decode, rotate upright, shrink to at most `w` wide (never up) and encode as JPEG q82.
fn render_photo(bytes: &[u8], w: u32, orientation: u8) -> Result<Vec<u8>> {
    let mut img =
        image::load_from_memory(bytes).map_err(|e| ArtError::NotAnImage(e.to_string()))?;
    if let Some(o) = image::metadata::Orientation::from_exif(orientation) {
        img.apply_orientation(o);
    }
    if img.width() > w {
        let h = ((img.height() as f64) * (w as f64) / (img.width() as f64))
            .round()
            .max(1.0) as u32;
        img = img.resize_exact(w, h, image::imageops::FilterType::Triangle);
    }
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .encode_image(&rgb)
        .map_err(|e| ArtError::NotAnImage(e.to_string()))?;
    Ok(out)
}

async fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id() as u64 ^ rand_suffix()));
    tokio::fs::write(&tmp, bytes).await?;
    tokio::fs::rename(&tmp, path).await
}

fn rand_suffix() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed) << 20
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    pub(crate) fn test_png(w: u32, h: u32) -> Vec<u8> {
        let mut img = RgbImage::new(w, h);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 90]);
        }
        let mut out = Vec::new();
        DynamicImage::ImageRgb8(img)
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn widths_snap_up() {
        assert_eq!(snap_width(1), 160);
        assert_eq!(snap_width(160), 160);
        assert_eq!(snap_width(161), 320);
        assert_eq!(snap_width(600), 780);
        assert_eq!(snap_width(1920), 1920);
        assert_eq!(snap_width(5000), 1920);
    }

    #[test]
    fn keys() {
        let k = key_of(b"abc");
        assert!(valid_key(&k));
        assert_eq!(key_from_url(&url_for(&k)), Some(k.as_str()));
        assert!(!valid_key("../../etc/passwd"));
        assert!(!valid_key(&k.to_uppercase()));
        assert_eq!(key_from_url("https://x/y"), None);
    }

    #[tokio::test]
    async fn put_is_content_addressed_and_validated() {
        let dir = tempfile::tempdir().unwrap();
        let store = ArtStore::new(dir.path()).unwrap();
        let png = test_png(40, 60);
        let a = store.put(&png).await.unwrap();
        assert_eq!(a, store.put(&png).await.unwrap());
        assert!(store.has(&a));
        assert!(matches!(
            store.put(b"<html>nope</html>").await,
            Err(ArtError::NotAnImage(_))
        ));
        let v = store.variant(&a, None).await.unwrap();
        assert_eq!(v.content_type, "image/png");
        assert_eq!(v.bytes, png);
        assert!(matches!(
            store.variant("zz", None).await,
            Err(ArtError::NotFound)
        ));
    }

    #[tokio::test]
    async fn resizes_to_snapped_widths_and_caches() {
        let dir = tempfile::tempdir().unwrap();
        let store = ArtStore::new(dir.path()).unwrap();
        let key = store.put(&test_png(2000, 3000)).await.unwrap();
        let v = store.variant(&key, Some(300)).await.unwrap();
        assert_eq!(v.content_type, "image/jpeg");
        let img = image::load_from_memory(&v.bytes).unwrap();
        assert_eq!((img.width(), img.height()), (320, 480));
        assert!(
            store.variant_path(&key, 320, "jpg").is_file(),
            "cached on disk"
        );
        let again = store.variant(&key, Some(250)).await.unwrap();
        assert_eq!(again.bytes, v.bytes, "same snapped width, same bytes");
        assert_eq!(again.etag, v.etag);
        let big = store.variant(&key, Some(99999)).await.unwrap();
        assert_eq!(image::load_from_memory(&big.bytes).unwrap().width(), 1920);
    }

    #[tokio::test]
    async fn never_upscales() {
        let dir = tempfile::tempdir().unwrap();
        let store = ArtStore::new(dir.path()).unwrap();
        let png = test_png(200, 300);
        let key = store.put(&png).await.unwrap();
        let v = store.variant(&key, Some(780)).await.unwrap();
        assert_eq!(v.bytes, png);
        assert_eq!(v.etag, format!("\"{key}-780\""));
    }

    #[tokio::test]
    async fn transparent_images_stay_png() {
        let dir = tempfile::tempdir().unwrap();
        let store = ArtStore::new(dir.path()).unwrap();
        let mut img = image::RgbaImage::from_pixel(900, 300, image::Rgba([255, 0, 0, 128]));
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        let mut png = Vec::new();
        DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        let key = store.put(&png).await.unwrap();
        let v = store.variant(&key, Some(480)).await.unwrap();
        assert_eq!(v.content_type, "image/png");
    }

    #[tokio::test]
    async fn palette_of_stored_image() {
        let dir = tempfile::tempdir().unwrap();
        let store = ArtStore::new(dir.path()).unwrap();
        let key = store.put(&test_png(100, 150)).await.unwrap();
        let (bg, ink) = store.palette(&key).await.unwrap();
        let c = palette::contrast(
            palette::parse_hex(&bg).unwrap(),
            palette::parse_hex(&ink).unwrap(),
        );
        assert!(c >= 4.5);
    }
}
