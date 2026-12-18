//! EPUB metadata: the OPF package document (title, authors, series, cover) read out of the zip.

use std::io::{Read, Seek};

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::{MediaError, Result};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EpubMeta {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub year: Option<i32>,
    pub isbn: Option<String>,
    pub description: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f32>,
    pub cover: Option<Vec<u8>>,
}

const MAX_ENTRY: u64 = 20 << 20;

#[derive(Debug, Default)]
struct Opf {
    meta: EpubMeta,
    cover_id: Option<String>,
    /// (id, href, media-type, properties)
    manifest: Vec<(String, String, String, String)>,
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name.as_bytes())
        .and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
}

fn local(e: &BytesStart) -> String {
    String::from_utf8_lossy(e.local_name().as_ref()).to_string()
}

fn isbn_of(s: &str) -> Option<String> {
    let t = s
        .trim()
        .trim_start_matches("urn:isbn:")
        .trim_start_matches("isbn:")
        .replace('-', "");
    let ok = (t.len() == 13 && t.chars().all(|c| c.is_ascii_digit()))
        || (t.len() == 10 && t[..9].chars().all(|c| c.is_ascii_digit()));
    ok.then_some(t)
}

fn parse_opf(xml: &str) -> Opf {
    let mut opf = Opf::default();
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<(String, Option<String>)> = Vec::new(); // (local name, meta property)
    let mut text = String::new();
    let mut collection: Option<String> = None;
    let mut position: Option<f32> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = local(&e);
                let prop = (name == "meta").then(|| attr(&e, "property")).flatten();
                stack.push((name, prop));
                text.clear();
            }
            Ok(Event::Empty(e)) => {
                let name = local(&e);
                match name.as_str() {
                    "meta" => {
                        let (n, c) = (attr(&e, "name"), attr(&e, "content"));
                        match (n.as_deref(), c) {
                            (Some("cover"), Some(c)) => opf.cover_id = Some(c),
                            (Some("calibre:series"), Some(c)) if !c.trim().is_empty() => {
                                opf.meta.series = Some(c.trim().to_string())
                            }
                            (Some("calibre:series_index"), Some(c)) => {
                                opf.meta.series_index = c.trim().parse().ok()
                            }
                            _ => {}
                        }
                    }
                    "item" => {
                        if let (Some(id), Some(href)) = (attr(&e, "id"), attr(&e, "href")) {
                            opf.manifest.push((
                                id,
                                href,
                                attr(&e, "media-type").unwrap_or_default(),
                                attr(&e, "properties").unwrap_or_default(),
                            ));
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if let Ok(s) = t.unescape() {
                    text.push_str(&s);
                }
            }
            Ok(Event::CData(t)) => text.push_str(&String::from_utf8_lossy(&t)),
            Ok(Event::End(_)) => {
                if let Some((name, prop)) = stack.pop() {
                    let t = text.trim().to_string();
                    if !t.is_empty() {
                        match name.as_str() {
                            "title" if opf.meta.title.is_none() => opf.meta.title = Some(t),
                            "creator" => {
                                if !opf.meta.authors.contains(&t) {
                                    opf.meta.authors.push(t)
                                }
                            }
                            "language" if opf.meta.language.is_none() => {
                                opf.meta.language = Some(t)
                            }
                            "publisher" if opf.meta.publisher.is_none() => {
                                opf.meta.publisher = Some(t)
                            }
                            "date" if opf.meta.year.is_none() => {
                                opf.meta.year = t
                                    .get(..4)
                                    .and_then(|y| y.parse().ok())
                                    .filter(|y| (1000..=2999).contains(y))
                            }
                            "identifier" if opf.meta.isbn.is_none() => opf.meta.isbn = isbn_of(&t),
                            "description" if opf.meta.description.is_none() => {
                                opf.meta.description = crate::text::plain_description(&t)
                            }
                            "meta" => match prop.as_deref() {
                                Some("belongs-to-collection") if collection.is_none() => {
                                    collection = Some(t)
                                }
                                Some("group-position") if position.is_none() => {
                                    position = t.parse().ok()
                                }
                                _ => {}
                            },
                            _ => {}
                        }
                    }
                    text.clear();
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    if opf.meta.series.is_none() {
        opf.meta.series = collection;
        if opf.meta.series_index.is_none() {
            opf.meta.series_index = position;
        }
    }
    opf
}

/// Joins `href` (percent-encoded, relative) onto the folder of `base` and resolves `..`.
fn resolve(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or(href);
    let decoded = percent_decode(href);
    let dir = base.rsplit_once('/').map_or("", |(d, _)| d);
    let mut parts: Vec<&str> = if dir.is_empty() {
        Vec::new()
    } else {
        dir.split('/').collect()
    };
    for seg in decoded.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_entry<R: Read + Seek>(z: &mut zip::ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    let mut f = z
        .by_name(name)
        .map_err(|e| MediaError::Unreadable(format!("{name}: {e}")))?;
    if f.size() > MAX_ENTRY {
        return Err(MediaError::Unreadable(format!("{name} is too large")));
    }
    let mut v = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut v)?;
    Ok(v)
}

/// Reads an EPUB's package metadata and cover image.
pub fn read_epub<R: Read + Seek>(reader: R) -> Result<EpubMeta> {
    let mut z = zip::ZipArchive::new(reader).map_err(|e| MediaError::Unreadable(e.to_string()))?;
    let container =
        String::from_utf8_lossy(&read_entry(&mut z, "META-INF/container.xml")?).into_owned();
    let mut rootfile = None;
    let mut r = Reader::from_str(&container);
    while let Ok(ev) = r.read_event() {
        match ev {
            Event::Start(e) | Event::Empty(e) if local(&e) == "rootfile" => {
                rootfile = attr(&e, "full-path");
                break;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let rootfile =
        rootfile.ok_or_else(|| MediaError::Unreadable("no rootfile in container.xml".into()))?;
    let opf_xml = String::from_utf8_lossy(&read_entry(&mut z, &rootfile)?).into_owned();
    let opf = parse_opf(&opf_xml);
    let mut meta = opf.meta.clone();

    let cover_href = opf
        .manifest
        .iter()
        .find(|(_, _, _, p)| p.split_whitespace().any(|x| x == "cover-image"))
        .or_else(|| {
            opf.cover_id
                .as_ref()
                .and_then(|id| opf.manifest.iter().find(|(i, ..)| i == id))
        })
        .or_else(|| {
            opf.manifest.iter().find(|(i, _, mt, _)| {
                (i == "cover" || i == "cover-image") && mt.starts_with("image/")
            })
        })
        .map(|(_, h, ..)| resolve(&rootfile, h));
    if let Some(href) = cover_href {
        meta.cover = read_entry(&mut z, &href).ok().filter(|b| !b.is_empty());
    }
    Ok(meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opf_with_calibre_series() {
        let opf = parse_opf(
            r#"<package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
            <dc:title>The Dispossessed</dc:title><dc:creator>Ursula K. Le Guin</dc:creator><dc:creator>Second Author</dc:creator>
            <dc:language>en</dc:language><dc:date>1974-05-01T00:00:00+00:00</dc:date>
            <dc:identifier>urn:isbn:9780061054884</dc:identifier>
            <meta name="calibre:series" content="Hainish Cycle"/><meta name="calibre:series_index" content="5.0"/>
            <meta name="cover" content="cvr"/></metadata>
            <manifest><item id="cvr" href="img/cover%20x.jpg" media-type="image/jpeg"/></manifest></package>"#,
        );
        assert_eq!(opf.meta.title.as_deref(), Some("The Dispossessed"));
        assert_eq!(opf.meta.authors, ["Ursula K. Le Guin", "Second Author"]);
        assert_eq!(
            (opf.meta.series.as_deref(), opf.meta.series_index),
            (Some("Hainish Cycle"), Some(5.0))
        );
        assert_eq!(opf.meta.year, Some(1974));
        assert_eq!(opf.meta.isbn.as_deref(), Some("9780061054884"));
        assert_eq!(opf.cover_id.as_deref(), Some("cvr"));
        assert_eq!(
            resolve("OEBPS/content.opf", &opf.manifest[0].1),
            "OEBPS/img/cover x.jpg"
        );
    }

    #[test]
    fn epub3_collection() {
        let opf = parse_opf(
            r##"<package><metadata><dc:title>Book Two</dc:title>
            <meta property="belongs-to-collection" id="c1">Some Series</meta>
            <meta refines="#c1" property="group-position">2</meta></metadata></package>"##,
        );
        assert_eq!(
            (opf.meta.series.as_deref(), opf.meta.series_index),
            (Some("Some Series"), Some(2.0))
        );
    }

    #[test]
    fn paths_resolve() {
        assert_eq!(resolve("content.opf", "a/b.jpg"), "a/b.jpg");
        assert_eq!(resolve("OEBPS/c.opf", "../img/x.png#f"), "img/x.png");
    }
}
