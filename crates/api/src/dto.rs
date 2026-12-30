//! Wire types for the v1 client API. Field names and shapes follow `docs/api.md`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Movie,
    Show,
    Season,
    Episode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Badge {
    BingeReady,
    NewEpisode,
    NewSeries,
    Returning,
    Ended,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Art {
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub thumb: Option<String>,
    pub bg: String,
    pub ink: String,
    /// The part of the backdrop to keep in view when it is cropped to another shape (faces, else
    /// the busiest part), once the server has looked. Absent: centre it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_focus: Option<Focus>,
}

/// A point on a picture, `x` and `y` from 0 (left, top) to 1 (right, bottom).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Focus {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TitleCard {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub year: Option<i32>,
    pub badge: Option<Badge>,
    pub art: Art,
    pub meta: String,
    pub progress: Option<f64>,
    pub playable: bool,
    /// Season number, for season cards.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub number: Option<i32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeCredits {
    #[serde(default)]
    pub directors: Vec<String>,
    #[serde(default)]
    pub writers: Vec<String>,
    #[serde(default)]
    pub guest_stars: Vec<GuestStar>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GuestStar {
    pub name: String,
    #[serde(default)]
    pub character: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeCard {
    #[serde(flatten)]
    pub card: TitleCard,
    pub show_id: String,
    pub show_title: String,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub absolute_number: Option<i32>,
    pub code: String,
    pub duration_ms: Option<i64>,
    pub position_ms: Option<i64>,
    pub watched: bool,
    pub ready: bool,
    pub overview: Option<String>,
    /// The overview with its formatting (bold, lists, links) as safe blocks; only when it has
    /// any. Apps without support show `overview`, which is the plain rendering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview_rich: Option<Vec<tachyon_media::richtext::Block>>,
    /// TMDB's audience score for the episode, out of 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<f64>,
    /// Directors, writers and guest stars, from TMDB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<EpisodeCredits>,
    /// Said when this is what plays after an episode and something was skipped to get here:
    /// "Episode 5 isn't available, so it was skipped. Now on S1E6."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A row item: a plain card or an episode card (they serialise flat either way).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
#[allow(clippy::large_enum_variant)]
pub enum Card {
    Episode(Box<EpisodeCard>),
    Title(TitleCard),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hero {
    #[serde(flatten)]
    pub card: TitleCard,
    pub overview: Option<String>,
    pub label: String,
    pub next: Option<EpisodeCard>,
    /// Clear logo to show instead of the title text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub title: String,
    pub style: String,
    pub items: Vec<Card>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Home {
    pub hero: Option<Hero>,
    pub rows: Vec<Row>,
    /// Top 10 and Popular on the streaming services (`charts::Chart`), library or not; shown
    /// under Continue watching.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub charts: Vec<serde_json::Value>,
    /// Row id → the line under its title, the category it opens, card labels and titles to
    /// request (`categories::RowAbout`). Older apps ignore it.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub about: std::collections::HashMap<String, crate::categories::RowAbout>,
    /// "In the mood for something…": mood tiles, after the row named in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moods: Option<crate::categories::Moods>,
    /// "Watch in one weekend", shown big, after the row named in it (after the mood tiles).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<crate::categories::Band>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub count: i64,
    pub count_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleDetail {
    #[serde(flatten)]
    pub card: TitleCard,
    pub overview: Option<String>,
    /// The overview with its formatting (bold, lists, links) as safe blocks; only when it has
    /// any. Apps without support show `overview`, which is the plain rendering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview_rich: Option<Vec<tachyon_media::richtext::Block>>,
    pub genres: Vec<String>,
    pub runtime_ms: Option<i64>,
    pub first_aired: Option<String>,
    pub last_aired: Option<String>,
    pub season_count: Option<i64>,
    pub episode_count: Option<i64>,
    pub ready_count: Option<i64>,
    pub tags: Vec<String>,
    pub next: Option<EpisodeCard>,
    pub seasons: Vec<TitleCard>,
    /// On this profile's watchlist.
    #[serde(default)]
    pub in_watchlist: bool,
    /// Watched by this profile: a film or episode that is marked played, a show or season whose
    /// every episode is. (`progress` is empty once something is finished, so it can't say.)
    #[serde(default)]
    pub watched: bool,
    /// A favourite of this profile.
    #[serde(default)]
    pub favorite: bool,
    /// This profile's rating, 1..10 (half stars out of five).
    #[serde(default)]
    pub user_rating: Option<i32>,
    /// Community rating (TMDB), 0..10.
    #[serde(default)]
    pub rating: Option<f64>,
    /// Every available copy of a movie or episode, best first (empty for shows and seasons).
    /// Remote copies hidden by a local copy are not in here; see `more_versions`.
    #[serde(default)]
    pub versions: Vec<VersionDto>,
    /// Remote copies hidden because the title was copied to local storage (`hidden: true`), for a
    /// "More ways to watch" sheet, plus copies on friends' Plex servers (`friendServer`) when you have
    /// the title yourself. Empty (and left out) when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_versions: Vec<VersionDto>,
    /// Billed cast, linked to people pages (movies and shows).
    #[serde(default)]
    pub cast: Vec<crate::people::CreditDto>,
    /// Directors, writers and creators.
    #[serde(default)]
    pub crew: Vec<crate::people::CreditDto>,
    #[serde(default)]
    pub keywords: Vec<String>,
    /// YouTube trailers and teasers, best first.
    #[serde(default)]
    pub trailers: Vec<crate::people::TrailerDto>,
    /// IMDb / Rotten Tomatoes / Metacritic, when OMDb is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratings: Option<crate::people::RatingsDto>,
    /// The Tachyon collection a film belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<crate::people::CollectionLink>,
    /// Recommended and similar titles the library has.
    #[serde(default)]
    pub more_like_this: Vec<TitleCard>,
    /// Clear logo (fanart.tv, else TMDB), for the hero and title page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_art: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    /// Age rating per country (as TMDB lists them).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub certifications: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_title: Option<String>,
    /// The title in the configured metadata language, when it differs from the library name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub localized_title: Option<String>,
    /// Tagline, status, networks, studios, languages, countries and the IMDb / TMDB ids.
    #[serde(default)]
    pub facts: crate::people::TitleFacts,
}

/// One playable copy (file) of a title.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionDto {
    /// Pass as `fileId` to `POST /titles/{id}/play` to play this copy.
    pub file_id: String,
    /// "4K HDR10 · Remux · Atmos", with the edition in front when there is one.
    pub label: String,
    /// Director's Cut, Extended, IMAX, ... (from the release or folder name).
    pub edition: Option<String>,
    /// Release type: `remux`, `bluray`, `webdl`, `webrip`, `hdtv`, `dvd`, `cam`, ...
    pub source: Option<String>,
    /// Name of the Tachyon source (storage) that holds the file.
    pub storage: String,
    pub size: i64,
    /// Quality score, higher is better.
    pub score: i32,
    /// 2160 / 1080 / 720 / 576 / 480.
    pub resolution: Option<i32>,
    pub hdr: Option<String>,
    pub video_codec: Option<String>,
    pub audio_channels: Option<i32>,
    pub atmos: bool,
    pub bitrate_kbps: Option<i64>,
    /// What plays by default (no `fileId`, no capability profile).
    pub preferred: bool,
    /// A remote copy hidden from the normal list because a local copy exists. Only in
    /// `moreVersions`; pass its `fileId` to play it anyway.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Why it is hidden: `copied-locally`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// This is the local copy that hides a remote one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub copied_locally: bool,
    /// This copy is on a friend's Plex server; the server's name (shown in "More ways to watch").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friend_server: Option<String>,
    /// This copy looks cut short or incomplete (an interrupted copy, a file still uploading): far
    /// smaller than another copy of the same cut, or shorter than the title runs. It is listed
    /// after the others and never the default while a good copy exists. Absent when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub suspect: bool,
}

impl VersionDto {
    pub fn from_version(v: &tachyon_catalog::Version, preferred: bool) -> Self {
        Self {
            file_id: v.file_id.to_string(),
            label: v.label(),
            edition: v.edition.clone(),
            source: v.src.clone(),
            storage: v.source.clone(),
            size: v.size,
            score: v.score,
            resolution: v.tier,
            hdr: v.hdr.clone(),
            video_codec: v.vcodec.clone(),
            audio_channels: v.channels,
            atmos: v.atmos,
            bitrate_kbps: v.kbps,
            preferred,
            hidden: v.hidden(),
            reason: v
                .hidden()
                .then(|| tachyon_catalog::REASON_COPIED_LOCALLY.to_owned()),
            copied_locally: false,
            friend_server: v.on_friend.then(|| v.friend_server.clone()).flatten(),
            suspect: v.suspect,
        }
    }

    /// A title's versions split for the API: `(visible, hidden)`. The visible ones are what
    /// `versions` carries (best first, default flagged, local copies marked `copiedLocally`); the
    /// hidden remote copies go in `moreVersions`. `all` is every available version. With `tidy`,
    /// copies much like a better one go there too: same picture, about the same size.
    pub fn split(all: &[tachyon_catalog::Version], tidy: bool) -> (Vec<Self>, Vec<Self>) {
        // A friend's copy is another way to watch a title you have; when it is the only copy it is the version.
        let has_own = all.iter().any(|v| !v.hidden() && !v.on_friend);
        let spare: std::collections::HashSet<i64> = if tidy {
            let of = |id: i64| all.iter().find(|v| v.file_id == id);
            tachyon_catalog::redundant(all)
                .into_iter()
                // A smaller or plainer copy is a real choice (a slow connection, a screen
                // without HDR): only ones that look the same are spare
                .filter(|(a, b)| match (of(*a), of(*b)) {
                    (Some(a), Some(b)) => {
                        a.tier == b.tier && a.hdr == b.hdr && a.size >= b.size / 3 * 2
                    }
                    _ => false,
                })
                .map(|(id, _)| id)
                .collect()
        } else {
            Default::default()
        };
        let more = |v: &tachyon_catalog::Version| {
            v.hidden() || (v.on_friend && has_own) || spare.contains(&v.file_id)
        };
        let visible: Vec<&tachyon_catalog::Version> = all.iter().filter(|v| !more(v)).collect();
        let first = tachyon_catalog::pick(all, |_| true).map(|v| v.file_id);
        let local = |id: i64| all.iter().any(|h| h.shadowed_by == Some(id));
        let mut vis = Vec::new();
        for v in visible {
            let mut d = Self::from_version(v, Some(v.file_id) == first);
            d.copied_locally = local(v.file_id);
            vis.push(d);
        }
        let hid = all
            .iter()
            .filter(|v| more(v))
            .map(|v| Self::from_version(v, false))
            .collect();
        (vis, hid)
    }

    /// DTOs of a title's versions (best first), flagging the default pick.
    pub fn list(versions: &[tachyon_catalog::Version]) -> Vec<Self> {
        let first = tachyon_catalog::pick(versions, |_| true).map(|v| v.file_id);
        versions
            .iter()
            .map(|v| Self::from_version(v, Some(v.file_id) == first))
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub index: i32,
    #[serde(rename = "type")]
    pub kind: String,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub default: bool,
    /// Set for tracks Tachyon makes (`ai-dub`: dubbed audio, played from the HLS master playlist's
    /// audio group).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated: Option<String>,
    /// For generated tracks: `pending` or `ready`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    pub codec: String,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub bitrate_kbps: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaySession {
    pub id: String,
    pub title: Card,
    pub url: String,
    pub mime: String,
    pub container: String,
    pub start_ms: i64,
    pub duration_ms: Option<i64>,
    pub ready: bool,
    pub tracks: Vec<Track>,
    pub video: Option<VideoInfo>,
    pub source_label: String,
    /// The file being played (one of `versions`).
    #[serde(default)]
    pub file_id: String,
    /// All versions of the title, for a version picker (empty when there is only one).
    #[serde(default)]
    pub versions: Vec<VersionDto>,
    pub next: Option<EpisodeCard>,
    /// `direct`, `remux` or `transcode`: how `url` delivers the file.
    pub method: String,
    /// The HLS master playlist when `method` is not `direct` (same as `url` then).
    pub hls_url: Option<String>,
    /// Why the file is not played directly (empty for direct play).
    pub reasons: Vec<String>,
    /// The same in one plain sentence, for the player to show; absent when nothing is converted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Text subtitles (embedded and sidecar files) the client can load as WebVTT.
    pub subtitles: Vec<SubtitleDto>,
    /// Intro and credits positions, when detected (episodes; films: credits, and chapter-named intros).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markers: Option<Markers>,
    /// Scrub preview sheets, when generated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trickplay: Option<TrickplayManifest>,
    /// Loudness of the file and the gain (dB) that levels it to -20 LUFS, when measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness: Option<LoudnessDto>,
    /// Chapters of the file being played, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<ChapterDto>,
    /// Picture quality: what was asked for, what plays and the levels on offer. Absent when the
    /// file is sent as it is (no conversion is possible).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<QualityDto>,
}

/// The quality of a play session.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityDto {
    /// `auto`, `original`, `high`, `medium` or `low`.
    pub setting: String,
    /// What plays: `original`, `high`, `medium` or `low`.
    pub level: String,
    /// The server lowered it by advice (the player followed it).
    pub automatic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// A plain sentence to show when `automatic`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub options: Vec<QualityOptionDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityOptionDto {
    pub id: String,
    pub label: String,
}

impl From<&tachyon_playback::manager::QualityInfo> for QualityDto {
    fn from(q: &tachyon_playback::manager::QualityInfo) -> Self {
        QualityDto {
            setting: q.setting.clone(),
            level: q.level.id().into(),
            automatic: q.automatic,
            reason: q.reason.clone(),
            message: q.message.clone(),
            options: q
                .options
                .iter()
                .map(|o| QualityOptionDto {
                    id: o.id.into(),
                    label: o.label.into(),
                })
                .collect(),
        }
    }
}

/// Where the intro and the credits are. Any may be missing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Markers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro_start_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro_end_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits_start_ms: Option<i64>,
}

impl Markers {
    /// Without a credits position that can't be right for something `duration_ms` long (see
    /// `tachyon_analysis::markers::earliest_credits_ms`), so markers stored by an older
    /// detection are fixed when served. `None` when nothing is left. Unknown length: unchanged.
    pub fn sane_for(mut self, duration_ms: Option<i64>) -> Option<Markers> {
        if let (Some(d), Some(c)) = (duration_ms, self.credits_start_ms) {
            if !tachyon_analysis::markers::credits_start_plausible(d, c) {
                self.credits_start_ms = None;
            }
        }
        let intro = self.intro_start_ms.is_some() && self.intro_end_ms.is_some();
        (intro || self.credits_start_ms.is_some()).then_some(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessDto {
    pub integrated_lufs: f64,
    pub true_peak_db: f64,
    /// Gain to apply for -20 LUFS, limited so the peak stays under -1 dBTP.
    pub gain_db: f64,
}

impl LoudnessDto {
    /// The measured loudness and peak of a file, `applied_db` louder than measured (what the server
    /// adds while converting its audio), with the gain a player still needs to reach -20 LUFS.
    pub fn after_gain(integrated_lufs: f64, true_peak_db: f64, applied_db: f64) -> Self {
        let i = integrated_lufs + applied_db;
        let p = true_peak_db + applied_db;
        Self {
            integrated_lufs: (i * 10.0).round() / 10.0,
            true_peak_db: (p * 10.0).round() / 10.0,
            gain_db: tachyon_analysis::loudness::gain_db(
                tachyon_analysis::loudness::Loudness {
                    integrated_lufs: i,
                    true_peak_db: p,
                },
                -20.0,
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterDto {
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: Option<String>,
}

/// Intro and credits markers from chapter names ("Opening", "Intro", "OP"; "Credits", "Ending",
/// "ED"), for files the fingerprinting hasn't covered.
pub fn markers_from_chapters(chapters: &[ChapterDto]) -> Option<Markers> {
    let norm = |c: &ChapterDto| c.title.as_deref().unwrap_or("").trim().to_ascii_lowercase();
    let is_intro = |t: &str| {
        let t = t.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ');
        matches!(
            t,
            "intro"
                | "opening"
                | "op"
                | "opening credits"
                | "opening song"
                | "title sequence"
                | "theme song"
                | "main titles"
        )
    };
    let is_credits = |t: &str| {
        let t = t.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ');
        matches!(
            t,
            "credits"
                | "ending"
                | "ed"
                | "end credits"
                | "ending credits"
                | "closing credits"
                | "ending song"
                | "outro"
        )
    };
    let intro = chapters
        .iter()
        .find(|c| is_intro(&norm(c)) && c.end_ms - c.start_ms <= 240_000);
    let credits = chapters.iter().rev().find(|c| is_credits(&norm(c)));
    if intro.is_none() && credits.is_none() {
        return None;
    }
    Some(Markers {
        intro_start_ms: intro.map(|c| c.start_ms),
        intro_end_ms: intro.map(|c| c.end_ms),
        credits_start_ms: credits.map(|c| c.start_ms),
    })
}

/// What was detected by listening and looking, filled in where it has nothing by what the file's
/// chapters say: the intro is taken as a pair (both ends from one place), the credits alone.
pub fn merge_markers(found: Option<Markers>, from_chapters: Option<Markers>) -> Option<Markers> {
    let (Some(f), Some(c)) = (found, from_chapters) else {
        return found.or(from_chapters);
    };
    let (intro_start_ms, intro_end_ms) = if f.intro_start_ms.is_some() && f.intro_end_ms.is_some() {
        (f.intro_start_ms, f.intro_end_ms)
    } else {
        (c.intro_start_ms, c.intro_end_ms)
    };
    Some(Markers {
        intro_start_ms,
        intro_end_ms,
        credits_start_ms: f.credits_start_ms.or(c.credits_start_ms),
    })
}

/// Scrub previews: `thumbCount` thumbnails of `tileWidth` x `tileHeight`, one every
/// `intervalMs`, packed row by row into `columns` x `rows` JPEG sheets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrickplayManifest {
    pub interval_ms: i32,
    pub tile_width: i32,
    pub tile_height: i32,
    pub columns: i32,
    pub rows: i32,
    pub thumb_count: i32,
    pub sheet_count: i32,
    /// `/api/v1/titles/{id}/trickplay/{n}.jpg` with `{n}` for the sheet index (from 0); needs the token.
    pub sheet_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleDto {
    /// Embedded tracks keep their stream index; sidecar files are numbered from 1000.
    pub index: i32,
    pub language: Option<String>,
    pub title: Option<String>,
    pub codec: String,
    /// WebVTT: `/api/v1/subtitles/{session}/{index}.vtt`.
    pub url: String,
    pub external: bool,
    pub forced: bool,
    pub default: bool,
    /// `ai-transcription` or `ai-translation` for tracks the server generates with the
    /// configured LLM / speech-to-text; absent for real subtitle files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated: Option<String>,
    /// For generated tracks: `pending` (made when first loaded) or `ready` (cached).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    pub name: String,
    pub online: bool,
    pub latency_ms: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub version: String,
    pub indexed_files: Option<u64>,
    pub total_files: i64,
    pub indexed_bytes: Option<u64>,
    pub total_bytes: i64,
    pub sources: Vec<SourceStatus>,
    pub median_start_ms: Option<u64>,
    /// Titles the metadata worker has enriched, of `metadata_total` (absent when it does not run).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_done: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_total: Option<u64>,
    /// The Chromecast receiver senders should launch: the Tachyon receiver's app ID when the
    /// admin registered one, else absent (Google's Default Media Receiver).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cast_app_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    pub id: String,
    pub name: String,
    pub admin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileDto {
    pub id: String,
    pub name: String,
    /// Switching to this profile needs its PIN (`POST /auth/profile`).
    #[serde(default)]
    pub has_pin: bool,
    /// Content-rating limit of the profile, e.g. "PG" or "TV-14".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rating: Option<String>,
    /// The account's apps open in this profile without asking who's watching.
    #[serde(default)]
    pub is_default: bool,
    /// The profile's colour (`#RRGGBB`): the one it picked, or one derived from its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// An emoji instead of the first letter, when the profile picked one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResponse {
    pub token: String,
    pub user: UserDto,
    pub profiles: Vec<ProfileDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Credentials {
    pub username: String,
    pub password: String,
    /// The authenticator (or recovery) code, for accounts with two-factor sign-in.
    #[serde(default)]
    pub code: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub position_ms: i64,
    #[serde(default)]
    pub paused: bool,
}

/// `POST /sessions/:id/quality`: what the player has seen of its own stalls, as running totals
/// since it began playing this session.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QualityReport {
    pub stalls: u32,
    pub buffering_ms: u64,
    /// The player's own estimate of its line, kbit/s (omitted when it has none).
    pub bandwidth_kbps: Option<u64>,
    /// How much picture it has buffered ahead of the playhead, ms.
    pub buffer_ahead_ms: Option<u64>,
}

#[cfg(test)]
mod chapter_tests {
    use super::*;

    #[test]
    fn loudness_after_the_server_turned_the_audio_up_asks_for_no_more() {
        // measured -27 LUFS, peak -9 dBTP: a player could turn it up 7 dB; the server already did 6
        let before = LoudnessDto::after_gain(-27.0, -9.0, 0.0);
        assert_eq!(before.gain_db, 7.0);
        let after = LoudnessDto::after_gain(-27.0, -9.0, 6.0);
        assert_eq!((after.integrated_lufs, after.true_peak_db), (-21.0, -3.0));
        assert_eq!(after.gain_db, 1.0, "only what is left to the target");
        // a loud file is still turned down by the player
        assert_eq!(LoudnessDto::after_gain(-14.0, -1.0, 0.0).gain_db, -6.0);
    }

    fn ch(s: i64, e: i64, t: &str) -> ChapterDto {
        ChapterDto {
            start_ms: s,
            end_ms: e,
            title: Some(t.into()),
        }
    }

    #[test]
    fn chapters_fill_what_detection_left_out() {
        let det = Markers {
            intro_start_ms: Some(1),
            intro_end_ms: Some(2),
            credits_start_ms: None,
        };
        let chap = Markers {
            intro_start_ms: Some(10),
            intro_end_ms: Some(20),
            credits_start_ms: Some(900),
        };
        assert_eq!(
            merge_markers(Some(det), Some(chap)),
            Some(Markers {
                intro_start_ms: Some(1),
                intro_end_ms: Some(2),
                credits_start_ms: Some(900)
            })
        );
        assert_eq!(merge_markers(None, Some(chap)), Some(chap));
        assert_eq!(merge_markers(Some(det), None), Some(det));
        assert_eq!(merge_markers(None, None), None);
    }

    #[test]
    fn implausible_credits_are_dropped_when_served() {
        let m = Markers {
            intro_start_ms: Some(9_024),
            intro_end_ms: Some(35_584),
            credits_start_ms: Some(941_232),
        };
        let fixed = m.sane_for(Some(1_338_048)).unwrap();
        assert_eq!(fixed.credits_start_ms, None);
        assert_eq!(fixed.intro_end_ms, Some(35_584));
        // credits only: nothing is left
        let only = Markers {
            credits_start_ms: Some(941_232),
            ..Default::default()
        };
        assert_eq!(only.sane_for(Some(1_338_048)), None);
        // a good one, and an unknown length, stay
        let good = Markers {
            credits_start_ms: Some(1_290_000),
            ..Default::default()
        };
        assert_eq!(good.sane_for(Some(1_338_048)), Some(good));
        assert_eq!(only.sane_for(None), Some(only));
    }

    #[test]
    fn markers_come_from_chapter_names() {
        let c = vec![
            ch(0, 60_000, "Prologue"),
            ch(60_000, 150_000, "Opening"),
            ch(150_000, 1_200_000, "Part A"),
            ch(1_200_000, 1_290_000, "Ending"),
            ch(1_290_000, 1_300_000, "Preview"),
        ];
        assert_eq!(
            markers_from_chapters(&c),
            Some(Markers {
                intro_start_ms: Some(60_000),
                intro_end_ms: Some(150_000),
                credits_start_ms: Some(1_200_000)
            })
        );
        assert_eq!(
            markers_from_chapters(&[
                ch(0, 600_000, "Chapter 1"),
                ch(600_000, 1_200_000, "Chapter 2")
            ]),
            None
        );
        // an "intro" that runs for ten minutes is a story chapter, not a title sequence
        assert_eq!(markers_from_chapters(&[ch(0, 600_000, "Intro")]), None);
        assert_eq!(
            markers_from_chapters(&[ch(0, 90_000, "OP"), ch(90_000, 100_000, "Credits 2")])
                .unwrap()
                .credits_start_ms,
            Some(90_000)
        );
    }
}
