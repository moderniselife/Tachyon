//! Photo metadata: EXIF (taken date, camera, exposure, GPS, orientation) and pixel dimensions.

use std::io::{BufReader, Read, Seek};

use chrono::{DateTime, FixedOffset, NaiveDateTime, TimeZone, Utc};
use exif::{In, Reader, Tag, Value};
use serde_json::{json, Map, Value as Json};

use crate::dims::image_size;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhotoMeta {
    /// DateTimeOriginal (or CreateDate), as UTC when the camera recorded an offset and as if the
    /// camera clock were UTC otherwise.
    pub taken_at: Option<DateTime<Utc>>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<u32>,
    pub f_number: Option<f32>,
    pub exposure: Option<String>,
    pub focal_length: Option<f32>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub altitude: Option<f32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// EXIF orientation 1..=8 (1 = upright).
    pub orientation: u8,
    /// Everything else worth a line in the info panel.
    pub extra: Json,
}

fn ascii(e: &exif::Exif, tag: Tag) -> Option<String> {
    let f = e.get_field(tag, In::PRIMARY)?;
    match &f.value {
        Value::Ascii(v) => {
            let s = v
                .iter()
                .map(|b| {
                    String::from_utf8_lossy(b)
                        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
                        .to_string()
                })
                .collect::<Vec<_>>()
                .join(" ");
            Some(s).filter(|s| !s.is_empty())
        }
        _ => None,
    }
}

fn uint(e: &exif::Exif, tag: Tag) -> Option<u32> {
    e.get_field(tag, In::PRIMARY)?.value.get_uint(0)
}

fn rational(e: &exif::Exif, tag: Tag) -> Option<f64> {
    match &e.get_field(tag, In::PRIMARY)?.value {
        Value::Rational(v) => v
            .first()
            .filter(|r| r.denom != 0)
            .map(|r| r.num as f64 / r.denom as f64),
        Value::SRational(v) => v
            .first()
            .filter(|r| r.denom != 0)
            .map(|r| r.num as f64 / r.denom as f64),
        _ => None,
    }
}

fn dms(e: &exif::Exif, tag: Tag, reference: Tag, negative: &str) -> Option<f64> {
    let Value::Rational(v) = &e.get_field(tag, In::PRIMARY)?.value else {
        return None;
    };
    if v.len() < 3 || v.iter().any(|r| r.denom == 0) {
        return None;
    }
    let deg = v[0].num as f64 / v[0].denom as f64
        + v[1].num as f64 / v[1].denom as f64 / 60.0
        + v[2].num as f64 / v[2].denom as f64 / 3600.0;
    let sign = if ascii(e, reference).is_some_and(|r| r.eq_ignore_ascii_case(negative)) {
        -1.0
    } else {
        1.0
    };
    Some(sign * deg).filter(|d| d.abs() <= 180.0)
}

fn parse_time(s: &str, offset: Option<&str>) -> Option<DateTime<Utc>> {
    let naive = NaiveDateTime::parse_from_str(s.trim(), "%Y:%m:%d %H:%M:%S").ok()?;
    if naive.and_utc().timestamp() < 0 {
        return None; // "0000:00:00 00:00:00" and friends
    }
    if let Some(o) = offset {
        let o = o.trim();
        if let Ok(off) = o.parse::<FixedOffset>() {
            return off
                .from_local_datetime(&naive)
                .single()
                .map(|d| d.with_timezone(&Utc));
        }
    }
    Some(naive.and_utc())
}

fn exposure_text(secs: f64) -> String {
    if secs >= 1.0 {
        format!("{secs:.1}s").replace(".0s", "s")
    } else if secs > 0.0 {
        format!("1/{}s", (1.0 / secs).round() as u64)
    } else {
        "0s".into()
    }
}

/// Reads EXIF and the image size. A file without EXIF (a PNG, a screenshot) still gets its size;
/// `Err` is only for I/O failures, so a photo that exiftool would call bare is not an error.
pub fn read_photo<R: Read + Seek>(mut reader: R) -> std::io::Result<PhotoMeta> {
    let mut m = PhotoMeta {
        orientation: 1,
        extra: json!({}),
        ..Default::default()
    };
    let exif = {
        let mut br = BufReader::with_capacity(32 << 10, &mut reader);
        Reader::new().read_from_container(&mut br).ok()
    };
    if let Some(e) = &exif {
        let when = ascii(e, Tag::DateTimeOriginal)
            .or_else(|| ascii(e, Tag::DateTimeDigitized))
            .or_else(|| ascii(e, Tag::DateTime));
        let offset = ascii(e, Tag::OffsetTimeOriginal).or_else(|| ascii(e, Tag::OffsetTime));
        m.taken_at = when.and_then(|w| parse_time(&w, offset.as_deref()));
        m.camera_make = ascii(e, Tag::Make);
        m.camera_model = ascii(e, Tag::Model);
        // "Canon Canon EOS 5D": the model often repeats the make
        if let (Some(mk), Some(md)) = (&m.camera_make, &m.camera_model) {
            if md.to_lowercase().starts_with(&mk.to_lowercase()) {
                m.camera_make = None;
            }
        }
        m.lens = ascii(e, Tag::LensModel);
        m.iso = uint(e, Tag::PhotographicSensitivity);
        m.f_number = rational(e, Tag::FNumber).map(|v| v as f32);
        m.exposure = rational(e, Tag::ExposureTime).map(exposure_text);
        m.focal_length = rational(e, Tag::FocalLength).map(|v| v as f32);
        m.latitude = dms(e, Tag::GPSLatitude, Tag::GPSLatitudeRef, "S");
        m.longitude = dms(e, Tag::GPSLongitude, Tag::GPSLongitudeRef, "W");
        if m.latitude.is_some() && m.longitude.is_some() {
            let below = uint(e, Tag::GPSAltitudeRef) == Some(1);
            m.altitude =
                rational(e, Tag::GPSAltitude).map(|a| if below { -(a as f32) } else { a as f32 });
        } else {
            m.latitude = None;
            m.longitude = None;
        }
        m.orientation = uint(e, Tag::Orientation)
            .filter(|o| (1..=8).contains(o))
            .unwrap_or(1) as u8;
        m.width = uint(e, Tag::PixelXDimension).or_else(|| uint(e, Tag::ImageWidth));
        m.height = uint(e, Tag::PixelYDimension).or_else(|| uint(e, Tag::ImageLength));
        let mut extra = Map::new();
        let mut put = |k: &str, t: Tag| {
            if let Some(f) = e.get_field(t, In::PRIMARY) {
                let v = f.display_value().with_unit(e).to_string();
                let v = v.trim().trim_matches('"').to_string();
                if !v.is_empty() {
                    extra.insert(k.into(), json!(v));
                }
            }
        };
        put("software", Tag::Software);
        put("flash", Tag::Flash);
        put("exposureProgram", Tag::ExposureProgram);
        put("meteringMode", Tag::MeteringMode);
        put("whiteBalance", Tag::WhiteBalance);
        put("exposureBias", Tag::ExposureBiasValue);
        put("focalLength35mm", Tag::FocalLengthIn35mmFilm);
        put("colorSpace", Tag::ColorSpace);
        m.extra = Json::Object(extra);
    }
    // the EXIF size is the camera's; trust the header for the stored picture
    if let Some((w, h)) = image_size(&mut reader) {
        // EXIF dimensions describe the unrotated sensor image like the header does
        m.width = Some(w);
        m.height = Some(h);
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_with_and_without_offset() {
        let t = parse_time("2021:07:04 18:30:00", None).unwrap();
        assert_eq!(t.to_rfc3339(), "2021-07-04T18:30:00+00:00");
        let t = parse_time("2021:07:04 18:30:00", Some("+02:00")).unwrap();
        assert_eq!(t.to_rfc3339(), "2021-07-04T16:30:00+00:00");
        assert!(parse_time("0000:00:00 00:00:00", None).is_none());
        assert!(parse_time("garbage", None).is_none());
    }

    #[test]
    fn exposure_text_forms() {
        assert_eq!(exposure_text(0.004), "1/250s");
        assert_eq!(exposure_text(2.0), "2s");
        assert_eq!(exposure_text(1.5), "1.5s");
    }
}
