//! `/Items/{id}/Images/{type}`: anonymous, like Jellyfin (image loaders do not attach headers).
//! Served from the art store the v1 API uses; items without art get a generated solid-colour PNG.

use std::io::Cursor;

use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use image::{ImageFormat, Rgb, RgbImage};
use serde_json::Value;
use tachyon_metadata::ArtError;

use crate::dto::{resolve_art, ImageType};
use crate::error::{JfError, JfResult};
use crate::ids::{self, IdKind};
use crate::params::Params;
use crate::store;
use crate::JfState;

fn parse_hex(c: &str) -> Option<[u8; 3]> {
    let h = c.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Background colour for generated art: the colour picked from the real artwork when known,
/// else the palette entry hashed from the title (same as `/api/v1`).
pub fn placeholder_colour(name: &str, meta: &Value) -> [u8; 3] {
    meta.get("bg")
        .and_then(Value::as_str)
        .and_then(parse_hex)
        .or_else(|| parse_hex(tachyon_api::art::colours(name).0))
        .unwrap_or([0x2b, 0x2b, 0x2e])
}

/// A solid-colour PNG, `width` wide with the aspect ratio of the image type.
pub fn placeholder_png(colour: [u8; 3], width: u32, portrait: bool) -> Vec<u8> {
    let w = width.clamp(16, 1280);
    let h = if portrait { w * 3 / 2 } else { w * 9 / 16 };
    let img = RgbImage::from_pixel(w, h.max(1), Rgb(colour));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .expect("png encoding into memory");
    out
}

fn requested_width(p: &Params) -> Option<u32> {
    ["fillwidth", "maxwidth", "width"]
        .iter()
        .find_map(|k| p.i64(k))
        .filter(|w| *w > 0)
        .map(|w| w.min(4096) as u32)
}

fn not_modified(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|inm| {
            inm.split(',')
                .any(|t| t.trim().trim_start_matches("W/") == etag || t.trim() == "*")
        })
}

fn respond(
    headers: &HeaderMap,
    content_type: &'static str,
    etag: String,
    bytes: Vec<u8>,
    immutable: bool,
) -> Response {
    let cache = if immutable {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=3600"
    };
    let mut h = HeaderMap::new();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if let Ok(e) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, e);
    }
    if not_modified(headers, &etag) {
        return (StatusCode::NOT_MODIFIED, h).into_response();
    }
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    (StatusCode::OK, h, bytes).into_response()
}

async fn serve(
    st: &JfState,
    id: &str,
    ty: &str,
    index: usize,
    width: Option<u32>,
    has_tag: bool,
    headers: &HeaderMap,
) -> JfResult<Response> {
    let ty = ImageType::parse(ty).ok_or_else(|| JfError::not_found("no such image type"))?;
    let guid = id.parse().map_err(|_| JfError::not_found("no such item"))?;
    let (kind, name, meta, show_meta) = match ids::parse(guid) {
        Some((IdKind::Library, lib)) => {
            let l = store::library(st.pool(), lib as i64)
                .await?
                .ok_or_else(|| JfError::not_found("no such item"))?;
            ("library".to_owned(), l.name, Value::Null, None)
        }
        Some((IdKind::Title, t)) => store::image_meta(st.pool(), t as i64)
            .await?
            .ok_or_else(|| JfError::not_found("no such item"))?,
        _ => return Err(JfError::not_found("no such item")),
    };
    if index > 0 {
        return Err(JfError::not_found("no such image"));
    }
    if let (Some(key), Some(store)) = (
        resolve_art(&kind, &meta, show_meta.as_ref(), ty),
        st.art.as_ref(),
    ) {
        match store.variant(&key, width).await {
            Ok(v) => return Ok(respond(headers, v.content_type, v.etag, v.bytes, has_tag)),
            Err(ArtError::NotFound) => {}
            Err(e) => return Err(JfError::internal(e.to_string())),
        }
    }
    // No artwork: a plain tile in the title's colour (libraries and primary/thumb/backdrop only).
    if !matches!(
        ty,
        ImageType::Primary | ImageType::Thumb | ImageType::Backdrop
    ) {
        return Err(JfError::not_found("no such image"));
    }
    let portrait = ty == ImageType::Primary && matches!(kind.as_str(), "movie" | "show" | "season");
    let colour = placeholder_colour(&name, &meta);
    let w = width.unwrap_or(if portrait { 300 } else { 480 });
    let etag = format!(
        "\"gen-{:02x}{:02x}{:02x}-{w}-{}\"",
        colour[0], colour[1], colour[2], portrait as u8
    );
    Ok(respond(
        headers,
        "image/png",
        etag,
        placeholder_png(colour, w, portrait),
        false,
    ))
}

pub async fn image(
    State(st): State<JfState>,
    Path((id, ty)): Path<(String, String)>,
    p: Params,
    headers: HeaderMap,
) -> JfResult<Response> {
    serve(
        &st,
        &id,
        &ty,
        0,
        requested_width(&p),
        p.get("tag").is_some(),
        &headers,
    )
    .await
}

pub async fn image_indexed(
    State(st): State<JfState>,
    Path((id, ty, index)): Path<(String, String, String)>,
    p: Params,
    headers: HeaderMap,
) -> JfResult<Response> {
    let index = index
        .parse()
        .map_err(|_| JfError::not_found("no such image"))?;
    serve(
        &st,
        &id,
        &ty,
        index,
        requested_width(&p),
        p.get("tag").is_some(),
        &headers,
    )
    .await
}

/// The old URL form with every parameter in the path (Jellyfin Web).
#[allow(clippy::type_complexity)]
pub async fn image_legacy(
    State(st): State<JfState>,
    Path((id, ty, index, _tag, _format, max_width, _max_height, _percent, _unplayed)): Path<(
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
    )>,
    p: Params,
    headers: HeaderMap,
) -> JfResult<Response> {
    let index = index
        .parse()
        .map_err(|_| JfError::not_found("no such image"))?;
    let width = max_width
        .parse::<u32>()
        .ok()
        .filter(|w| *w > 0)
        .or_else(|| requested_width(&p));
    serve(&st, &id, &ty, index, width, true, &headers).await
}

/// Avatars: none (clients show initials).
pub async fn no_image() -> JfError {
    JfError::not_found("no image")
}

pub async fn no_image_query() -> JfError {
    JfError::not_found("no image")
}

pub async fn no_image_trickplay() -> JfError {
    JfError::not_found("no trickplay")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn placeholder_is_a_png_of_the_right_shape() {
        let png = placeholder_png([10, 20, 30], 200, true);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let img = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!((img.width(), img.height()), (200, 300));
        assert_eq!(img.get_pixel(5, 5).0, [10, 20, 30]);
        let land = image::load_from_memory(&placeholder_png([0, 0, 0], 320, false)).unwrap();
        assert_eq!((land.width(), land.height()), (320, 180));
    }

    #[test]
    fn colour_prefers_the_picked_one() {
        assert_eq!(
            placeholder_colour("x", &json!({"bg": "#102030"})),
            [0x10, 0x20, 0x30]
        );
        let hashed = placeholder_colour("The Matrix", &json!({"bg": "bad"}));
        assert_eq!(hashed, placeholder_colour("the matrix", &Value::Null));
        assert_eq!(parse_hex("#E8DCC4"), Some([0xe8, 0xdc, 0xc4]));
        assert_eq!(parse_hex("E8DCC4"), None);
    }

    #[test]
    fn widths() {
        assert_eq!(
            requested_width(&Params::parse(Some("maxWidth=300"))),
            Some(300)
        );
        assert_eq!(
            requested_width(&Params::parse(Some("fillWidth=400&maxWidth=300"))),
            Some(400)
        );
        assert_eq!(requested_width(&Params::parse(Some("maxWidth=0"))), None);
        assert_eq!(requested_width(&Params::parse(None)), None);
    }
}
