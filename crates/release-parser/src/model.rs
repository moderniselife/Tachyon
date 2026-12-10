use serde::{Deserialize, Serialize};

/// What a file appears to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Kind {
    Movie,
    Episode,
    /// Samples, trailers, featurettes and other bonus material.
    Extra,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Source {
    BluRay,
    Remux,
    WebDl,
    WebRip,
    HdTv,
    /// PDTV / SDTV / DSR / TVRip.
    Sdtv,
    Dvd,
    Cam,
    Telesync,
    Telecine,
    Screener,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VideoCodec {
    H264,
    H265,
    Av1,
    Vp9,
    Xvid,
    Divx,
    Mpeg2,
    Vc1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Hdr {
    /// Plain "HDR" without a more specific flavour.
    Hdr,
    Hdr10,
    Hdr10Plus,
    DolbyVision,
    Hlg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AudioCodec {
    Aac,
    /// Dolby Digital ("DD", "AC3").
    Ac3,
    /// Dolby Digital Plus ("DDP", "DD+", "EAC3").
    Eac3,
    TrueHd,
    DtsHdMa,
    DtsHd,
    DtsX,
    Dts,
    Flac,
    Opus,
    Mp3,
    Pcm,
    Vorbis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Audio {
    pub codec: AudioCodec,
    /// Channel layout such as `"5.1"`, `"2.0"`, `"7.1"`.
    pub channels: Option<String>,
    pub atmos: bool,
}

/// Everything Tachyon can learn about a file from its path alone.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Release {
    pub kind: Kind,
    /// Cleaned title: separators turned into spaces, no group tags, no year.
    pub title: String,
    pub year: Option<u16>,
    pub season: Option<u32>,
    /// Episode numbers inside `season` (or season-less, e.g. `Berserk.E06`).
    /// Multi-episode files list every episode (`S01E01-E03` gives `[1, 2, 3]`).
    pub episodes: Vec<u32>,
    /// Anime-style running number (`One Piece - 0594`).
    pub absolute_episode: Option<u32>,
    /// Season 0, OVA/OAD/ONA, "Specials" folder.
    pub special: bool,
    /// `(year, month, day)` for daily shows.
    pub air_date: Option<(u16, u8, u8)>,
    /// Text between the episode marker and the technical tags, when present.
    pub episode_title: Option<String>,
    /// 480 / 576 / 720 / 1080 / 2160.
    pub resolution: Option<u16>,
    pub source: Option<Source>,
    /// Streaming service tag: `NF`, `AMZN`, `DSNP`, `CR`, `HMAX`, `ATVP`, ...
    pub service: Option<String>,
    pub video_codec: Option<VideoCodec>,
    pub hdr: Vec<Hdr>,
    pub bit_depth: Option<u8>,
    pub audio: Option<Audio>,
    /// Lowercase ISO 639-1 codes, plus `"multi"` for MULTi releases.
    pub languages: Vec<String>,
    pub dual_audio: bool,
    /// DUBBED: the audio was dubbed (into the language named beside it, if any).
    #[serde(default)]
    pub dubbed: bool,
    /// VOSTFR, SUBBED, "English subtitles": original audio with subtitles in the language named
    /// (that language is *not* the audio).
    #[serde(default)]
    pub subbed: bool,
    pub multi_sub: bool,
    pub group: Option<String>,
    /// Anime CRC32 in upper case.
    pub crc: Option<String>,
    pub proper: bool,
    pub repack: bool,
    /// Release version (`v2`).
    pub version: Option<u8>,
    pub edition: Option<String>,
    /// Lowercase file extension without the dot.
    pub extension: Option<String>,
}
