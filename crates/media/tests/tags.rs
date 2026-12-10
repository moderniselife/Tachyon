//! Tag parsing on fixtures generated at test time (ffmpeg for audio; EXIF, EPUB and CBZ built here).
//! Audio tests skip with a note when ffmpeg is missing.

use std::io::{Cursor, Write};
use std::path::Path;
use std::process::Command;

use tachyon_media::mp4chapters::read_chapters;
use tachyon_media::{read_audio, read_comic, read_epub, read_photo};

fn ffmpeg_ok() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn ff(dir: &Path, args: &[&str]) -> bool {
    Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn cover(dir: &Path) {
    assert!(ff(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=64x64",
            "-frames:v",
            "1",
            "cover.jpg"
        ]
    ));
}

const TAGS: &[&str] = &[
    "-metadata",
    "title=Song Title",
    "-metadata",
    "artist=The Artist",
    "-metadata",
    "album_artist=The Album Artist",
    "-metadata",
    "album=The Album",
    "-metadata",
    "track=3/12",
    "-metadata",
    "disc=2/3",
    "-metadata",
    "date=2019",
    "-metadata",
    "genre=Rock",
    "-metadata",
    "REPLAYGAIN_TRACK_GAIN=-6.50 dB",
    "-metadata",
    "REPLAYGAIN_ALBUM_PEAK=0.98",
];

fn check_common(m: &tachyon_media::AudioMeta) {
    assert_eq!(m.title.as_deref(), Some("Song Title"));
    assert_eq!(m.artist.as_deref(), Some("The Artist"));
    assert_eq!(m.album_artist.as_deref(), Some("The Album Artist"));
    assert_eq!(m.album.as_deref(), Some("The Album"));
    assert_eq!((m.track, m.track_total), (Some(3), Some(12)));
    assert_eq!((m.disc, m.disc_total), (Some(2), Some(3)));
    assert_eq!(m.year, Some(2019));
    assert_eq!(m.genre.as_deref(), Some("Rock"));
    let d = m.duration_ms.unwrap();
    assert!((1800..=2300).contains(&d), "duration {d}");
    assert_eq!(m.rg_track_gain, Some(-6.5));
    assert_eq!(m.rg_album_peak, Some(0.98));
    let c = m.cover.as_ref().expect("embedded cover");
    assert!(c.bytes.starts_with(&[0xFF, 0xD8]), "a JPEG");
}

fn make(dir: &Path, out: &str, codec: &[&str], extra: &[&str]) -> bool {
    let mut args = vec![
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=2",
        "-i",
        "cover.jpg",
        "-map",
        "0:a",
        "-map",
        "1:v",
    ];
    args.extend(codec);
    args.extend(["-c:v", "mjpeg", "-disposition:v", "attached_pic"]);
    args.extend(extra);
    args.extend(TAGS);
    args.push(out);
    ff(dir, &args)
}

#[test]
fn mp3_tags_cover_and_lame_gapless() {
    if !ffmpeg_ok() {
        eprintln!("SKIP: ffmpeg not found");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    cover(dir.path());
    assert!(make(
        dir.path(),
        "a.mp3",
        &["-c:a", "libmp3lame"],
        &["-id3v2_version", "3"]
    ));
    let m = read_audio(std::fs::File::open(dir.path().join("a.mp3")).unwrap()).unwrap();
    check_common(&m);
    assert_eq!(m.codec, "mp3");
    assert_eq!(m.sample_rate, Some(44100));
    // libmp3lame writes a Xing/Info + LAME tag: the encoder delay is the usual 576 + decoder 529
    let (d, p) = (
        m.encoder_delay.expect("lame delay"),
        m.encoder_padding.expect("lame padding"),
    );
    assert!((500..2000).contains(&d), "delay {d}");
    assert!(p < 4000, "padding {p}");
}

#[test]
fn flac_tags_and_cover() {
    if !ffmpeg_ok() {
        eprintln!("SKIP: ffmpeg not found");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    cover(dir.path());
    assert!(make(dir.path(), "a.flac", &["-c:a", "flac"], &[]));
    let m = read_audio(std::fs::File::open(dir.path().join("a.flac")).unwrap()).unwrap();
    check_common(&m);
    assert_eq!(m.codec, "flac");
    assert!(m.bit_depth.is_some());
}

#[test]
fn m4a_tags_and_cover() {
    if !ffmpeg_ok() {
        eprintln!("SKIP: ffmpeg not found");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    cover(dir.path());
    assert!(make(dir.path(), "a.m4a", &["-c:a", "aac"], &[]));
    let m = read_audio(std::fs::File::open(dir.path().join("a.m4a")).unwrap()).unwrap();
    assert_eq!(m.title.as_deref(), Some("Song Title"));
    assert_eq!(m.album.as_deref(), Some("The Album"));
    assert_eq!(m.track, Some(3));
    assert_eq!(m.codec, "aac");
    assert!(m.cover.is_some());
    assert!((1800..=2300).contains(&m.duration_ms.unwrap()));
}

#[test]
fn m4b_chapters() {
    if !ffmpeg_ok() {
        eprintln!("SKIP: ffmpeg not found");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("meta.txt"),
        ";FFMETADATA1\ntitle=Book\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=2000\ntitle=Two\n",
    )
    .unwrap();
    assert!(ff(
        dir.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "-i",
            "meta.txt",
            "-map",
            "0:a",
            "-map_metadata",
            "1",
            "-c:a",
            "aac",
            "-f",
            "ipod",
            "b.m4b"
        ]
    ));
    let path = dir.path().join("b.m4b");
    let size = std::fs::metadata(&path).unwrap().len();
    let ch = read_chapters(&mut std::fs::File::open(&path).unwrap(), size);
    assert_eq!(
        ch.iter()
            .map(|c| (c.title.as_str(), c.start_ms))
            .collect::<Vec<_>>(),
        [("One", 0), ("Two", 1000)]
    );
}

#[test]
fn unreadable_audio_is_an_error_not_a_panic() {
    assert!(read_audio(Cursor::new(
        b"this is not audio at all, just some text".to_vec()
    ))
    .is_err());
}

/// A JPEG made of SOI, an APP1 EXIF segment (big-endian TIFF) and a SOF0 header.
fn jpeg_with_exif() -> Vec<u8> {
    fn ascii(v: &str) -> Vec<u8> {
        let mut b = v.as_bytes().to_vec();
        b.push(0);
        b
    }
    // (tag, type, count, data) entries; data > 4 bytes goes to the value area
    struct E(u16, u16, u32, Vec<u8>);
    let be16 = |v: u16| v.to_be_bytes().to_vec();
    let be32 = |v: u32| v.to_be_bytes().to_vec();
    let rat = |n: u32, d: u32| [be32(n), be32(d)].concat();

    // IFD0: Make, Model, Orientation(6), ExifIFD pointer, GPS IFD pointer
    // ExifIFD: DateTimeOriginal, FNumber, ISO
    // GPS IFD: LatRef, Lat, LonRef, Lon
    let ifd_entries = |entries: &[E], base: u32| -> Vec<u8> {
        let table = 2 + entries.len() as u32 * 12 + 4;
        let mut values = Vec::new();
        let mut out = be16(entries.len() as u16);
        for E(tag, typ, count, data) in entries {
            out.extend(be16(*tag));
            out.extend(be16(*typ));
            out.extend(be32(*count));
            if data.len() <= 4 {
                let mut d = data.clone();
                d.resize(4, 0);
                out.extend(d);
            } else {
                out.extend(be32(base + table + values.len() as u32));
                values.extend(data.clone());
                if values.len() % 2 == 1 {
                    values.push(0);
                }
            }
        }
        out.extend(be32(0));
        out.extend(values);
        out
    };
    let exif_ifd = |base: u32| {
        ifd_entries(
            &[
                E(0x9003, 2, 20, ascii("2021:07:04 18:30:00")),
                E(0x829D, 5, 1, rat(28, 10)),
                E(0x8827, 3, 1, [be16(400), vec![0, 0]].concat()),
            ],
            base,
        )
    };
    let gps_ifd = |base: u32| {
        ifd_entries(
            &[
                E(1, 2, 2, ascii("N")),
                E(2, 5, 3, [rat(52, 1), rat(30, 1), rat(0, 1)].concat()),
                E(3, 2, 2, ascii("W")),
                E(4, 5, 3, [rat(1, 1), rat(15, 1), rat(0, 1)].concat()),
            ],
            base,
        )
    };
    let ifd0 = |exif_off: u32, gps_off: u32, base: u32| {
        ifd_entries(
            &[
                E(0x010F, 2, 6, ascii("Canon")),
                E(0x0110, 2, 12, ascii("Canon EOS 5D")),
                E(0x0112, 3, 1, [be16(6), vec![0, 0]].concat()),
                E(0x8769, 4, 1, be32(exif_off)),
                E(0x8825, 4, 1, be32(gps_off)),
            ],
            base,
        )
    };
    // sizes do not depend on the offsets, so build once to measure
    let probe = ifd0(0, 0, 8);
    let exif_off = 8 + probe.len() as u32;
    let exif_probe = exif_ifd(exif_off);
    let gps_off = exif_off + exif_probe.len() as u32;
    let mut tiff = b"MM\0\x2a".to_vec();
    tiff.extend(be32(8));
    tiff.extend(ifd0(exif_off, gps_off, 8));
    tiff.extend(exif_ifd(exif_off));
    tiff.extend(gps_ifd(gps_off));

    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(tiff);
    let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE1];
    jpg.extend(((app1.len() + 2) as u16).to_be_bytes());
    jpg.extend(app1);
    // SOF0: 640 x 480
    jpg.extend([
        0xFF, 0xC0, 0x00, 0x0B, 8, 0x01, 0xE0, 0x02, 0x80, 1, 0, 0, 0,
    ]);
    jpg.extend([0xFF, 0xD9]);
    jpg
}

#[test]
fn exif_from_a_tiny_jpeg() {
    let m = read_photo(Cursor::new(jpeg_with_exif())).unwrap();
    assert_eq!(
        m.taken_at.unwrap().to_rfc3339(),
        "2021-07-04T18:30:00+00:00"
    );
    assert_eq!(
        m.camera_make, None,
        "the model repeats the make, so it is dropped"
    );
    assert_eq!(m.camera_model.as_deref(), Some("Canon EOS 5D"));
    assert_eq!(m.orientation, 6);
    assert_eq!(m.f_number, Some(2.8));
    assert_eq!(m.iso, Some(400));
    assert!((m.latitude.unwrap() - 52.5).abs() < 1e-9);
    assert!(
        (m.longitude.unwrap() + 1.25).abs() < 1e-9,
        "west is negative"
    );
    assert_eq!((m.width, m.height), (Some(640), Some(480)));
}

#[test]
fn photo_without_exif_still_has_a_size() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend(10u32.to_be_bytes());
    png.extend(20u32.to_be_bytes());
    png.extend([0u8; 20]);
    let m = read_photo(Cursor::new(png)).unwrap();
    assert!(m.taken_at.is_none());
    assert_eq!((m.width, m.height, m.orientation), (Some(10), Some(20), 1));
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in files {
        w.start_file(*name, opts).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[test]
fn epub_package_metadata_and_cover() {
    let container = br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
    let opf = br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="2.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
        <dc:title>The Left Hand of Darkness</dc:title><dc:creator>Ursula K. Le Guin</dc:creator><dc:language>en</dc:language>
        <dc:date>1969</dc:date><meta name="calibre:series" content="Hainish Cycle"/><meta name="calibre:series_index" content="4"/>
        <meta name="cover" content="cover-img"/></metadata>
        <manifest><item id="cover-img" href="images/cover.jpg" media-type="image/jpeg"/></manifest></package>"#;
    let epub = zip_of(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", container),
        ("OEBPS/content.opf", opf),
        ("OEBPS/images/cover.jpg", &[0xFF, 0xD8, 1, 2, 3]),
    ]);
    let m = read_epub(Cursor::new(epub)).unwrap();
    assert_eq!(m.title.as_deref(), Some("The Left Hand of Darkness"));
    assert_eq!(m.authors, ["Ursula K. Le Guin"]);
    assert_eq!(
        (m.series.as_deref(), m.series_index, m.year),
        (Some("Hainish Cycle"), Some(4.0), Some(1969))
    );
    assert_eq!(m.cover.as_deref(), Some(&[0xFF, 0xD8, 1, 2, 3][..]));
    assert!(read_epub(Cursor::new(b"nope".to_vec())).is_err());
}

#[test]
fn cbz_pages_in_natural_order_with_comicinfo() {
    let info = b"<?xml version=\"1.0\"?><ComicInfo><Series>Saga</Series><Number>7</Number><Title>Chapter Seven</Title><Writer>Brian K. Vaughan</Writer><Year>2013</Year></ComicInfo>";
    let cbz = zip_of(&[
        ("p10.jpg", b"ten"),
        ("p2.jpg", b"two"),
        ("p1.jpg", b"one"),
        ("ComicInfo.xml", info),
        ("__MACOSX/p1.jpg", b"junk"),
        ("notes.txt", b"hi"),
    ]);
    let m = read_comic(Cursor::new(cbz)).unwrap();
    assert_eq!(m.pages, ["p1.jpg", "p2.jpg", "p10.jpg"]);
    assert_eq!(
        (m.series.as_deref(), m.number, m.title.as_deref(), m.year),
        (Some("Saga"), Some(7.0), Some("Chapter Seven"), Some(2013))
    );
    assert_eq!(m.writer.as_deref(), Some("Brian K. Vaughan"));
    assert_eq!(m.cover.as_deref(), Some(&b"one"[..]));
    assert!(read_comic(Cursor::new(zip_of(&[("a.txt", b"x")]))).is_err());
}
