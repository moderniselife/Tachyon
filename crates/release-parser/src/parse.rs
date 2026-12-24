use crate::model::{Audio, AudioCodec, Hdr, Kind, Release, Source, VideoCodec};
use crate::normalize::normalize_title;
use crate::patterns::*;
use crate::tidy::tidy;

const VIDEO_EXTS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "ts", "m2ts", "mts", "wmv", "mov", "webm", "flv", "mpg", "mpeg",
    "ogm", "ogv", "vob", "iso", "divx", "3gp", "rmvb", "srt", "ass", "ssa", "sub", "idx", "vtt",
    "nfo",
];

const GENERIC_FOLDERS: &[&str] = &[
    "tv",
    "tvs",
    "tv shows",
    "tvshows",
    "tv series",
    "shows",
    "show",
    "series",
    "movies",
    "movie",
    "films",
    "film",
    "anime",
    "misc",
    "media",
    "video",
    "videos",
    "downloads",
    "download",
    "complete",
    "completed",
    "incoming",
    "new",
    "library",
    "torrents",
    "sorted",
    "unsorted",
    "cartoons",
    "documentaries",
    "documentary",
    "remux",
    "4k",
    "uhd",
    "hd",
    "sd",
    "1080p",
    "720p",
    "480p",
    "2160p",
    "web",
    "webdl",
    "bluray",
    "data",
    "files",
    "stuff",
    "other",
    "kids",
    "animation",
    "animated",
    "mnt",
    "storage",
    "debrid",
    "webdav",
    "disk",
    "disc",
];

const EXTRA_FOLDERS: &[&str] = &[
    "sample",
    "samples",
    "extras",
    "extra",
    "featurettes",
    "featurette",
    "trailers",
    "trailer",
    "behind the scenes",
    "deleted scenes",
    "interviews",
    "bonus",
    "special features",
    "shorts",
    "scenes",
    "bonus features",
    "making of",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Seg {
    File,
    Folder,
}

#[derive(Default)]
struct Info {
    title: String,
    episode_title: Option<String>,
    year: Option<u16>,
    season: Option<u32>,
    multi_season: bool,
    episodes: Vec<u32>,
    absolute: Option<u32>,
    special: bool,
    air_date: Option<(u16, u8, u8)>,
    resolution: Option<u16>,
    source: Option<Source>,
    service: Option<String>,
    video_codec: Option<VideoCodec>,
    hdr: Vec<Hdr>,
    bit_depth: Option<u8>,
    audio: Option<Audio>,
    languages: Vec<String>,
    dual_audio: bool,
    dubbed: bool,
    subbed: bool,
    multi_sub: bool,
    group: Option<String>,
    crc: Option<String>,
    proper: bool,
    repack: bool,
    version: Option<u8>,
    edition: Option<String>,
    /// The episode marker came after technical tags, so the leading text is
    /// an episode title rather than a show title.
    marker_after_tech: bool,
    has_episode_marker: bool,
    extra_sample: bool,
    extra_tail: bool,
    extra_folder: bool,
    has_tech: bool,
}

/// Parse a path relative to its source into a [`Release`].
///
/// Never panics; unrecognisable input yields a mostly empty `Release`.
/// Whether a file's title is a tool's name for it rather than the work's: a hash, a bare
/// number, or the folder's title squashed into one lower-case slug with the group's name.
fn obscure_name(file: &str, folder: &str) -> bool {
    let t = file.trim();
    let lower = t.to_lowercase();
    if t.is_empty()
        || t.contains(' ')
        || ["sample", "trailer", "extra", "featurette"]
            .iter()
            .any(|w| lower.contains(w))
    {
        return false;
    }
    let alnum: String = t.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let digits = alnum.chars().filter(char::is_ascii_digit).count();
    // a hash: long, hex, with digits and letters mixed
    if alnum.len() >= 16
        && digits > 0
        && digits < alnum.len()
        && alnum.chars().all(|c| c.is_ascii_hexdigit())
    {
        return true;
    }
    // a bare number ("00000", "1") when the folder has words
    if !alnum.is_empty() && digits == alnum.len() && folder.chars().any(char::is_alphabetic) {
        return true;
    }
    // a slug holding the folder's title with its spaces taken out: "playdead" in "watchable-playdead2025-1080"
    let squash = |x: &str| {
        x.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let (f, d) = (squash(t), squash(folder));
    d.len() >= 4 && f.len() > d.len() && f.contains(&d) && (t.contains('-') || t.contains('_'))
}

pub fn parse(path: &str) -> Release {
    let mut r = parse_name(path);
    // "09.F1.2025.R13.Belgian.Grand.Prix.Race.mkv" is that race, not the film "F1" from 2025
    if let Some(c) = RE_GRAND_PRIX.captures(path) {
        let words = |i: usize| {
            c.get(i)
                .map_or("", |m| m.as_str())
                .split(['.', '_', ' '])
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        r.kind = Kind::Movie;
        r.title = format!("{} {} {}", words(1), words(2), words(3));
        r.year = words(2).parse().ok();
        r.season = None;
        r.episodes = Vec::new();
    }
    r
}

fn parse_name(path: &str) -> Release {
    let norm = path.replace('\\', "/");
    // Some debrid services keep a torrent's name percent-encoded ("Scrubs%20S01E02%20My%20Mentor"):
    // read those names as the words they encode.
    let decoded: Vec<String> = norm.split('/').map(decode_percent_name).collect();
    let segs: Vec<&str> = decoded
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    let Some((file, folders)) = segs.split_last() else {
        return Release::default();
    };
    if let Some(r) = disc_structure(&segs) {
        return r;
    }
    let (stem, extension) = split_ext(file);
    let f = analyze(stem, Seg::File);
    let ds: Vec<Info> = folders
        .iter()
        .rev()
        .map(|d| analyze(d, Seg::Folder))
        .collect();

    let mut season = f.season;
    if season.is_none() && !f.multi_season {
        for d in &ds {
            if d.multi_season {
                break;
            }
            if d.season.is_some() {
                season = d.season;
                break;
            }
        }
    }
    let inherited_season = f.season.is_none() && season.is_some();

    let folder_title = ds
        .iter()
        .find(|d| !d.title.is_empty())
        .map(|d| d.title.clone());
    // Same title in the folder and the file: prefer the (usually nicer) folder spelling.
    let same_title = folder_title
        .as_deref()
        .is_some_and(|ft| normalize_title(ft) == normalize_title(&f.title));
    // A bare file name inside "Show/Season N/" is an episode title.
    let bare_episode_name =
        inherited_season && !f.has_episode_marker && !f.title.is_empty() && folder_title.is_some();
    // A file named by a tool rather than a person ("1dd5bd8e33944e4ba2c273aafd4cb12b.mkv",
    // "00000.m2ts", "watchable-playdead2025-1080.mkv") in a properly named folder: the folder.
    let obscure_file = !f.has_episode_marker
        && folder_title
            .as_deref()
            .is_some_and(|ft| obscure_name(&f.title, ft));
    let use_folder_title = f.title.is_empty()
        || obscure_file
        || same_title
        || bare_episode_name
        || (f.marker_after_tech && folder_title.is_some());
    let mut episodes = f.episodes.clone();
    let mut leading_ep_title: Option<String> = None;
    if bare_episode_name {
        if let Some(c) = RE_LEADING_EP.captures(&f.title) {
            if let Some(n) = num(&c, 1) {
                episodes = vec![n];
                leading_ep_title = Some(c[2].trim().to_string());
            }
        }
    }
    let (title, episode_title) = if use_folder_title {
        let ep = if leading_ep_title.is_some() {
            leading_ep_title
        } else if (f.marker_after_tech || bare_episode_name) && !same_title && !f.title.is_empty() {
            Some(f.title.clone())
        } else {
            f.episode_title.clone()
        };
        (folder_title.unwrap_or_default(), ep)
    } else {
        (f.title.clone(), f.episode_title.clone())
    };

    let mut year = f.year.or_else(|| ds.iter().find_map(|d| d.year));
    let (mut title, mut episode_title) = (title, episode_title);

    // An episode under a more specific show folder: "The Office (US)/…/The.Office.Extended.Cut.S01E01"
    // is The Office (US), not a second "The Office". The outermost such folder is the show's own.
    if (f.has_episode_marker || season.is_some()) && !title.is_empty() {
        let key = normalize_title(&title);
        if let Some(d) = ds.iter().rev().find(|d| {
            !d.title.is_empty()
                && d.season.is_none()
                && normalize_title(&d.title).starts_with(&format!("{key} "))
        }) {
            title = d.title.clone();
            if d.year.is_some() {
                year = d.year;
            }
        }
    }

    // An episode whose file name leads with something other than the show, in a "<Show> Sxx" folder
    // for the same season: "pokemon S00/Movie 14 (White) - Victini And Zekrom S00E29" is Pokémon's
    // special 29 called "Movie 14 (White)…", not a show called "Movie 14".
    if f.has_episode_marker && f.season.is_some() {
        if let Some(d) = ds.first().filter(|d| {
            !d.title.is_empty() && d.season == f.season && d.episodes.is_empty() && !d.multi_season
        }) {
            let (dn, fname) = (normalize_title(&d.title), normalize_title(&f.title));
            // Only when the file's leading words aren't the show at all (not the same name, nor a
            // longer or shorter spelling of it, which the rules above already settle).
            if !fname.is_empty() && !fname.starts_with(&dn) && !dn.starts_with(&fname) {
                if episode_title.is_none() && !f.title.is_empty() {
                    episode_title = Some(f.title.clone());
                }
                title = d.title.clone();
                if d.year.is_some() {
                    year = d.year;
                }
            }
        }
    }

    // A film in a Plex-style "Title (Year)" folder: the folder is the curated name, the file name
    // is whatever the release group called it ("090.Full.Metal.Jacket…", "00003.m2ts",
    // "A.vif.2015.Burnt…" for Burnt). Trust the folder unless the file is clearly an episode.
    if season.is_none()
        && !f.has_episode_marker
        && f.absolute.is_none()
        && f.air_date.is_none()
        && !f.special
    {
        if let Some(c) = folders.last().and_then(|d| RE_PLEX_MOVIE_DIR.captures(d)) {
            let name = c[1].trim();
            if !name.is_empty()
                && ds
                    .first()
                    .is_some_and(|d| !d.multi_season && d.season.is_none())
            {
                title = name.to_string();
                year = c[2].parse().ok();
                episode_title = None;
            }
        }
    }

    macro_rules! pick {
        ($field:ident) => {
            f.$field
                .clone()
                .or_else(|| ds.iter().find_map(|d| d.$field.clone()))
        };
    }
    let hdr = if f.hdr.is_empty() {
        ds.iter()
            .find(|d| !d.hdr.is_empty())
            .map(|d| d.hdr.clone())
            .unwrap_or_default()
    } else {
        f.hdr.clone()
    };
    let languages = if f.languages.is_empty() {
        ds.iter()
            .find(|d| !d.languages.is_empty())
            .map(|d| d.languages.clone())
            .unwrap_or_default()
    } else {
        f.languages.clone()
    };

    let mut r = Release {
        title,
        year,
        season,
        episodes,
        absolute_episode: f.absolute,
        special: f.special || season == Some(0),
        air_date: f.air_date,
        episode_title,
        resolution: pick!(resolution),
        source: pick!(source),
        service: pick!(service),
        video_codec: pick!(video_codec),
        hdr,
        bit_depth: pick!(bit_depth),
        audio: pick!(audio),
        languages,
        dual_audio: f.dual_audio || ds.iter().any(|d| d.dual_audio),
        dubbed: f.dubbed || ds.iter().any(|d| d.dubbed),
        subbed: f.subbed || ds.iter().any(|d| d.subbed),
        multi_sub: f.multi_sub || ds.iter().any(|d| d.multi_sub),
        group: pick!(group),
        crc: f.crc.clone(),
        proper: f.proper || ds.iter().any(|d| d.proper),
        repack: f.repack || ds.iter().any(|d| d.repack),
        version: f.version,
        edition: pick!(edition),
        extension,
        ..Release::default()
    };

    // Markers the title still carries ("Oshin 068", "#064", "SP01", "Week 13") and the junk around it.
    let t = tidy(&r.title);
    if !t.title.is_empty() {
        r.title = t.title;
        r.year = r.year.or(t.year);
        r.edition = r.edition.or(t.edition);
        if r.season.is_none() && f.season.is_none() {
            r.season = t.season;
        }
        if r.episodes.is_empty() {
            r.episodes = t.episodes;
        }
        r.absolute_episode = r.absolute_episode.or(t.absolute);
        r.special = r.special || t.special;
        r.air_date = r.air_date.or(t.air_date);
        r.episode_title = r.episode_title.or(t.episode_title);
        r.special = r.special || r.season == Some(0);
    }

    let is_episode = r.season.is_some()
        || !r.episodes.is_empty()
        || r.absolute_episode.is_some()
        || r.air_date.is_some()
        || r.special;
    // A file with no episode marker inside a multi-season pack ("24 (2001) S01-S09/06 - Prop
    // Department.mkv") is the pack's bonus material, not a film of the show's name.
    // The same for a release folder named after one of its episodes ("Scrubs S01E02 My Mentor/…"
    // holding the whole season plus "Outtakes Reel.mkv").
    let in_tv_pack = ds.iter().any(|d| d.multi_season || !d.episodes.is_empty());
    let bonus_in_pack = in_tv_pack
        && !f.has_episode_marker
        && f.season.is_none()
        && f.absolute.is_none()
        && f.air_date.is_none()
        && !f.special
        && f.episodes.is_empty();
    let extra = f.extra_sample
        || (f.extra_tail && !f.has_episode_marker)
        || ds.iter().any(|d| d.extra_folder)
        || bonus_in_pack;
    r.kind = if extra {
        Kind::Extra
    } else if is_episode {
        Kind::Episode
    } else if !r.title.is_empty() && (r.extension.is_some() || r.year.is_some() || f.has_tech) {
        Kind::Movie
    } else {
        Kind::Unknown
    };
    r
}

/// DVD and Blu-ray folder structures: the folder above `VIDEO_TS` / `BDMV` is the film, only the
/// first part of each title set (`VTS_xx_1.VOB`) and the `BDMV/STREAM` files are the film itself,
/// menus and the rest of a title set's chunks are extras.
fn disc_structure(segs: &[&str]) -> Option<Release> {
    let file = segs.last()?;
    let is_vts = |f: &str| {
        let low = f.to_ascii_lowercase();
        low.starts_with("vts_") && low.ends_with(".vob") || low == "video_ts.vob"
    };
    let (at, is_dvd, main) = if let Some(at) = segs.iter().position(|s| {
        s.eq_ignore_ascii_case("VIDEO_TS")
            || s.eq_ignore_ascii_case("BDMV")
            || s.eq_ignore_ascii_case("AUDIO_TS")
    }) {
        if at + 1 >= segs.len() {
            return None;
        }
        let is_dvd = !segs[at].eq_ignore_ascii_case("BDMV");
        let main = if is_dvd {
            let low = file.to_ascii_lowercase();
            low.strip_prefix("vts_")
                .and_then(|r| r.split_once('_'))
                .is_some_and(|(n, rest)| n.len() == 2 && rest.starts_with("1."))
        } else {
            segs.get(at + 1)
                .is_some_and(|s| s.eq_ignore_ascii_case("STREAM"))
        };
        (at, is_dvd, main)
    } else if segs.len() >= 2
        && segs[segs.len() - 2].eq_ignore_ascii_case("STREAM")
        && split_ext(file).1.is_some()
    {
        // A Blu-ray whose BDMV folder was dropped: "Film (2006)/STREAM/00000.m2ts".
        (segs.len() - 2, false, true)
    } else if segs.len() >= 2 && is_vts(file) {
        // A DVD whose VIDEO_TS folder was dropped: "Film (2006)/VTS_01_1.VOB".
        let low = file.to_ascii_lowercase();
        let main = low
            .strip_prefix("vts_")
            .and_then(|r| r.split_once('_'))
            .is_some_and(|(n, rest)| n.len() == 2 && rest.starts_with("1."));
        (segs.len() - 1, true, main)
    } else {
        return None;
    };
    let (_, extension) = split_ext(file);
    let above: Vec<&str> = segs[..at]
        .iter()
        .copied()
        .rev()
        .skip_while(|s| {
            let l = s.to_ascii_lowercase();
            l.starts_with("disc")
                || l.starts_with("disk")
                || l.starts_with("dvd")
                || l.starts_with("bluray")
                || l.starts_with("blu-ray")
        })
        .collect();
    let mut r = if above.is_empty() {
        Release::default()
    } else {
        let mut chain: Vec<&str> = above.iter().rev().copied().collect();
        let last = format!("{}.mkv", chain.pop()?);
        chain.push(&last);
        parse(&chain.join("/"))
    };
    r.extension = extension;
    r.source = r.source.or(if is_dvd {
        Some(Source::Dvd)
    } else {
        Some(Source::BluRay)
    });
    r.kind = match r.kind {
        Kind::Movie | Kind::Unknown if main && !r.title.is_empty() => Kind::Movie,
        Kind::Episode if main => Kind::Episode,
        _ => Kind::Extra,
    };
    Some(r)
}

fn split_ext(name: &str) -> (&str, Option<String>) {
    if let Some(i) = name.rfind('.') {
        let ext = &name[i + 1..];
        if ext.len() <= 5 && VIDEO_EXTS.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
            return (&name[..i], Some(ext.to_ascii_lowercase()));
        }
    }
    (name, None)
}

// ---------------------------------------------------------------------------

#[derive(Default)]
struct Markers {
    start: Option<usize>,
    end: usize,
}

impl Markers {
    fn add(&mut self, a: usize, b: usize) {
        self.start = Some(self.start.map_or(a, |s| s.min(a)));
        self.end = self.end.max(b);
    }
}

fn analyze(seg: &str, kind: Seg) -> Info {
    let mut info = Info::default();
    let mut s = seg.trim();

    if kind == Seg::Folder {
        let low = s.to_lowercase();
        if matches!(low.as_str(), "specials" | "special") {
            info.season = Some(0);
            info.special = true;
            return info;
        }
        if EXTRA_FOLDERS.contains(&low.as_str()) {
            info.extra_folder = true;
            return info;
        }
    }
    let generic = kind == Seg::Folder && GENERIC_FOLDERS.contains(&s.to_lowercase().as_str());

    // A release site's address in front ("www.1TamilMV.de - "): not part of the name.
    if let Some(m) = RE_LEAD_SITE.find(s) {
        s = &s[m.end()..];
    }

    // Leading [Group].
    let mut group: Option<String> = None;
    if let Some(c) = RE_LEAD_GROUP.captures(s) {
        let inner = c[1].trim();
        let end = c.get(0).map_or(0, |m| m.end());
        if !inner.is_empty() && !inner.bytes().all(|b| b.is_ascii_digit()) && !is_tech_only(inner) {
            if !is_site(inner) && !is_crc(inner) {
                group = Some(inner.to_string());
            }
            s = &s[end..];
        }
    }
    let had_group_bracket = group.is_some();

    // ----- episode markers -----
    let mut markers = Markers::default();
    let mut sxe_like = false;

    // Air dates.
    let mut air_span: Option<(usize, usize)> = None;
    for c in tokens(&RE_AIR_YMD, s) {
        let (y, m, d) = (
            num(&c, 1).unwrap_or(0),
            num(&c, 2).unwrap_or(0),
            num(&c, 3).unwrap_or(0),
        );
        if (1..=12).contains(&m) && (1..=31).contains(&d) {
            let w = c.get(0).expect("group 0");
            info.air_date = Some((y as u16, m as u8, d as u8));
            air_span = Some((w.start(), w.end()));
            break;
        }
    }
    if info.air_date.is_none() {
        for c in tokens(&RE_AIR_DMY, s) {
            let (a, b, y) = (
                num(&c, 1).unwrap_or(0),
                num(&c, 2).unwrap_or(0),
                num(&c, 3).unwrap_or(0),
            );
            let (d, m) = if a > 12 {
                (a, b)
            } else if b > 12 {
                (b, a)
            } else {
                (a, b)
            };
            if (1..=12).contains(&m) && (1..=31).contains(&d) {
                let w = c.get(0).expect("group 0");
                info.air_date = Some((y as u16, m as u8, d as u8));
                air_span = Some((w.start(), w.end()));
                break;
            }
        }
    }
    if let Some((a, b)) = air_span {
        markers.add(a, b);
    }

    // SxxExx
    if info.air_date.is_none() {
        for c in RE_SXE.captures_iter(s) {
            let m = c.get(0).expect("group 0");
            if !start_ok(s, m.start()) || s.as_bytes().get(m.end()).is_some_and(u8::is_ascii_digit)
            {
                continue;
            }
            let (Some(season), Some(ep)) = (num(&c, 1), num(&c, 2)) else {
                continue;
            };
            let (eps, used) = continuation(&s[m.end()..], ep);
            info.season = Some(season);
            info.episodes = eps;
            markers.add(m.start(), m.end() + used);
            sxe_like = true;
            break;
        }
    }
    // 1x02
    if info.air_date.is_none() && !sxe_like {
        for c in RE_NXM.captures_iter(s) {
            let m = c.get(0).expect("group 0");
            if !bounded(s, m.start(), m.end()) {
                continue;
            }
            let (Some(season), Some(ep)) = (num(&c, 1), num(&c, 2)) else {
                continue;
            };
            if ep == 264 || ep == 265 {
                continue;
            }
            let (eps, used) = continuation(&s[m.end()..], ep);
            info.season = Some(season);
            info.episodes = eps;
            markers.add(m.start(), m.end() + used);
            sxe_like = true;
            break;
        }
    }
    // Season-only and episode-only markers.
    if info.air_date.is_none() && !sxe_like {
        for c in tokens(&RE_SEASON, s) {
            let m = c.get(0).expect("group 0");
            let Some(n) = num(&c, 1) else { continue };
            if RE_SEASON_RANGE.is_match(&s[m.end()..]) {
                info.multi_season = true;
            } else {
                info.season = Some(n);
            }
            markers.add(m.start(), m.end());
            break;
        }
        for c in RE_EP.captures_iter(s) {
            let m = c.get(0).expect("group 0");
            if !start_ok(s, m.start()) {
                continue;
            }
            let rest = &s[m.end()..];
            let end_good = match rest.as_bytes().first() {
                None => true,
                Some(b) if !b.is_ascii_alphanumeric() => true,
                Some(b'v' | b'V') => {
                    rest.as_bytes().get(1).is_some_and(u8::is_ascii_digit) && end_ok(rest, 2)
                }
                _ => false,
            };
            if !end_good {
                continue;
            }
            let Some(ep) = num(&c, 1) else { continue };
            let (eps, used) = continuation(rest, ep);
            info.episodes = eps;
            markers.add(m.start(), m.end() + used);
            sxe_like = true;
            break;
        }
    }

    // Absolute numbering (anime).
    if info.episodes.is_empty() && info.air_date.is_none() {
        let mut found = abs_marker(&RE_ABS, s, true);
        if found.is_none() && had_group_bracket {
            found = abs_marker(&RE_ABS2, s, false);
        }
        if let Some((n, a, b)) = found {
            info.absolute = Some(n);
            markers.add(a, b);
        }
    }

    // OVA / OAD / ONA
    if let Some(c) = tokens(&RE_OVA, s).next() {
        let m = c.get(0).expect("group 0");
        info.special = true;
        if info.episodes.is_empty() {
            if let Some(n) = num(&c, 2) {
                info.episodes = vec![n];
                if info.season.is_none() {
                    info.season = Some(0);
                }
            }
        }
        markers.add(m.start(), m.end());
    }
    info.has_episode_marker = !info.episodes.is_empty()
        || info.absolute.is_some()
        || info.air_date.is_some()
        || info.season.is_some()
        || info.multi_season;

    if let Some(c) = tokens(&RE_VER, s).next() {
        info.version = num(&c, 1).and_then(|v| u8::try_from(v).ok());
    }

    // ----- strong technical tokens -----
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut strong_starts: Vec<usize> = Vec::new(); // title boundaries (non-year)

    if let Some(c) = tokens(&RE_RES, s).next() {
        let m = c.get(0).expect("group 0");
        info.resolution = Some(match m.as_str().to_ascii_lowercase().as_str() {
            "4k" | "uhd" | "2160p" => 2160,
            "1080p" | "1080i" => 1080,
            "720p" => 720,
            "576p" | "576i" => 576,
            _ => 480,
        });
        spans.push((m.start(), m.end()));
        strong_starts.push(m.start());
    }
    if info.resolution.is_none() {
        for c in tokens(&RE_DIM, s) {
            let (w, h) = (num(&c, 1).unwrap_or(0), num(&c, 2).unwrap_or(0));
            let res = match (w, h) {
                (_, 2160) => 2160,
                (_, 1080) => 1080,
                (_, 720) => 720,
                (_, 576) => 576,
                (_, 480) => 480,
                (3400.., _) => 2160,
                (1800.., _) => 1080,
                (1200.., _) => 720,
                (700.., _) => 480,
                _ => continue,
            };
            let m = c.get(0).expect("group 0");
            info.resolution = Some(res);
            spans.push((m.start(), m.end()));
            strong_starts.push(m.start());
            break;
        }
    }

    let mut best_source: Option<(u8, Source)> = None;
    for c in tokens(&RE_SOURCE, s) {
        let m = c.get(0).expect("group 0");
        if let Some(src) = classify_source(m.as_str()) {
            let pri = source_priority(src);
            if best_source.is_none_or(|(p, _)| pri > p) {
                best_source = Some((pri, src));
            }
            spans.push((m.start(), m.end()));
            strong_starts.push(m.start());
        }
    }
    info.source = best_source.map(|(_, s)| s);

    if let Some(c) = tokens(&RE_VCODEC, s).next() {
        let m = c.get(0).expect("group 0");
        let t = m.as_str().to_ascii_lowercase();
        info.video_codec = Some(if t.contains("264") || t == "avc" {
            VideoCodec::H264
        } else if t.contains("265") || t == "hevc" {
            VideoCodec::H265
        } else if t == "av1" {
            VideoCodec::Av1
        } else if t == "vp9" {
            VideoCodec::Vp9
        } else if t == "xvid" {
            VideoCodec::Xvid
        } else if t == "divx" {
            VideoCodec::Divx
        } else if t.starts_with("mpeg") {
            VideoCodec::Mpeg2
        } else {
            VideoCodec::Vc1
        });
        spans.push((m.start(), m.end()));
        strong_starts.push(m.start());
    }

    if let Some(c) = tokens(&RE_BITS, s).next() {
        let m = c.get(0).expect("group 0");
        info.bit_depth = Some(num(&c, 1).map_or(10, |v| v as u8));
        spans.push((m.start(), m.end()));
        strong_starts.push(m.start());
    }

    // Weaker-position tokens: ignored as title boundaries at position 0.
    let (audio, audio_span) = find_audio(s);
    if let Some(a) = audio {
        let mut a = a;
        if tokens(&RE_ATMOS, s).next().is_some() {
            a.atmos = true;
        }
        info.audio = Some(a);
    }
    if let Some((a, b)) = audio_span {
        spans.push((a, b));
        if a > 0 {
            strong_starts.push(a);
        }
    }
    let mut hdr_hits: Vec<(usize, Hdr, bool)> = Vec::new();
    for c in tokens(&RE_HDR, s) {
        let m = c.get(0).expect("group 0");
        let t = m.as_str().to_ascii_lowercase();
        let h = if t.starts_with("hdr10") && t.len() > 5 {
            Hdr::Hdr10Plus
        } else if t == "hdr10" {
            Hdr::Hdr10
        } else if t == "hdr" {
            Hdr::Hdr
        } else if t == "hlg" {
            Hdr::Hlg
        } else {
            Hdr::DolbyVision
        };
        hdr_hits.push((m.start(), h, t == "dv"));
        if t != "dv" {
            spans.push((m.start(), m.end()));
            if m.start() > 0 {
                strong_starts.push(m.start());
            }
        }
    }
    let mut edition_hit: Option<(usize, String)> = None;
    if let Some(c) = tokens(&RE_EDITION, s).find(|c| c.get(0).is_some_and(|m| m.start() > 0)) {
        let m = c.get(0).expect("group 0");
        edition_hit = Some((m.start(), canonical_edition(m.as_str())));
        spans.push((m.start(), m.end()));
        strong_starts.push(m.start());
    }
    info.edition = edition_hit.as_ref().map(|e| e.1.clone());

    info.has_tech = info.resolution.is_some()
        || info.source.is_some()
        || info.video_codec.is_some()
        || info.audio.is_some()
        || info.bit_depth.is_some();

    // ----- years -----
    let mut cands: Vec<(usize, u16)> = year_candidates(s)
        .into_iter()
        .filter(|&(p, _)| p > 0)
        .filter(|&(p, _)| air_span.is_none_or(|(a, b)| p < a || p >= b))
        .collect();
    cands.sort_unstable();
    let marker_start = markers.start;
    let strong_non_year = strong_starts.iter().copied().min();
    let first_other = match (marker_start, strong_non_year) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let mut year_start: Option<usize> = None;
    let before = cands
        .iter()
        .rev()
        .find(|&&(p, _)| first_other.is_none_or(|f| p < f));
    if let Some(&(p, y)) = before {
        info.year = Some(y);
        year_start = Some(p);
    } else if let Some(&(_, y)) = cands.first() {
        info.year = Some(y);
    }

    // Capitalised language tokens act as title boundaries when more tags follow.
    let dotted = !s.contains(' ');
    let langs = lang_tokens(s, dotted);
    let mut later_starts: Vec<usize> = strong_starts.clone();
    later_starts.extend(cands.iter().map(|c| c.0));
    later_starts.extend(marker_start);
    let lang_boundary = langs
        .iter()
        .filter(|l| l.caps && l.start > 0 && later_starts.iter().any(|&p| p > l.start))
        .map(|l| l.start)
        .min();

    let mut title_end = s.len();
    for p in [marker_start, strong_non_year, year_start, lang_boundary]
        .into_iter()
        .flatten()
    {
        title_end = title_end.min(p);
    }
    info.marker_after_tech = sxe_like
        && strong_non_year
            .zip(marker_start)
            .is_some_and(|(t, m)| t < m);

    if !generic {
        info.title = clean_title(&s[..title_end]);
    }

    // ----- episode title and the region for weak tokens -----
    let dual_hits: Vec<(usize, usize)> = tokens(&RE_DUAL, s)
        .map(|c| c.get(0).map(|m| (m.start(), m.end())).unwrap_or((0, 0)))
        .collect();
    let msub_hits: Vec<(usize, usize)> = tokens(&RE_MULTISUB, s)
        .map(|c| c.get(0).map(|m| (m.start(), m.end())).unwrap_or((0, 0)))
        .collect();
    let crc_hit = last_crc(s);

    let mut weak_from = title_end;
    if kind == Seg::File && info.has_episode_marker && markers.start.is_some() {
        let from = markers.end.min(s.len());
        let mut end = s.len();
        let mut consider = |p: usize| {
            if p >= from {
                end = end.min(p);
            }
        };
        strong_starts.iter().copied().for_each(&mut consider);
        cands.iter().for_each(|c| consider(c.0));
        langs.iter().for_each(|l| consider(l.start));
        dual_hits.iter().for_each(|d| consider(d.0));
        msub_hits.iter().for_each(|d| consider(d.0));
        if let Some((p, _)) = crc_hit {
            consider(p);
        }
        for c in tokens(&RE_PROPER, s) {
            let m = c.get(0).expect("group 0");
            if dotted || m.as_str().chars().all(|c| c.is_ascii_uppercase()) {
                consider(m.start());
            }
        }
        for c in tokens(&RE_SERVICE, s) {
            let p = c.get(0).map_or(0, |m| m.start());
            if later_starts.iter().any(|&q| q > p) {
                consider(p);
            }
        }
        let raw = &s[from..end.max(from)];
        if !raw.starts_with('-') {
            let t = clean_title(raw);
            if !t.is_empty() {
                info.episode_title = Some(t);
            }
        }
        weak_from = weak_from.max(end);
    }
    let weak_from = weak_from.min(s.len());

    // Weak tokens only count after the title / episode title.
    for &(a, h, weak) in &hdr_hits {
        if !info.hdr.contains(&h) && (!weak || a >= weak_from) {
            info.hdr.push(h);
        }
    }
    let region = &s[weak_from..];
    if let Some(c) = tokens(&RE_SERVICE, region).next() {
        info.service = Some(
            match &c[0] {
                "DNSP" => "DSNP",
                "Netflix" => "NF",
                "Amazon" => "AMZN",
                other => other,
            }
            .to_string(),
        );
    }
    for c in tokens(&RE_PROPER, region) {
        match c[0].to_ascii_lowercase().as_str() {
            "proper" => info.proper = true,
            _ => info.repack = true,
        }
    }
    info.dual_audio = tokens(&RE_DUAL, region).next().is_some();
    let ms: Vec<(usize, usize)> = tokens(&RE_MULTISUB, region)
        .filter_map(|c| {
            c.get(0)
                .map(|m| (m.start() + weak_from, m.end() + weak_from))
        })
        .collect();
    info.multi_sub = !ms.is_empty();
    for l in &langs {
        if l.start < weak_from {
            continue;
        }
        if l.code == "multi" && ms.iter().any(|&(a, b)| l.start >= a && l.start < b) {
            continue;
        }
        match l.code {
            "subbed" => info.subbed = true,
            "dubbed" => info.dubbed = true,
            code => {
                if !info.languages.iter().any(|x| x == code) {
                    info.languages.push(code.to_string());
                }
            }
        }
    }

    // ----- crc and group -----
    if let Some((_, crc)) = crc_hit {
        info.crc = Some(crc);
    }
    info.group = group.or_else(|| trailing_group(s, &spans));
    if kind == Seg::Folder && generic {
        info.group = None;
    }

    // ----- extras -----
    if kind == Seg::File {
        let tokens: Vec<String> = seg
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .map(str::to_lowercase)
            .collect();
        info.extra_sample = tokens.iter().any(|t| t == "sample");
        info.extra_tail = match tokens.last().map(String::as_str) {
            Some(
                "trailer" | "teaser" | "featurette" | "featurettes" | "interview" | "interviews"
                | "bonus" | "behindthescenes",
            ) => true,
            _ => {
                ends_with_phrase(&tokens, &["behind", "the", "scenes"])
                    || ends_with_phrase(&tokens, &["deleted", "scene"])
                    || ends_with_phrase(&tokens, &["deleted", "scenes"])
                    || ends_with_phrase(&tokens, &["making", "of"])
            }
        };
    }
    info
}

fn ends_with_phrase(tokens: &[String], phrase: &[&str]) -> bool {
    tokens.len() >= phrase.len()
        && tokens[tokens.len() - phrase.len()..]
            .iter()
            .map(String::as_str)
            .eq(phrase.iter().copied())
}

// ---------------------------------------------------------------------------

/// Parse the tail of an episode marker: `E02E03`, `-E03`, `-03`.
/// Returns all episode numbers and the number of bytes consumed.
fn continuation(rest: &str, first: u32) -> (Vec<u32>, usize) {
    let mut eps = vec![first];
    let mut used = 0;
    while let Some(c) = RE_CONT.captures(&rest[used..]) {
        let r = &rest[used..];
        let m = c.get(0).expect("group 0");
        let next = r.as_bytes().get(m.end());
        if let Some(n) = num(&c, 1) {
            if next.is_some_and(u8::is_ascii_digit) {
                break;
            }
            eps.push(n);
        } else if let Some(hi) = num(&c, 2).or_else(|| num(&c, 3)) {
            if next.is_some_and(u8::is_ascii_alphanumeric) {
                break;
            }
            let lo = eps.last().copied().unwrap_or(0);
            if hi > lo && hi - lo < 100 {
                eps.extend(lo + 1..=hi);
            } else {
                break;
            }
        } else {
            break;
        }
        used += m.end();
        if eps.len() > 200 {
            break;
        }
    }
    (eps, used)
}

fn abs_marker(re: &regex::Regex, s: &str, need_title: bool) -> Option<(u32, usize, usize)> {
    for c in re.captures_iter(s) {
        let m = c.get(0).expect("group 0");
        if need_title && m.start() == 0 {
            continue;
        }
        let digits = c.get(1).map_or("", |d| d.as_str());
        let Some(n) = num(&c, 1) else { continue };
        if re.as_str() == RE_ABS.as_str() && !end_ok(s, m.end()) {
            continue;
        }
        if matches!(n, 480 | 576 | 720 | 1080 | 2160)
            || (digits.len() == 4 && (1900..=2035).contains(&n))
        {
            continue;
        }
        // For the bracket variant the number must stand alone before the bracket.
        let end = if re.as_str() == RE_ABS2.as_str() {
            c.get(1).map_or(m.end(), |d| d.end())
        } else {
            m.end()
        };
        return Some((n, m.start(), end));
    }
    None
}

fn year_candidates(s: &str) -> Vec<(usize, u16)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let st = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i - st == 4 && start_ok(s, st) && end_ok(s, i) {
                if let Ok(v) = s[st..i].parse::<u16>() {
                    if (1900..=2035).contains(&v) {
                        out.push((st, v));
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

fn classify_source(text: &str) -> Option<Source> {
    let t: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    Some(if t.contains("remux") {
        Source::Remux
    } else if t == "webrip" || t == "webhd" || t == "hdrip" {
        Source::WebRip
    } else if t == "webdl" || t == "web" {
        Source::WebDl
    } else if t == "bluray" || t == "bdrip" || t == "brrip" || t == "bdmv" || t == "bd" {
        Source::BluRay
    } else if t == "hdtv" {
        Source::HdTv
    } else if matches!(t.as_str(), "pdtv" | "sdtv" | "tvrip" | "dsr") {
        Source::Sdtv
    } else if t == "dvdscr" || t == "screener" {
        Source::Screener
    } else if t.starts_with("dvd") {
        Source::Dvd
    } else if matches!(t.as_str(), "hdcam" | "camrip" | "cam") {
        Source::Cam
    } else if t == "hdts" || t == "telesync" {
        Source::Telesync
    } else if t == "telecine" {
        Source::Telecine
    } else {
        return None;
    })
}

fn source_priority(s: Source) -> u8 {
    match s {
        Source::Remux => 10,
        Source::WebDl | Source::WebRip => 9,
        Source::BluRay => 8,
        Source::HdTv => 7,
        Source::Dvd => 6,
        Source::Sdtv => 5,
        Source::Screener => 4,
        Source::Telecine => 3,
        Source::Telesync => 2,
        Source::Cam => 1,
    }
}

fn canonical_edition(text: &str) -> String {
    let t: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let name = if t.starts_with("director") {
        "Director's Cut"
    } else if t.starts_with("final") {
        "Final Cut"
    } else if t.starts_with("theatrical") {
        "Theatrical"
    } else if t.starts_with("extended") {
        "Extended"
    } else if t.starts_with("unrated") {
        "Unrated"
    } else if t == "uncut" {
        "Uncut"
    } else if t == "remastered" {
        "Remastered"
    } else if t == "restored" {
        "Restored"
    } else if t.starts_with("criterion") {
        "Criterion"
    } else if t.starts_with("imax") {
        "IMAX"
    } else if t.starts_with("openmatte") {
        "Open Matte"
    } else if t == "redux" {
        "Redux"
    } else if t.starts_with("special") {
        "Special Edition"
    } else if t.starts_with("ultimate") {
        "Ultimate Edition"
    } else if t.starts_with("collector") {
        "Collector's Edition"
    } else {
        "Anniversary Edition"
    };
    name.to_string()
}

fn find_audio(s: &str) -> (Option<Audio>, Option<(usize, usize)>) {
    let mut best: Option<(usize, usize, Audio)> = None;
    let consider = |best: &mut Option<(usize, usize, Audio)>,
                    start: usize,
                    end: usize,
                    codec: &str,
                    ch: Option<&str>,
                    atmos: bool| {
        if best.as_ref().is_some_and(|b| b.0 <= start) {
            return;
        }
        let Some(codec) = audio_codec(codec) else {
            return;
        };
        let channels = ch.and_then(channel_layout);
        *best = Some((
            start,
            end,
            Audio {
                codec,
                channels,
                atmos,
            },
        ));
    };

    for c in RE_ACODEC.captures_iter(s) {
        let whole = c.get(0).expect("group 0");
        let name = c.get(1).expect("codec group");
        let atmos = name.as_str().eq_ignore_ascii_case("ddpa");
        if bounded(s, whole.start(), whole.end()) {
            consider(
                &mut best,
                whole.start(),
                whole.end(),
                name.as_str(),
                c.get(2).map(|m| m.as_str()),
                atmos,
            );
        } else if start_ok(s, name.start()) && end_ok(s, name.end()) {
            consider(
                &mut best,
                name.start(),
                name.end(),
                name.as_str(),
                None,
                atmos,
            );
        } else if start_ok(s, name.start())
            && name.as_str().len() >= 3
            && name.as_str()[..3].eq_ignore_ascii_case("dts")
            && end_ok(s, name.start() + 3)
        {
            consider(
                &mut best,
                name.start(),
                name.start() + 3,
                "dts",
                None,
                false,
            );
        } else {
            continue;
        }
        // "TrueHD Atmos 7.1": channels after the Atmos word.
        if let Some(b) = best.as_mut() {
            if b.0 == name.start() && b.2.channels.is_none() {
                if let Some(cc) = RE_CH_AFTER.captures(&s[b.1..]) {
                    b.2.channels = channel_layout(&format!("{}.{}", &cc[1], &cc[2]));
                }
            }
        }
    }
    for c in tokens(&RE_DD, s) {
        let whole = c.get(0).expect("group 0");
        consider(
            &mut best,
            whole.start(),
            whole.end(),
            "dd",
            c.get(2).map(|m| m.as_str()),
            false,
        );
    }
    match best {
        Some((a, b, audio)) => (Some(audio), Some((a, b))),
        None => (None, None),
    }
}

fn audio_codec(text: &str) -> Option<AudioCodec> {
    let plus = text.contains('+');
    let t: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    Some(match t.as_str() {
        "truehd" => AudioCodec::TrueHd,
        "dtshdma" => AudioCodec::DtsHdMa,
        "dtshdhra" | "dtshd" => AudioCodec::DtsHd,
        "dtsx" => AudioCodec::DtsX,
        "dtses" | "dts" => AudioCodec::Dts,
        "ddp" | "ddpa" | "eac3" => AudioCodec::Eac3,
        "dd" if plus => AudioCodec::Eac3,
        "dd" | "ac3" => AudioCodec::Ac3,
        "aac" | "aaclc" => AudioCodec::Aac,
        "flac" => AudioCodec::Flac,
        "opus" => AudioCodec::Opus,
        "mp3" => AudioCodec::Mp3,
        "lpcm" | "pcm" => AudioCodec::Pcm,
        "vorbis" => AudioCodec::Vorbis,
        _ => return None,
    })
}

fn channel_layout(text: &str) -> Option<String> {
    let t = text.trim().to_ascii_lowercase();
    if let Some(n) = t.strip_suffix("ch") {
        return match n.trim() {
            "1" => Some("1.0".into()),
            "2" => Some("2.0".into()),
            "6" => Some("5.1".into()),
            "8" => Some("7.1".into()),
            _ => None,
        };
    }
    let mut it = t.chars().filter(|c| c.is_ascii_digit());
    let (a, b) = (it.next()?, it.next()?);
    if a != '0' && matches!(b, '0'..='2') {
        Some(format!("{a}.{b}"))
    } else {
        None
    }
}

struct LangTok {
    start: usize,
    code: &'static str,
    caps: bool,
}

fn lang_code(word: &str) -> &'static str {
    match word.to_ascii_lowercase().as_str() {
        "english" | "eng" => "en",
        "german" | "ger" | "deu" => "de",
        "french" | "truefrench" | "vff" | "vfq" | "vfi" => "fr",
        "vostfr" | "subbed" => "subbed",
        "dubbed" | "dub" => "dubbed",
        "tamil" => "ta",
        "telugu" => "te",
        "nordic" => "nordic",
        "esp" => "es",
        "pl" => "pl",
        "italian" | "ita" => "it",
        "spanish" | "spa" | "latino" | "castellano" => "es",
        "japanese" | "jap" | "jpn" => "ja",
        "korean" | "kor" => "ko",
        "russian" | "rus" => "ru",
        "portuguese" | "por" => "pt",
        "hindi" => "hi",
        "chinese" | "mandarin" | "cantonese" => "zh",
        "dutch" => "nl",
        "swedish" => "sv",
        "norwegian" => "no",
        "danish" => "da",
        "finnish" => "fi",
        "polish" => "pl",
        "turkish" => "tr",
        "arabic" => "ar",
        "thai" => "th",
        "hebrew" => "he",
        "czech" => "cs",
        "hungarian" => "hu",
        "greek" => "el",
        "ukrainian" => "uk",
        "vietnamese" => "vi",
        _ => "multi",
    }
}

/// Language words that are trustworthy in this name: abbreviations and
/// capitalised words (`GERMAN`) anywhere, full words in dotted names.
fn lang_tokens(s: &str, dotted: bool) -> Vec<LangTok> {
    let mut out = Vec::new();
    for c in tokens(&RE_LANG, s) {
        let m = c.get(0).expect("group 0");
        let text = m.as_str();
        let caps = text.chars().all(|c| c.is_ascii_uppercase());
        let multi = text.eq_ignore_ascii_case("multi");
        let full = text.len() >= 5 && !multi;
        let ok = if multi {
            caps || text.starts_with("MULT") || dotted
        } else if full {
            caps || dotted
        } else {
            caps
        };
        if ok {
            // "ENGLISH SUBS", "Sub.French": the language is the subtitles', not the audio.
            let code = if !multi && sub_context(s, m.start(), m.end()) {
                "subbed"
            } else {
                lang_code(text)
            };
            out.push(LangTok {
                start: m.start(),
                code,
                caps: caps || (multi && text.starts_with("MULT")),
            });
        }
    }
    out
}

/// Whether the word at `start..end` is a subtitle language: followed by "sub(s)/subtitles/st" or
/// preceded by "sub(s)/subs-".
fn sub_context(s: &str, start: usize, end: usize) -> bool {
    let sep = |c: char| matches!(c, ' ' | '.' | '_' | '-' | '+' | '&');
    let after = s[end..].trim_start_matches(sep).to_ascii_lowercase();
    let word: String = after
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    if matches!(
        word.as_str(),
        "sub" | "subs" | "subtitle" | "subtitles" | "subbed" | "st"
    ) {
        return true;
    }
    let before = s[..start].trim_end_matches(sep).to_ascii_lowercase();
    let word: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    matches!(
        word.as_str(),
        "sub" | "subs" | "subtitle" | "subtitles" | "softsub" | "hardsub"
    )
}

fn is_crc(inner: &str) -> bool {
    inner.len() == 8
        && inner.bytes().all(|b| b.is_ascii_hexdigit())
        && inner.bytes().any(|b| b.is_ascii_alphabetic())
}

fn last_crc(s: &str) -> Option<(usize, String)> {
    let mut out = None;
    for c in RE_CRC.captures_iter(s) {
        let g = c.get(1).expect("crc group");
        if is_crc(g.as_str()) {
            out = Some((g.start().saturating_sub(1), g.as_str().to_ascii_uppercase()));
        }
    }
    out
}

fn is_site(inner: &str) -> bool {
    let l = inner.to_ascii_lowercase();
    l.contains("www.")
        || l.ends_with(".com")
        || l.ends_with(".net")
        || l.ends_with(".org")
        || l.ends_with(".to")
        || l.ends_with(".re")
        || matches!(
            l.as_str(),
            "rarbg" | "eztv" | "ettv" | "rartv" | "tgx" | "publichd" | "yts" | "yify"
        )
}

fn is_tech_only(inner: &str) -> bool {
    let whole = |re: &regex::Regex| {
        re.find(inner)
            .is_some_and(|m| m.start() == 0 && m.end() == inner.len())
    };
    whole(&RE_RES) || whole(&RE_SOURCE) || whole(&RE_VCODEC) || whole(&RE_ACODEC)
}

/// Group name after the last hyphen, or inside a final parenthetical.
fn trailing_group(s: &str, spans: &[(usize, usize)]) -> Option<String> {
    let mut tail = s.trim_end();
    // Peel off trailing [CRC] / [site] tags.
    while let Some(c) = RE_TRAIL_BRACKET.captures(tail) {
        let inner = c[1].trim();
        if !(is_crc(inner) || is_site(inner)) {
            break;
        }
        tail = &tail[..c.get(0).map_or(tail.len(), |m| m.start())];
    }
    let tail = tail.trim_end();
    if tail.is_empty() {
        return None;
    }

    if let Some(idx) = tail.rfind('-') {
        let cand = &tail[idx + 1..];
        let valid = (2..=24).contains(&cand.len())
            && cand.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && !cand.bytes().all(|b| b.is_ascii_digit())
            && !spans
                .iter()
                .any(|&(a, b)| (a <= idx && idx < b) || a == idx + 1)
            && spans.iter().any(|&(_, b)| b <= idx);
        if valid {
            return Some(cand.to_string());
        }
    }

    // "(1080p BluRay x265 HEVC 10bit AAC 7.1 Vyndros)"
    if tail.ends_with(')') {
        if let Some(open) = tail.rfind('(') {
            let inner = &tail[open + 1..tail.len() - 1];
            let hits = spans
                .iter()
                .filter(|&&(a, b)| a > open && b < tail.len())
                .count();
            if hits >= 3 {
                if let Some(word) = inner.split_whitespace().next_back() {
                    let word_start = open + 1 + inner.rfind(word).unwrap_or(0);
                    let known = RE_LANG
                        .find(word)
                        .is_some_and(|m| m.end() == word.len() && m.start() == 0)
                        || matches!(
                            word.to_ascii_lowercase().as_str(),
                            "audio"
                                | "sub"
                                | "subs"
                                | "subbed"
                                | "dubbed"
                                | "dual"
                                | "multi"
                                | "proper"
                                | "repack"
                                | "internal"
                                | "complete"
                                | "uncut"
                                | "hdr"
                                | "sdr"
                        );
                    let ok = (3..=20).contains(&word.len())
                        && word.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
                        && word.bytes().all(|b| b.is_ascii_alphanumeric())
                        && !known
                        && !spans
                            .iter()
                            .any(|&(a, b)| a <= word_start && word_start < b);
                    if ok {
                        return Some(word.to_string());
                    }
                }
            }
        }
    }
    None
}

/// Turn a raw slice of the file name into a presentable title.
fn clean_title(raw: &str) -> String {
    let t = RE_BRACKET_BLOCK.replace_all(raw, " ");
    let acr: Vec<(usize, usize)> = RE_ACRONYM
        .find_iter(&t)
        .map(|m| (m.start(), m.end()))
        .collect();
    let chars: Vec<(usize, char)> = t.char_indices().collect();
    let mut out = String::with_capacity(t.len());
    for (k, &(i, c)) in chars.iter().enumerate() {
        match c {
            '_' => out.push(' '),
            '.' if !acr.iter().any(|&(a, b)| i >= a && i < b) => {
                let prev = k.checked_sub(1).map(|p| chars[p].1);
                let next = chars.get(k + 1).map(|x| x.1);
                if prev.is_some_and(|p| !p.is_whitespace())
                    && next.is_some_and(|n| !n.is_whitespace())
                {
                    out.push(' ');
                } else {
                    out.push('.');
                }
            }
            c => out.push(c),
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let is_trim = |c: char| matches!(c, ' ' | '-' | '_' | '.' | ',' | '~' | ':' | ';');
    let mut res = collapsed.trim_start_matches(is_trim).to_string();
    loop {
        let trimmed = res.trim_end_matches(is_trim).len();
        res.truncate(trimmed);
        if res.ends_with(['(', '[', '{']) {
            res.pop();
        } else {
            break;
        }
    }
    let packless = RE_CONTAINER_TAIL
        .replace(&RE_PACK_TAIL.replace(&res, ""), "")
        .trim()
        .to_string();
    let packless = RE_SITE_PREFIX.replace(&packless, "").trim().to_string();
    if !packless.is_empty() {
        res = packless;
    }
    if RE_ACRONYM_TAIL.is_match(&res) {
        res.push('.');
    }
    res
}

/// A path segment that is percent-encoded as a whole ("Scrubs%20S01E02%20My%20Mentor"), decoded;
/// anything else as it is. A name with real spaces, or a lone "%" (as in "100% Wolf"), is left alone.
fn decode_percent_name(seg: &str) -> String {
    let b = seg.as_bytes();
    let escapes = (0..b.len().saturating_sub(2))
        .filter(|&i| b[i] == b'%' && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit())
        .count();
    if escapes == 0 || seg.contains(' ') || !seg.contains("%20") && escapes < 2 {
        return seg.to_string();
    }
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && b[i + 1].is_ascii_hexdigit()
            && b[i + 2].is_ascii_hexdigit()
        {
            let h = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|x| u8::from_str_radix(x, 16).ok());
            if let Some(v) = h {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| seg.to_string())
}

/// A name with a release site's address in front ("www.1TamilMV.de - Title", "www 1TamilMV cz -
/// Heart Beat"): the name without it. `None` when the name doesn't start with one.
pub fn strip_site_prefix(name: &str) -> Option<&str> {
    let s = name.trim_start();
    let m = RE_LEAD_SITE.find(s)?;
    let rest = s[m.end()..].trim();
    rest.chars().any(char::is_alphabetic).then_some(rest)
}

#[cfg(test)]
mod race_tests {
    use super::*;

    #[test]
    fn a_race_is_not_the_film_named_after_the_sport() {
        let r = parse(
            "movies/F1 (2025)/09.F1.2025.R13.Belgian.Grand.Prix.Race.Sky.Sports.F1.UHD.2160p.mkv",
        );
        assert_eq!(
            (r.kind, r.title.as_str(), r.year),
            (Kind::Movie, "F1 2025 Belgian Grand Prix", Some(2025))
        );
        for film in [
            "movies/F1 (2025)/F1 The Movie 2025.mkv",
            "movies/F1 (2025)/F1 (2025) (1080p BluRay x265).mkv",
        ] {
            assert!(!parse(film).title.contains("Grand Prix"), "{film}");
        }
        assert_eq!(
            parse("movies/Grand Prix (1966)/Grand.Prix.1966.1080p.mkv").title,
            "Grand Prix"
        );
    }
}
