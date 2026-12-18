//! Comic archives: the page list of a CBZ and its ComicInfo.xml.

use std::io::{Read, Seek};

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::names::natural_cmp;
use crate::{MediaError, Result};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComicMeta {
    /// Image entries in reading order (the entry names inside the archive).
    pub pages: Vec<String>,
    pub title: Option<String>,
    pub series: Option<String>,
    pub number: Option<f32>,
    pub writer: Option<String>,
    pub year: Option<i32>,
    pub summary: Option<String>,
    pub publisher: Option<String>,
    pub language: Option<String>,
    /// The first page, for a cover.
    pub cover: Option<Vec<u8>>,
}

pub const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "avif", "bmp"];

const MAX_PAGE: u64 = 40 << 20;

fn is_page(name: &str) -> bool {
    if name.ends_with('/')
        || name.starts_with("__MACOSX")
        || name.split('/').any(|s| s.starts_with('.'))
    {
        return false;
    }
    name.rsplit_once('.')
        .is_some_and(|(_, e)| IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The page entries of an archive in reading order.
pub fn page_list<R: Read + Seek>(z: &mut zip::ZipArchive<R>) -> Vec<String> {
    let mut pages: Vec<String> = z
        .file_names()
        .filter(|n| is_page(n))
        .map(str::to_string)
        .collect();
    pages.sort_by(|a, b| natural_cmp(a, b));
    pages
}

/// One entry of a zip (a comic page, an EPUB resource), refusing anything huge.
pub fn read_zip_entry<R: Read + Seek>(z: &mut zip::ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    let mut f = z
        .by_name(name)
        .map_err(|e| MediaError::Unreadable(format!("{name}: {e}")))?;
    if f.size() > MAX_PAGE {
        return Err(MediaError::Unreadable(format!("{name} is too large")));
    }
    let mut v = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut v)?;
    Ok(v)
}

/// One entry of a zip file read through any `Read + Seek` (a comic page, an EPUB resource).
pub fn read_entry<R: Read + Seek>(reader: R, name: &str) -> Result<Vec<u8>> {
    let mut z = zip::ZipArchive::new(reader).map_err(|e| MediaError::Unreadable(e.to_string()))?;
    read_zip_entry(&mut z, name)
}

fn parse_comic_info(xml: &str, m: &mut ComicMeta) {
    let mut r = Reader::from_str(xml);
    let mut cur = String::new();
    let mut text = String::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                cur = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                text.clear();
            }
            Ok(Event::Text(t)) => text.push_str(&t.unescape().unwrap_or_default()),
            Ok(Event::End(_)) => {
                let t = text.trim().to_string();
                if !t.is_empty() {
                    match cur.as_str() {
                        "Title" => m.title = Some(t),
                        "Series" => m.series = Some(t),
                        "Number" => m.number = t.parse().ok(),
                        "Writer" => m.writer = Some(t),
                        "Year" => m.year = t.parse().ok().filter(|y| (1000..=2999).contains(y)),
                        "Summary" => m.summary = crate::text::plain_description(&t),
                        "Publisher" => m.publisher = Some(t),
                        "LanguageISO" => m.language = Some(t),
                        _ => {}
                    }
                }
                cur.clear();
                text.clear();
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
}

/// Reads a CBZ: page list, ComicInfo.xml and the first page as cover.
pub fn read_comic<R: Read + Seek>(reader: R) -> Result<ComicMeta> {
    let mut z = zip::ZipArchive::new(reader).map_err(|e| MediaError::Unreadable(e.to_string()))?;
    let mut m = ComicMeta {
        pages: page_list(&mut z),
        ..Default::default()
    };
    if m.pages.is_empty() {
        return Err(MediaError::Unreadable("no images in the archive".into()));
    }
    let info = z
        .file_names()
        .find(|n| {
            n.rsplit('/')
                .next()
                .is_some_and(|f| f.eq_ignore_ascii_case("ComicInfo.xml"))
        })
        .map(str::to_string);
    if let Some(name) = info {
        if let Ok(b) = read_zip_entry(&mut z, &name) {
            parse_comic_info(&String::from_utf8_lossy(&b), &mut m);
        }
    }
    let first = m.pages[0].clone();
    m.cover = read_zip_entry(&mut z, &first).ok();
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_only_and_in_order() {
        assert!(is_page("001.jpg") && is_page("Chapter 1/p10.PNG"));
        assert!(
            !is_page("ComicInfo.xml")
                && !is_page("__MACOSX/001.jpg")
                && !is_page("a/.hidden.jpg")
                && !is_page("dir/")
        );
    }

    #[test]
    fn comic_info_fields() {
        let mut m = ComicMeta::default();
        parse_comic_info("<ComicInfo><Title>Pilot</Title><Series>Saga</Series><Number>3</Number><Writer>BKV</Writer><Year>2012</Year></ComicInfo>", &mut m);
        assert_eq!(
            (
                m.title.as_deref(),
                m.series.as_deref(),
                m.number,
                m.writer.as_deref(),
                m.year
            ),
            (
                Some("Pilot"),
                Some("Saga"),
                Some(3.0),
                Some("BKV"),
                Some(2012)
            )
        );
    }
}
