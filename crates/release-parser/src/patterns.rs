//! Compiled-once regexes and small matching helpers.
//!
//! The `regex` crate has no look-around, so every token regex is written
//! without delimiters and [`tokens`] checks the characters on either side.

use regex::{Captures, Regex};
use std::sync::LazyLock;

macro_rules! re {
    ($name:ident, $pat:expr) => {
        pub(crate) static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($pat).expect(concat!("bad regex ", stringify!($name))));
    };
}

// ----- technical tokens (case-insensitive unless stated) -----

re!(RE_RES, r"(?i)(2160p|1080[pi]|720p|576[pi]|480[pi]|4k|uhd)");
re!(RE_DIM, r"(?i)(\d{3,4})x(\d{3,4})");
re!(
    RE_SOURCE,
    r"(?i)(bd[ ._\-]?remux|remux|blu[ ._\-]?ray|bd[ ._\-]?rip|br[ ._\-]?rip|bdmv|web[ ._\-]?dl|web[ ._\-]?rip|web[ ._\-]?hd|hd[ ._\-]?rip|hd[ ._\-]?tv|pd[ ._\-]?tv|sd[ ._\-]?tv|tv[ ._\-]?rip|dsr|dvd[ ._\-]?scr|dvd[ ._\-]?rip|dvd[ ._\-]?r|dvd[59]?|hd[ ._\-]?cam|cam[ ._\-]?rip|hd[ ._\-]?ts|tele[ ._\-]?sync|tele[ ._\-]?cine|screener|(?-i:BD|WEB|CAM))"
);
re!(
    RE_VCODEC,
    r"(?i)(x264|x265|h[ ._\-]?264|h[ ._\-]?265|avc|hevc|av1|vp9|xvid|divx|mpeg[ ._\-]?2|vc[ ._\-]?1)"
);
re!(
    RE_ACODEC,
    r"(?i)(truehd|dts[ ._\-]?hd[ ._\-]?ma|dts[ ._\-]?hd[ ._\-]?hra|dts[ ._\-]?hd|dts[ ._\-]?x|dts[ ._\-]?es|dts|ddpa|ddp|dd\+|e[ ._\-]?ac[ ._\-]?3|ac[ ._\-]?3|aac(?:[ ._\-]?lc)?|flac|opus|mp3|l?pcm|vorbis)(?:[ ._\-]?(\d[ .]\d|\d[ ]?ch))?"
);
re!(RE_DD, r"(?i)(dd)[ ._\-]?(\d[ .]\d)");
re!(RE_CH_AFTER, r"(?i)^[ ._\-]?(?:atmos[ ._\-]?)?(\d)[ .](\d)");
re!(RE_ATMOS, r"(?i)atmos");
re!(
    RE_HDR,
    r"(?i)(hdr10(?:\+|plus)|hdr10|hdr|dolby[ ._\-]?vision|dovi|dv|hlg)"
);
re!(RE_BITS, r"(?i)(?:(8|10|12)[ ._\-]?bits?|hi10p?)");
re!(
    RE_EDITION,
    r"(?i)(director[’']?s?[ ._\-]?cut|final[ ._\-]?cut|theatrical(?:[ ._\-]?(?:cut|edition|version))?|extended(?:[ ._\-]?(?:cut|edition|version))?|unrated(?:[ ._\-]?(?:cut|edition|version))?|uncut|remastered|restored|criterion(?:[ ._\-]?collection)?|imax(?:[ ._\-]?edition)?|open[ ._\-]?matte|redux|special[ ._\-]?edition|ultimate[ ._\-]?(?:cut|edition)|collector[’']?s?[ ._\-]?edition|\d+(?:th|st|nd|rd)[ ._\-]?anniversary(?:[ ._\-]?edition)?|anniversary[ ._\-]?edition)"
);
re!(RE_PROPER, r"(?i)(proper|repack|rerip)");
re!(
    RE_SERVICE,
    r"(NF|AMZN|DSNP|DNSP|HMAX|MAX|ATVP|HULU|PCOK|PMTP|CR|VRV|FUNI|HIDIVE|STAN|iP|iT|ITVX|ALL4|9NOW|7PLUS|TVNZ|CRAV|SHO|DCU|ROKU|TUBI|Netflix|Amazon)"
);
re!(RE_DUAL, r"(?i)(dual[ ._\-]?audio|dual)");
re!(
    RE_MULTISUB,
    r"(?i)(multi[ ._\-]?subs?|multiple[ ._\-]?subs?|msubs?)"
);
re!(
    RE_LANG,
    r"(?i)(english|eng|german|ger|deu|french|truefrench|vostfr|vff|vfq|vfi|italian|ita|spanish|spa|latino|castellano|japanese|jap|jpn|korean|kor|russian|rus|portuguese|por|hindi|chinese|mandarin|cantonese|dutch|swedish|norwegian|danish|finnish|polish|turkish|arabic|thai|hebrew|czech|hungarian|greek|ukrainian|vietnamese|tamil|telugu|nordic|esp|pl|dubbed|dub|subbed|multi)"
);
re!(RE_OVA, r"(?-i:(OVA|OAD|ONA)s?)(?:[ ._\-]?(\d{1,3}))?");

// ----- episode markers -----

re!(RE_SXE, r"(?i)s(\d{1,3})[ ._\-]?e(\d{1,4})");
re!(RE_NXM, r"(?i)(\d{1,2})x(\d{2,3})");
re!(
    RE_SEASON,
    r"(?i)(?:season[ ._\-]?|series[ ._\-]?|s)(\d{1,3})"
);
re!(
    RE_SEASON_RANGE,
    r"(?i)^(?:[ ._]?[-~–][ ._]?(?:season[ ._]?|s)\d{1,3}|[-~–]\d{1,3})"
);
re!(RE_EP, r"(?i)(?:episode|ep|e)[ ._\-]?(\d{1,4})");
re!(
    RE_CONT,
    r"(?i)^(?:[ ._]?e(\d{1,4})|[ ._]?[-~–][ ._]?e(\d{1,4})|[-~–](\d{1,4}))"
);
re!(RE_ABS, r"[ ._]-[ ._](\d{1,4})(?:v(\d))?");
re!(RE_ABS2, r"[ ._](\d{1,4})(?:v(\d))?[ ._]?[\[(]");
// A Plex-style movie folder: "Title (Year)", optionally followed by `{tmdb-1}` / `[imdbid-tt1]` tags.
re!(
    RE_PLEX_MOVIE_DIR,
    r"^(.+?) \(((?:18|19|20)\d\d)\)(?:\s*[\[{][^\]}]*[\]}])*$"
);
re!(RE_LEADING_EP, r"^(\d{1,3})(?:[ ._]*-[ ._]*|\.\s+)(\S.*)$");
re!(RE_VER, r"(?i)(?:s\d{1,3})?(?:e|ep)?\d{1,4}v(\d)");
re!(RE_AIR_YMD, r"((?:19|20)\d{2})[ ._\-](\d{2})[ ._\-](\d{2})");
re!(RE_AIR_DMY, r"(\d{2})[ ._\-](\d{2})[ ._\-]((?:19|20)\d{2})");

// A race: "F1.2025.R13.Belgian.Grand.Prix", "MotoGP 2024 Round 05 French Grand Prix".
re!(
    RE_GRAND_PRIX,
    r"(?i)(?:^|[/ ._])(F[123]|Formula[ ._][123E]|Moto(?:GP|2|3))[ ._]((?:19|20)\d\d)[ ._](?:R|Round)[ ._]?\d{1,2}[ ._]([^/]{2,40}?[ ._]Grand[ ._]Prix)[^/]*$"
);

// ----- structure -----

re!(RE_LEAD_GROUP, r"^\[([^\]]{1,60})\]\s*");
// A release site's address in front of the name, not in brackets: "www.1TamilMV.de - Title (2026)"
// or, with the dots already spaces, "www 1TamilMV de - Title". Only when it starts with "www" and a
// dash or similar follows, so a title that merely begins with a word like "www" is left alone. The
// sites rotate their domain endings (.de, .cz, .tax, .cards...), so any ending of 2 to 12 letters.
re!(
    RE_LEAD_SITE,
    r"(?i)^www[. ][a-z0-9-]{2,40}(?:[. ][a-z]{2,12}){1,2}\s*[-–—|:]+\s*"
);
re!(RE_CRC, r"[\[(]([0-9A-Fa-f]{8})[\])]");
re!(RE_TRAIL_BRACKET, r"\s*[\[(]([^\[\]()]*)[\])]\s*$");
re!(RE_BRACKET_BLOCK, r"\[[^\]]*\]|\{[^}]*\}");
re!(RE_ACRONYM, r"\b[A-Za-z](?:\.[A-Za-z])+(?:\.|\b)");
re!(RE_ACRONYM_TAIL, r"\b[A-Za-z](?:\.[A-Za-z])+$");
// "Vikings Complete Series Mp4 1080p", "Bones The Complete Collection": a pack's label, not the show's name.
// "www UIndex org - ", "www.Torrenting.com - ", "[ www.site.to ] -": a site's tag in front of the name.
re!(
    RE_SITE_PREFIX,
    r"(?i)^\s*\[?\s*(?:www\s+)?[a-z0-9-]+\s+(?:org|com|net|to|me|cc|io|tv|ws|se|info|lol|xyz)\s*\]?\s*-\s+"
);
re!(
    RE_PACK_TAIL,
    r"(?i)\s+(?:the\s+)?complete\s+(?:series|collection|seasons?|box\s*set|show)\b.*$"
);
re!(RE_CONTAINER_TAIL, r"(?i)\s+(?:mp4|mkv|avi|m4v)$");

/// True if the bytes around `start..end` are not ASCII alphanumerics.
pub(crate) fn start_ok(s: &str, start: usize) -> bool {
    start == 0
        || s.as_bytes()
            .get(start - 1)
            .is_none_or(|b| !b.is_ascii_alphanumeric())
}

pub(crate) fn end_ok(s: &str, end: usize) -> bool {
    s.as_bytes()
        .get(end)
        .is_none_or(|b| !b.is_ascii_alphanumeric())
}

pub(crate) fn bounded(s: &str, start: usize, end: usize) -> bool {
    start_ok(s, start) && end_ok(s, end)
}

/// Captures of `re` whose whole match sits between delimiters.
pub(crate) fn tokens<'r, 's>(
    re: &'r Regex,
    s: &'s str,
) -> impl Iterator<Item = Captures<'s>> + use<'r, 's> {
    re.captures_iter(s).filter(move |c| {
        let m = c.get(0).expect("group 0");
        bounded(s, m.start(), m.end())
    })
}

pub(crate) fn num(c: &Captures, i: usize) -> Option<u32> {
    c.get(i).and_then(|m| m.as_str().parse().ok())
}
