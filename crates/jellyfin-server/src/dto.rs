//! Building Jellyfin DTOs from catalog rows. Everything here is pure (no I/O) so it can be unit
//! tested and checked against the shapes the Kotlin SDK requires.

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use tachyon_jellyfin_api::datetime::format_datetime_utc;
use tachyon_jellyfin_api::*;

use crate::ids;
use crate::store::{FileRow, ItemRow, LibraryRow, StreamRow};

/// What a DTO needs to know about the request.
pub struct Ctx<'a> {
    pub server_id: &'a str,
    /// Lower-cased `Fields=` values.
    pub fields: &'a HashSet<String>,
    /// One item was asked for by id: include the heavy properties (Jellyfin does).
    pub single: bool,
}

impl Ctx<'_> {
    pub fn wants(&self, field: &str) -> bool {
        self.single || self.fields.contains(field)
    }
}

pub fn dt(t: chrono::DateTime<chrono::Utc>) -> String {
    format_datetime_utc(t.timestamp(), t.timestamp_subsec_nanos())
}

// ---- images ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageType {
    Primary,
    Backdrop,
    Thumb,
    Logo,
    Banner,
    Art,
    Disc,
}

impl ImageType {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "primary" => Self::Primary,
            "backdrop" => Self::Backdrop,
            "thumb" => Self::Thumb,
            "logo" => Self::Logo,
            "banner" => Self::Banner,
            "art" => Self::Art,
            "disc" => Self::Disc,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Primary => "Primary",
            Self::Backdrop => "Backdrop",
            Self::Thumb => "Thumb",
            Self::Logo => "Logo",
            Self::Banner => "Banner",
            Self::Art => "Art",
            Self::Disc => "Disc",
        }
    }
}

fn art_key(meta: &Value, field: &str) -> Option<String> {
    let url = meta.get(field)?.as_str()?;
    tachyon_metadata::art::key_from_url(url).map(str::to_owned)
}

/// The art-store key serving `ty` for a title of `kind`, with the fallbacks that make clients
/// look good: seasons use the show's poster, episodes without a still use the show's backdrop.
pub fn resolve_art(
    kind: &str,
    meta: &Value,
    show_meta: Option<&Value>,
    ty: ImageType,
) -> Option<String> {
    let own = |f: &str| art_key(meta, f);
    let show = |f: &str| show_meta.and_then(|m| art_key(m, f));
    match (kind, ty) {
        ("movie" | "show", ImageType::Primary) => own("poster"),
        ("season", ImageType::Primary) => own("poster").or_else(|| show("poster")),
        ("episode", ImageType::Primary) => own("thumb")
            .or_else(|| own("poster"))
            .or_else(|| show("backdrop")),
        ("movie" | "show", ImageType::Thumb) => own("thumb").or_else(|| own("backdrop")),
        ("season", ImageType::Thumb) => show("thumb").or_else(|| show("backdrop")),
        ("episode", ImageType::Thumb) => own("thumb"),
        ("movie" | "show", ImageType::Backdrop) => own("backdrop"),
        ("movie" | "show", ImageType::Logo) => own("logo"),
        _ => None,
    }
}

/// Image types an item advertises in `ImageTags` (the tag is the art key: content addressed).
fn image_tags(row: &ItemRow) -> HashMap<String, String> {
    let mut tags = HashMap::new();
    for ty in [ImageType::Primary, ImageType::Thumb, ImageType::Logo] {
        if let Some(k) = resolve_art(&row.kind, &row.metadata, row.show_meta.as_ref(), ty) {
            tags.insert(ty.name().to_owned(), k);
        }
    }
    tags
}

// ---- user data ------------------------------------------------------------------------------

fn is_folder(kind: &str) -> bool {
    matches!(kind, "show" | "season")
}

pub fn user_data(row: &ItemRow) -> UserItemDataDto {
    let folder = is_folder(&row.kind);
    let played = if folder {
        row.ep_total.unwrap_or(0) > 0 && row.ep_unplayed.unwrap_or(0) == 0
    } else {
        row.played == Some(true)
    };
    let position = if played || folder {
        0
    } else {
        row.position_ms.unwrap_or(0).max(0)
    };
    let percentage = match (position, row.duration_ms) {
        (p, Some(d)) if p > 0 && d > 0 => Some((p as f64 / d as f64 * 100.0).clamp(0.0, 100.0)),
        _ => None,
    };
    UserItemDataDto {
        playback_position_ticks: ms_to_ticks(position),
        play_count: if folder {
            i32::from(played)
        } else {
            row.play_count.unwrap_or(0)
        },
        is_favorite: row.favorite,
        played,
        key: row
            .tmdb_id
            .map(|t| t.to_string())
            .unwrap_or_else(|| ids::title(row.id).to_dashed()),
        item_id: ids::title(row.id),
        rating: None,
        played_percentage: percentage,
        unplayed_item_count: folder.then(|| row.ep_unplayed.unwrap_or(0) as i32),
        likes: None,
        last_played_date: row.last_played.map(dt),
    }
}

// ---- media sources --------------------------------------------------------------------------

/// Jellyfin container name of a file: the extension when it is a known one, else what the probe said.
pub fn container_of(file: &FileRow) -> String {
    let ext = file
        .path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "mkv" | "mp4" | "m4v" | "avi" | "mov" | "webm" | "ts" | "m2ts" | "wmv" | "flv" | "mpg"
        | "mpeg" => ext,
        _ => file
            .container
            .as_deref()
            .and_then(|c| c.split(',').next())
            .unwrap_or("mkv")
            .to_owned(),
    }
}

fn language_name(code: &str) -> String {
    match code.to_ascii_lowercase().as_str() {
        "eng" | "en" => "English".into(),
        "jpn" | "ja" => "Japanese".into(),
        "spa" | "es" => "Spanish".into(),
        "fre" | "fra" | "fr" => "French".into(),
        "ger" | "deu" | "de" => "German".into(),
        "ita" | "it" => "Italian".into(),
        "por" | "pt" => "Portuguese".into(),
        "rus" | "ru" => "Russian".into(),
        "kor" | "ko" => "Korean".into(),
        "chi" | "zho" | "zh" => "Chinese".into(),
        "und" | "" => "Undetermined".into(),
        other => other.to_uppercase(),
    }
}

pub fn channel_layout(channels: i32) -> Option<&'static str> {
    Some(match channels {
        1 => "mono",
        2 => "stereo",
        6 => "5.1",
        8 => "7.1",
        _ => return None,
    })
}

pub fn range_type(hdr: Option<&str>) -> (VideoRange, VideoRangeType) {
    let Some(h) = hdr.map(str::to_ascii_lowercase).filter(|h| !h.is_empty()) else {
        return (VideoRange::SDR, VideoRangeType::SDR);
    };
    let t = if h.contains("dolby") || h.contains("dovi") || h == "dv" || h.starts_with("dv ") {
        VideoRangeType::DOVI
    } else if h.contains("hdr10+") || h.contains("hdr10plus") {
        VideoRangeType::HDR10Plus
    } else if h.contains("hlg") {
        VideoRangeType::HLG
    } else if h.contains("hdr") || h.contains("pq") || h.contains("2084") {
        VideoRangeType::HDR10
    } else if h == "sdr" {
        return (VideoRange::SDR, VideoRangeType::SDR);
    } else {
        return (VideoRange::Unknown, VideoRangeType::Unknown);
    };
    (VideoRange::HDR, t)
}

fn is_text_subtitle(codec: &str) -> bool {
    matches!(
        codec,
        "subrip"
            | "srt"
            | "ass"
            | "ssa"
            | "webvtt"
            | "vtt"
            | "mov_text"
            | "text"
            | "subviewer"
            | "microdvd"
    )
}

pub fn media_stream(s: &StreamRow) -> MediaStream {
    let codec = s.codec.clone().unwrap_or_default().to_ascii_lowercase();
    let mut m = MediaStream {
        index: s.idx,
        is_default: s.is_default,
        codec: (!codec.is_empty()).then(|| codec.clone()),
        language: s.language.clone().filter(|l| !l.is_empty()),
        bit_rate: s.bitrate.and_then(|b| i32::try_from(b).ok()),
        ..Default::default()
    };
    let lang = s.language.as_deref().map(language_name);
    match s.kind.as_str() {
        "video" => {
            m.stream_type = MediaStreamType::Video;
            m.width = s.width;
            m.height = s.height;
            let (range, range_type) = range_type(s.hdr.as_deref());
            m.video_range = range;
            m.video_range_type = range_type;
            m.is_avc = Some(codec == "h264");
            let res = s.height.map(|h| format!("{h}p")).unwrap_or_default();
            m.display_title = Some(format!("{res} {}", codec.to_uppercase()).trim().to_owned());
        }
        "audio" => {
            m.stream_type = MediaStreamType::Audio;
            m.channels = s.channels;
            m.channel_layout = s.channels.and_then(channel_layout).map(str::to_owned);
            let mut parts = vec![
                lang.clone().unwrap_or_else(|| "Undetermined".into()),
                codec.to_uppercase(),
            ];
            if let Some(l) = m.channel_layout.clone() {
                parts.push(l);
            }
            if s.is_default {
                parts.push("Default".into());
            }
            m.display_title = Some(parts.join(" - "));
        }
        _ => {
            m.stream_type = MediaStreamType::Subtitle;
            m.is_text_subtitle_stream = is_text_subtitle(&codec);
            m.delivery_method = Some(SubtitleDeliveryMethod::Embed);
            let mut parts = vec![
                lang.unwrap_or_else(|| "Undetermined".into()),
                codec.to_uppercase(),
            ];
            if s.is_default {
                parts.push("Default".into());
            }
            m.display_title = Some(parts.join(" - "));
        }
    }
    m
}

/// One playable version. `primary` is the item's own id (real Jellyfin uses the item id as the
/// source id of a single-file item); extra versions use the file's GUID.
pub fn media_source(
    item: Guid,
    file: &FileRow,
    primary: bool,
    streams: &[StreamRow],
    with_streams: bool,
) -> MediaSourceInfo {
    let media: Vec<MediaStream> = streams.iter().map(media_stream).collect();
    let duration = file.duration_ms.filter(|d| *d > 0);
    let default_audio = streams
        .iter()
        .find(|s| s.kind == "audio" && s.is_default)
        .or_else(|| streams.iter().find(|s| s.kind == "audio"))
        .map(|s| s.idx);
    let default_sub = streams
        .iter()
        .find(|s| s.kind == "subtitle" && s.is_default)
        .map(|s| s.idx);
    let name = file.label.clone().or_else(|| {
        file.path
            .rsplit('/')
            .next()
            .map(|n| n.rsplit_once('.').map_or(n, |(stem, _)| stem).to_owned())
    });
    MediaSourceInfo {
        protocol: MediaProtocol::File,
        supports_direct_play: true,
        supports_direct_stream: true,
        supports_transcoding: false,
        supports_probing: true,
        id: Some(if primary {
            item.to_string()
        } else {
            ids::file(file.id).to_string()
        }),
        container: Some(container_of(file)),
        size: Some(file.size),
        name,
        etag: Some(format!("{:x}", file.id)),
        run_time_ticks: duration.map(ms_to_ticks),
        bitrate: duration.and_then(|d| i32::try_from(file.size.saturating_mul(8_000) / d).ok()),
        video_type: Some(VideoType::VideoFile),
        media_streams: with_streams.then_some(media),
        default_audio_stream_index: default_audio,
        default_subtitle_stream_index: default_sub,
        ..Default::default()
    }
}

// ---- items ----------------------------------------------------------------------------------

pub fn item_kind(kind: &str) -> BaseItemKind {
    match kind {
        "movie" => BaseItemKind::Movie,
        "show" => BaseItemKind::Series,
        "season" => BaseItemKind::Season,
        _ => BaseItemKind::Episode,
    }
}

fn strings(meta: &Value, key: &str) -> Vec<String> {
    meta.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn series_status(meta: &Value) -> Option<String> {
    match meta.get("status")?.as_str()? {
        "Ended" | "Canceled" | "Cancelled" => Some("Ended".into()),
        "Returning Series" | "Continuing" | "In Production" => Some("Continuing".into()),
        _ => None,
    }
}

fn premiere(row: &ItemRow) -> Option<String> {
    let date = row.air_date.or_else(|| {
        row.metadata
            .get("releaseDate")
            .and_then(Value::as_str)
            .and_then(|d| d.parse().ok())
    })?;
    let secs = date.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
    Some(format_datetime_utc(secs, 0))
}

/// The `BaseItemDto` of a title. `files`/`streams` are only needed when media sources, streams or
/// container details are asked for (pass empty otherwise).
pub fn base_item(
    row: &ItemRow,
    files: &[FileRow],
    streams: &HashMap<i64, Vec<StreamRow>>,
    ctx: &Ctx,
) -> BaseItemDto {
    let id = ids::title(row.id);
    let meta = &row.metadata;
    let playable = matches!(row.kind.as_str(), "movie" | "episode");
    let folder = is_folder(&row.kind);
    let mut d = BaseItemDto {
        id,
        item_type: item_kind(&row.kind),
        name: Some(row.name.clone()),
        server_id: Some(ctx.server_id.to_owned()),
        etag: Some(format!("{:x}", row.updated_at.timestamp_micros())),
        date_created: Some(dt(row.added_at)),
        sort_name: Some(row.sort_name.clone()),
        can_delete: Some(false),
        can_download: playable.then_some(true),
        is_folder: Some(folder),
        premiere_date: premiere(row),
        production_year: row.year.or_else(|| {
            row.air_date
                .map(|d| d.format("%Y").to_string().parse().unwrap_or(0))
                .filter(|y| *y > 0)
        }),
        official_rating: meta
            .get("contentRating")
            .and_then(Value::as_str)
            .map(str::to_owned),
        community_rating: meta.get("rating").and_then(Value::as_f64),
        user_data: Some(user_data(row)),
        location_type: playable.then_some(LocationType::FileSystem),
        media_type: playable.then(|| "Video".to_owned()),
        run_time_ticks: if playable {
            row.duration_ms.filter(|d| *d > 0).map(ms_to_ticks)
        } else {
            None
        },
        ..Default::default()
    };

    let mut providers: HashMap<String, Option<String>> = HashMap::new();
    if let Some(t) = row.tmdb_id {
        providers.insert("Tmdb".into(), Some(t.to_string()));
    }
    if let Some(t) = row.tvdb_id {
        providers.insert("Tvdb".into(), Some(t.to_string()));
    }
    if let Some(i) = &row.imdb_id {
        providers.insert("Imdb".into(), Some(i.clone()));
    }
    if ctx.wants("providerids") {
        d.provider_ids = Some(providers);
    }

    if ctx.wants("overview") {
        d.overview = row.overview.clone();
    }
    if ctx.wants("genres") {
        let g = strings(meta, "genres");
        d.genre_items = Some(
            g.iter()
                .map(|n| NameGuidPair {
                    id: ids::name(n),
                    name: Some(n.clone()),
                })
                .collect(),
        );
        d.genres = Some(g);
    }
    if ctx.wants("taglines") {
        d.taglines = Some(
            meta.get("tagline")
                .and_then(Value::as_str)
                .map(|t| vec![t.to_owned()])
                .unwrap_or_default(),
        );
    }
    if ctx.wants("studios") {
        let mut s = strings(meta, "studios");
        if s.is_empty() {
            s.extend(
                ["studio", "network"]
                    .iter()
                    .filter_map(|k| meta.get(*k).and_then(Value::as_str).map(str::to_owned)),
            );
        }
        d.studios = Some(
            s.into_iter()
                .map(|n| NameGuidPair {
                    id: ids::name(&n),
                    name: Some(n),
                })
                .collect(),
        );
    }
    if ctx.wants("people") {
        let people = meta
            .get("cast")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or(&[]);
        d.people = Some(
            people
                .iter()
                .filter_map(|p| {
                    let name = p.get("name")?.as_str()?.to_owned();
                    Some(BaseItemPerson {
                        id: ids::name(&name),
                        role: p
                            .get("character")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        person_type: Some("Actor".into()),
                        name: Some(name),
                        primary_image_tag: None,
                    })
                })
                .collect(),
        );
    }
    if ctx.wants("path") {
        if let Some(f) = files.first() {
            d.path = Some(format!("/{}", f.path.trim_start_matches('/')));
        }
    }
    if ctx.wants("chapters") && playable {
        d.chapters = Some(Vec::new());
    }

    let tags = image_tags(row);
    d.primary_image_aspect_ratio =
        tags.contains_key("Primary")
            .then_some(if row.kind == "episode" {
                16.0 / 9.0
            } else {
                2.0 / 3.0
            });
    d.image_tags = Some(tags);
    if matches!(row.kind.as_str(), "movie" | "show") {
        d.backdrop_image_tags = Some(
            resolve_art(&row.kind, meta, None, ImageType::Backdrop)
                .into_iter()
                .collect(),
        );
    } else {
        d.backdrop_image_tags = Some(Vec::new());
    }

    match row.kind.as_str() {
        "show" => {
            d.child_count = Some(row.season_count.unwrap_or(0) as i32);
            d.recursive_item_count = Some(row.ep_total.unwrap_or(0) as i32);
            d.status = series_status(meta);
            d.parent_id = row.lib.map(ids::library);
        }
        "season" => {
            d.index_number = row.season_number;
            d.child_count = Some(row.ep_total.unwrap_or(0) as i32);
            d.recursive_item_count = d.child_count;
            d.parent_id = row.parent_id.map(ids::title);
            fill_series(&mut d, row);
        }
        "episode" => {
            d.index_number = row.episode_number;
            d.parent_index_number = row.parent_season_number;
            d.parent_id = row.parent_id.map(ids::title);
            d.season_id = row.parent_id.map(ids::title);
            d.season_name = row.season_name.clone();
            fill_series(&mut d, row);
        }
        _ => {
            d.parent_id = row.lib.map(ids::library);
        }
    }

    if playable {
        let best = files.first();
        if !files.is_empty() {
            d.media_source_count = Some(files.len() as i32);
        }
        d.container = best.map(container_of);
        if let Some(f) = best {
            let ss = streams.get(&f.id).map(Vec::as_slice).unwrap_or(&[]);
            if let Some(v) = ss.iter().find(|s| s.kind == "video") {
                d.width = v.width;
                d.height = v.height;
                d.is_hd = v.height.map(|h| h >= 720);
            }
            d.has_subtitles = Some(ss.iter().any(|s| s.kind == "subtitle"));
            d.video_type = Some(VideoType::VideoFile);
        }
        if ctx.wants("mediasources") {
            d.media_sources = Some(
                files
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        media_source(
                            id,
                            f,
                            i == 0,
                            streams.get(&f.id).map(Vec::as_slice).unwrap_or(&[]),
                            true,
                        )
                    })
                    .collect(),
            );
        }
        if ctx.wants("mediastreams") {
            d.media_streams = best.map(|f| {
                streams
                    .get(&f.id)
                    .map(|s| s.iter().map(media_stream).collect())
                    .unwrap_or_default()
            });
        }
    }
    d
}

/// Series/season context of episodes and seasons, with the parent artwork clients fall back to.
fn fill_series(d: &mut BaseItemDto, row: &ItemRow) {
    let Some(show) = row.show_id else { return };
    let show_id = ids::title(show);
    d.series_id = Some(show_id);
    d.series_name = row.show_name.clone();
    let Some(sm) = row.show_meta.as_ref() else {
        return;
    };
    d.series_primary_image_tag = art_key(sm, "poster");
    if let Some(b) = art_key(sm, "backdrop") {
        d.parent_backdrop_item_id = Some(show_id);
        d.parent_backdrop_image_tags = Some(vec![b]);
    }
    if let Some(l) = art_key(sm, "logo") {
        d.parent_logo_item_id = Some(show_id);
        d.parent_logo_image_tag = Some(l);
    }
    if let Some(t) = art_key(sm, "thumb").or_else(|| art_key(sm, "backdrop")) {
        d.parent_thumb_item_id = Some(show_id);
        d.parent_thumb_image_tag = Some(t);
    }
    if row.kind == "season" {
        d.series_thumb_image_tag = art_key(sm, "thumb");
    }
}

/// A library as a view (`CollectionFolder`).
pub fn library_item(lib: &LibraryRow, ctx: &Ctx) -> BaseItemDto {
    let collection_type = match lib.kind.as_str() {
        "movies" => Some(CollectionType::Movies),
        "shows" | "anime" => Some(CollectionType::Tvshows),
        _ => None,
    };
    let id = ids::library(lib.id);
    BaseItemDto {
        id,
        item_type: BaseItemKind::CollectionFolder,
        name: Some(lib.name.clone()),
        sort_name: Some(lib.name.to_lowercase()),
        server_id: Some(ctx.server_id.to_owned()),
        etag: Some(format!("{:x}", lib.id)),
        date_created: Some(dt(lib.created_at)),
        can_delete: Some(false),
        can_download: Some(false),
        is_folder: Some(true),
        collection_type,
        child_count: Some(lib.count as i32),
        location_type: Some(LocationType::FileSystem),
        image_tags: Some(HashMap::from([(
            "Primary".to_owned(),
            format!("lib{}", lib.id),
        )])),
        backdrop_image_tags: Some(Vec::new()),
        primary_image_aspect_ratio: Some(16.0 / 9.0),
        user_data: Some(UserItemDataDto {
            key: id.to_dashed(),
            item_id: id,
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub fn query_result(items: Vec<BaseItemDto>, total: i64, start: i64) -> BaseItemDtoQueryResult {
    BaseItemDtoQueryResult {
        items,
        total_record_count: total.clamp(0, i32::MAX as i64) as i32,
        start_index: start.clamp(0, i32::MAX as i64) as i32,
    }
}

pub fn search_hint(d: &BaseItemDto, matched: &str) -> SearchHint {
    SearchHint {
        item_id: d.id,
        id: d.id,
        name: d.name.clone(),
        matched_term: Some(matched.to_owned()),
        production_year: d.production_year,
        primary_image_tag: d
            .image_tags
            .as_ref()
            .and_then(|t| t.get("Primary").cloned()),
        hint_type: Some(d.item_type),
        is_folder: d.is_folder,
        run_time_ticks: d.run_time_ticks,
        media_type: d.media_type.clone(),
        series: d.series_name.clone(),
    }
}

// ---- users ----------------------------------------------------------------------------------

/// A Jellyfin user: a Tachyon profile. `admin` is the account's permission.
pub fn user_dto(profile: i64, name: &str, admin: bool, server_id: &str) -> UserDto {
    UserDto {
        name: Some(name.to_owned()),
        server_id: Some(server_id.to_owned()),
        id: ids::profile(profile),
        has_password: Some(true),
        has_configured_password: Some(true),
        has_configured_easy_password: Some(false),
        enable_auto_login: Some(false),
        configuration: Some(UserConfiguration::default()),
        policy: Some(UserPolicy {
            is_administrator: admin,
            // No transcoder: say so instead of letting a client wait for one.
            enable_audio_playback_transcoding: false,
            enable_video_playback_transcoding: false,
            enable_playback_remuxing: false,
            enable_live_tv_access: false,
            enable_live_tv_management: false,
            ..UserPolicy::default()
        }),
        ..Default::default()
    }
}

pub fn session_info(user: &UserDto, device: &AuthHeader, server_id: &str) -> SessionInfoDto {
    let now = dt(chrono::Utc::now());
    let device_id = device.device_id.clone().unwrap_or_default();
    SessionInfoDto {
        playable_media_types: vec!["Audio".into(), "Video".into()],
        user_id: user.id,
        last_activity_date: now.clone(),
        last_playback_check_in: now,
        is_active: true,
        supports_media_control: false,
        supports_remote_control: false,
        has_custom_device_name: false,
        supported_commands: Vec::new(),
        id: Some(hex_id(&format!("{}:{}", user.id, device_id))),
        user_name: user.name.clone(),
        client: device.client.clone(),
        device_name: device.device.clone(),
        device_id: device.device_id.clone(),
        application_version: device.version.clone(),
        server_id: Some(server_id.to_owned()),
    }
}

fn hex_id(s: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(s.as_bytes())[..16])
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use serde_json::json;

    pub fn row(kind: &str) -> ItemRow {
        ItemRow {
            id: 5,
            kind: kind.into(),
            parent_id: None,
            lib: Some(2),
            tmdb_id: Some(603),
            tvdb_id: None,
            imdb_id: Some("tt0133093".into()),
            name: "The Matrix".into(),
            sort_name: "matrix".into(),
            year: Some(1999),
            season_number: None,
            episode_number: None,
            absolute_number: None,
            air_date: None,
            overview: Some("Neo.".into()),
            metadata: json!({
                "poster": format!("/api/v1/art/{}", "a".repeat(40)),
                "backdrop": format!("/api/v1/art/{}", "b".repeat(40)),
                "logo": format!("/api/v1/art/{}", "c".repeat(40)),
                "genres": ["Action", "Sci-Fi"], "rating": 8.2, "contentRating": "R", "runtimeMs": 8160000,
                "cast": [{"name": "Keanu Reeves", "character": "Neo"}],
            }),
            added_at: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            updated_at: Utc.timestamp_opt(1_700_000_100, 0).unwrap(),
            show_id: None,
            show_name: None,
            show_meta: None,
            season_name: None,
            parent_season_number: None,
            season_count: None,
            ep_total: None,
            ep_unplayed: None,
            duration_ms: Some(8_160_000),
            position_ms: None,
            played: None,
            play_count: None,
            last_played: None,
            favorite: false,
        }
    }

    fn ctx<'a>(fields: &'a HashSet<String>, single: bool) -> Ctx<'a> {
        Ctx {
            server_id: "srv",
            fields,
            single,
        }
    }

    fn file() -> FileRow {
        FileRow {
            id: 9,
            title_id: 5,
            path: "movies/The Matrix (1999).mkv".into(),
            size: 8_000_000_000,
            container: Some("matroska,webm".into()),
            duration_ms: Some(8_160_000),
            source: "s".into(),
            label: None,
        }
    }

    fn streams() -> HashMap<i64, Vec<StreamRow>> {
        let s = |idx: i32,
                 kind: &str,
                 codec: &str,
                 lang: Option<&str>,
                 ch: Option<i32>,
                 h: Option<i32>,
                 def: bool| StreamRow {
            file_id: 9,
            idx,
            kind: kind.into(),
            codec: Some(codec.into()),
            language: lang.map(Into::into),
            channels: ch,
            bitrate: Some(1000),
            width: h.map(|h| h * 16 / 9),
            height: h,
            hdr: None,
            is_default: def,
            pix_fmt: None,
        };
        HashMap::from([(
            9,
            vec![
                s(0, "video", "h264", None, None, Some(1080), true),
                s(1, "audio", "ac3", Some("eng"), Some(6), None, true),
                s(2, "subtitle", "subrip", Some("eng"), None, None, false),
            ],
        )])
    }

    #[test]
    fn movie_dto_shape() {
        let f = HashSet::new();
        let d = base_item(&row("movie"), &[file()], &streams(), &ctx(&f, false));
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["Type"], "Movie");
        assert_eq!(v["Id"], ids::title(5).to_string());
        assert_eq!(v["MediaType"], "Video");
        assert_eq!(v["IsFolder"], false);
        assert_eq!(v["RunTimeTicks"], 81_600_000_000i64);
        assert_eq!(v["ImageTags"]["Primary"], "a".repeat(40));
        assert_eq!(v["BackdropImageTags"][0], "b".repeat(40));
        assert_eq!(v["ParentId"], ids::library(2).to_string());
        assert_eq!(v["Container"], "mkv");
        assert_eq!(v["Width"], 1920);
        assert_eq!(v["UserData"]["Played"], false);
        assert!(v.get("Overview").is_none(), "heavy fields only when asked");
        assert!(v.get("MediaSources").is_none());
        assert!(
            v.as_object().unwrap().values().all(|x| !x.is_null()),
            "nulls are omitted"
        );
    }

    #[test]
    fn fields_and_single_unlock_heavy_properties() {
        let f: HashSet<String> = [
            "overview",
            "genres",
            "mediasources",
            "people",
            "providerids",
        ]
        .map(String::from)
        .into();
        let d = base_item(&row("movie"), &[file()], &streams(), &ctx(&f, false));
        assert_eq!(d.overview.as_deref(), Some("Neo."));
        assert_eq!(d.genres.as_ref().unwrap(), &["Action", "Sci-Fi"]);
        assert_eq!(
            d.people.as_ref().unwrap()[0].name.as_deref(),
            Some("Keanu Reeves")
        );
        assert_eq!(
            d.provider_ids.as_ref().unwrap()["Imdb"].as_deref(),
            Some("tt0133093")
        );
        let ms = d.media_sources.as_ref().unwrap();
        assert_eq!(ms.len(), 1);
        assert_eq!(
            ms[0].id.as_deref(),
            Some(ids::title(5).to_string().as_str()),
            "single file: source id is the item id"
        );
        let none = HashSet::new();
        let single = base_item(&row("movie"), &[file()], &streams(), &ctx(&none, true));
        assert!(single.media_sources.is_some() && single.overview.is_some());
    }

    #[test]
    fn media_source_has_every_required_field_and_no_transcoding() {
        let s = media_source(ids::title(5), &file(), true, &streams()[&9], true);
        let v = serde_json::to_value(&s).unwrap();
        for k in [
            "Protocol",
            "Type",
            "IsRemote",
            "ReadAtNativeFramerate",
            "IgnoreDts",
            "IgnoreIndex",
            "GenPtsInput",
            "SupportsTranscoding",
            "SupportsDirectStream",
            "SupportsDirectPlay",
            "IsInfiniteStream",
            "RequiresOpening",
            "RequiresClosing",
            "RequiresLooping",
            "SupportsProbing",
            "TranscodingSubProtocol",
            "HasSegments",
        ] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
        assert_eq!(v["SupportsDirectPlay"], true);
        assert_eq!(v["SupportsTranscoding"], false);
        assert!(
            v.get("TranscodingUrl").is_none() && v.get("Path").is_none(),
            "no source path or transcode url leaks"
        );
        assert_eq!(v["Container"], "mkv");
        assert_eq!(v["Size"], 8_000_000_000i64);
        assert_eq!(v["Bitrate"], 7_843_137);
        assert_eq!(v["DefaultAudioStreamIndex"], 1);
        assert!(v.get("DefaultSubtitleStreamIndex").is_none());
        // Second version gets the file's own GUID.
        let extra = media_source(ids::title(5), &file(), false, &[], false);
        assert_eq!(extra.id.as_deref(), Some(ids::file(9).to_string().as_str()));
        assert!(extra.media_streams.is_none());
    }

    #[test]
    fn media_streams_have_required_fields_and_valid_enums() {
        let st = streams();
        let ms: Vec<MediaStream> = st[&9].iter().map(media_stream).collect();
        let v = serde_json::to_value(&ms).unwrap();
        for s in v.as_array().unwrap() {
            for k in [
                "Index",
                "Type",
                "IsInterlaced",
                "IsDefault",
                "IsForced",
                "IsHearingImpaired",
                "IsOriginal",
                "IsExternal",
                "IsTextSubtitleStream",
                "SupportsExternalStream",
                "VideoRange",
                "VideoRangeType",
                "AudioSpatialFormat",
            ] {
                assert!(s.get(k).is_some(), "missing {k} in {s}");
            }
        }
        assert_eq!(v[0]["Type"], "Video");
        assert_eq!(v[0]["VideoRangeType"], "SDR");
        assert_eq!(v[0]["DisplayTitle"], "1080p H264");
        assert_eq!(v[1]["DisplayTitle"], "English - AC3 - 5.1 - Default");
        assert_eq!(v[1]["ChannelLayout"], "5.1");
        assert_eq!(v[2]["Type"], "Subtitle");
        assert_eq!(v[2]["IsTextSubtitleStream"], true);
        assert_eq!(v[2]["DeliveryMethod"], "Embed");
    }

    #[test]
    fn hdr_mapping() {
        assert_eq!(range_type(None), (VideoRange::SDR, VideoRangeType::SDR));
        assert_eq!(
            range_type(Some("HDR10")),
            (VideoRange::HDR, VideoRangeType::HDR10)
        );
        assert_eq!(
            range_type(Some("Dolby Vision")),
            (VideoRange::HDR, VideoRangeType::DOVI)
        );
        assert_eq!(
            range_type(Some("HLG")),
            (VideoRange::HDR, VideoRangeType::HLG)
        );
        assert_eq!(
            range_type(Some("HDR10+")),
            (VideoRange::HDR, VideoRangeType::HDR10Plus)
        );
        assert_eq!(
            range_type(Some("weird")),
            (VideoRange::Unknown, VideoRangeType::Unknown)
        );
    }

    #[test]
    fn user_data_rules() {
        let mut r = row("movie");
        r.position_ms = Some(2_040_000);
        r.played = Some(false);
        r.favorite = true;
        let u = user_data(&r);
        assert_eq!(u.playback_position_ticks, 20_400_000_000);
        assert!((u.played_percentage.unwrap() - 25.0).abs() < 1e-9);
        assert!(u.is_favorite && !u.played);
        assert_eq!(u.key, "603");
        r.played = Some(true);
        r.play_count = Some(2);
        let u = user_data(&r);
        assert!(u.played);
        assert_eq!(u.playback_position_ticks, 0, "no resume point once played");
        assert_eq!(u.play_count, 2);
        // A series is played when no playable episode is left unplayed.
        let mut s = row("show");
        s.ep_total = Some(6);
        s.ep_unplayed = Some(2);
        let u = user_data(&s);
        assert!(!u.played);
        assert_eq!(u.unplayed_item_count, Some(2));
        s.ep_unplayed = Some(0);
        assert!(user_data(&s).played);
        s.ep_total = Some(0);
        assert!(!user_data(&s).played, "an empty series is not played");
    }

    #[test]
    fn episode_and_season_context() {
        let none = HashSet::new();
        let show_meta = json!({"poster": format!("/api/v1/art/{}", "d".repeat(40)), "backdrop": format!("/api/v1/art/{}", "e".repeat(40))});
        let mut e = row("episode");
        e.id = 11;
        e.parent_id = Some(10);
        e.show_id = Some(9);
        e.show_name = Some("The Office".into());
        e.show_meta = Some(show_meta.clone());
        e.season_name = Some("Season 2".into());
        e.parent_season_number = Some(2);
        e.episode_number = Some(3);
        e.metadata = json!({});
        let d = base_item(&e, &[], &HashMap::new(), &ctx(&none, false));
        assert_eq!(d.item_type, BaseItemKind::Episode);
        assert_eq!(d.series_id, Some(ids::title(9)));
        assert_eq!(d.season_id, Some(ids::title(10)));
        assert_eq!(d.series_name.as_deref(), Some("The Office"));
        assert_eq!((d.index_number, d.parent_index_number), (Some(3), Some(2)));
        assert_eq!(d.parent_backdrop_item_id, Some(ids::title(9)));
        assert_eq!(
            d.parent_backdrop_image_tags.as_ref().unwrap()[0],
            "e".repeat(40)
        );
        assert_eq!(
            d.series_primary_image_tag.as_deref(),
            Some("d".repeat(40).as_str())
        );
        // No own still: Primary falls back to the show's backdrop.
        assert_eq!(d.image_tags.as_ref().unwrap()["Primary"], "e".repeat(40));
        assert_eq!(d.primary_image_aspect_ratio, Some(16.0 / 9.0));

        let mut s = row("season");
        s.id = 10;
        s.parent_id = Some(9);
        s.show_id = Some(9);
        s.show_name = Some("The Office".into());
        s.show_meta = Some(show_meta);
        s.season_number = Some(2);
        s.metadata = json!({});
        s.ep_total = Some(3);
        s.ep_unplayed = Some(3);
        let d = base_item(&s, &[], &HashMap::new(), &ctx(&none, false));
        assert_eq!(d.item_type, BaseItemKind::Season);
        assert_eq!(d.index_number, Some(2));
        assert_eq!(d.series_id, Some(ids::title(9)));
        assert_eq!(d.is_folder, Some(true));
        assert_eq!(d.child_count, Some(3));
        assert_eq!(
            d.image_tags.as_ref().unwrap()["Primary"],
            "d".repeat(40),
            "season poster falls back to the show's"
        );
    }

    #[test]
    fn series_dto() {
        let none = HashSet::new();
        let mut s = row("show");
        s.metadata = json!({"status": "Returning Series"});
        s.season_count = Some(2);
        s.ep_total = Some(6);
        s.ep_unplayed = Some(6);
        let d = base_item(&s, &[], &HashMap::new(), &ctx(&none, false));
        assert_eq!(d.status.as_deref(), Some("Continuing"));
        assert_eq!((d.child_count, d.recursive_item_count), (Some(2), Some(6)));
        assert!(d.media_type.is_none() && d.run_time_ticks.is_none());
        assert_eq!(d.user_data.unwrap().unplayed_item_count, Some(6));
    }

    #[test]
    fn library_view_dto() {
        let none = HashSet::new();
        let lib = |kind: &str| LibraryRow {
            id: 2,
            name: "Movies".into(),
            kind: kind.into(),
            created_at: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            count: 12,
        };
        let d = library_item(&lib("movies"), &ctx(&none, false));
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["Type"], "CollectionFolder");
        assert_eq!(v["CollectionType"], "movies");
        assert_eq!(v["IsFolder"], true);
        assert!(v["ImageTags"]["Primary"].is_string());
        assert_eq!(
            library_item(&lib("anime"), &ctx(&none, false)).collection_type,
            Some(CollectionType::Tvshows)
        );
        assert_eq!(
            library_item(&lib("mixed"), &ctx(&none, false)).collection_type,
            None
        );
    }

    #[test]
    fn user_dto_carries_the_whole_policy() {
        let u = user_dto(3, "joe", true, "srv");
        let v = serde_json::to_value(&u).unwrap();
        assert_eq!(v["Id"], ids::profile(3).to_string());
        assert_eq!(v["Policy"]["IsAdministrator"], true);
        assert_eq!(v["Policy"]["EnableVideoPlaybackTranscoding"], false);
        assert_eq!(v["Policy"]["EnableMediaPlayback"], true);
        assert!(v["Policy"].as_object().unwrap().len() >= 30);
        assert!(v["Configuration"].as_object().unwrap().len() >= 13);
        let si = session_info(
            &u,
            &AuthHeader {
                client: Some("Swiftfin".into()),
                device_id: Some("D".into()),
                ..Default::default()
            },
            "srv",
        );
        let v = serde_json::to_value(&si).unwrap();
        assert_eq!(v["Client"], "Swiftfin");
        assert!(v["PlayableMediaTypes"].is_array() && v["IsActive"].is_boolean());
        assert_eq!(v["Id"].as_str().unwrap().len(), 32);
    }

    #[test]
    fn art_resolution_fallbacks() {
        let m = json!({"poster": format!("/api/v1/art/{}", "a".repeat(40)), "thumb": "not-ours"});
        assert_eq!(
            resolve_art("movie", &m, None, ImageType::Primary),
            Some("a".repeat(40))
        );
        assert_eq!(
            resolve_art("movie", &m, None, ImageType::Thumb),
            None,
            "foreign urls are ignored"
        );
        assert_eq!(resolve_art("movie", &m, None, ImageType::Logo), None);
        assert_eq!(ImageType::parse("PRIMARY"), Some(ImageType::Primary));
        assert_eq!(ImageType::parse("nope"), None);
    }

    #[test]
    fn container_names() {
        let mut f = file();
        assert_eq!(container_of(&f), "mkv");
        f.path = "x/y.MP4".into();
        assert_eq!(container_of(&f), "mp4");
        f.path = "x/y.bin".into();
        f.container = Some("matroska,webm".into());
        assert_eq!(container_of(&f), "matroska");
    }

    #[test]
    fn query_result_clamps() {
        let r = query_result(vec![], -1, 5);
        assert_eq!((r.total_record_count, r.start_index), (0, 5));
    }
}
