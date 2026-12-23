//! Table-driven parser tests. Each case lists only the fields it cares about.

use tachyon_release_parser::{
    normalize_title, parse, AudioCodec as A, Hdr, Kind, Release, Source as S, VideoCodec as V,
};

#[derive(Default)]
struct Case {
    path: &'static str,
    kind: Option<Kind>,
    title: Option<&'static str>,
    year: Option<Option<u16>>,
    season: Option<Option<u32>>,
    episodes: Option<Vec<u32>>,
    abs: Option<Option<u32>>,
    special: Option<bool>,
    air: Option<Option<(u16, u8, u8)>>,
    ep_title: Option<Option<&'static str>>,
    res: Option<Option<u16>>,
    source: Option<Option<S>>,
    service: Option<Option<&'static str>>,
    vcodec: Option<Option<V>>,
    hdr: Option<Vec<Hdr>>,
    bits: Option<Option<u8>>,
    audio: Option<Option<(A, Option<&'static str>, bool)>>,
    langs: Option<Vec<&'static str>>,
    dual: Option<bool>,
    msub: Option<bool>,
    group: Option<Option<&'static str>>,
    crc: Option<Option<&'static str>>,
    proper: Option<bool>,
    repack: Option<bool>,
    version: Option<Option<u8>>,
    edition: Option<Option<&'static str>>,
    ext: Option<Option<&'static str>>,
}

fn c(path: &'static str, kind: Kind, title: &'static str) -> Case {
    Case {
        path,
        kind: Some(kind),
        title: Some(title),
        ..Case::default()
    }
}
fn movie(path: &'static str, title: &'static str, year: u16) -> Case {
    c(path, Kind::Movie, title).year(year)
}
fn ep(path: &'static str, title: &'static str, season: u32, eps: &[u32]) -> Case {
    c(path, Kind::Episode, title).season(season).eps(eps)
}

impl Case {
    fn year(mut self, y: u16) -> Self {
        self.year = Some(Some(y));
        self
    }
    fn no_year(mut self) -> Self {
        self.year = Some(None);
        self
    }
    fn season(mut self, s: u32) -> Self {
        self.season = Some(Some(s));
        self
    }
    fn no_season(mut self) -> Self {
        self.season = Some(None);
        self
    }
    fn eps(mut self, e: &[u32]) -> Self {
        self.episodes = Some(e.to_vec());
        self
    }
    fn abs(mut self, a: u32) -> Self {
        self.abs = Some(Some(a));
        self
    }
    fn special(mut self) -> Self {
        self.special = Some(true);
        self
    }
    fn air(mut self, y: u16, m: u8, d: u8) -> Self {
        self.air = Some(Some((y, m, d)));
        self
    }
    fn ep_title(mut self, t: &'static str) -> Self {
        self.ep_title = Some(Some(t));
        self
    }
    fn no_ep_title(mut self) -> Self {
        self.ep_title = Some(None);
        self
    }
    fn res(mut self, r: u16) -> Self {
        self.res = Some(Some(r));
        self
    }
    fn src(mut self, s: S) -> Self {
        self.source = Some(Some(s));
        self
    }
    fn svc(mut self, s: &'static str) -> Self {
        self.service = Some(Some(s));
        self
    }
    fn vc(mut self, v: V) -> Self {
        self.vcodec = Some(Some(v));
        self
    }
    fn hdr(mut self, h: &[Hdr]) -> Self {
        self.hdr = Some(h.to_vec());
        self
    }
    fn bits(mut self, b: u8) -> Self {
        self.bits = Some(Some(b));
        self
    }
    fn audio(mut self, a: A, ch: Option<&'static str>) -> Self {
        self.audio = Some(Some((a, ch, false)));
        self
    }
    fn atmos(mut self, a: A, ch: Option<&'static str>) -> Self {
        self.audio = Some(Some((a, ch, true)));
        self
    }
    fn langs(mut self, l: &[&'static str]) -> Self {
        self.langs = Some(l.to_vec());
        self
    }
    fn dual(mut self) -> Self {
        self.dual = Some(true);
        self
    }
    fn msub(mut self) -> Self {
        self.msub = Some(true);
        self
    }
    fn group(mut self, g: &'static str) -> Self {
        self.group = Some(Some(g));
        self
    }
    fn no_group(mut self) -> Self {
        self.group = Some(None);
        self
    }
    fn crc(mut self, g: &'static str) -> Self {
        self.crc = Some(Some(g));
        self
    }
    fn no_crc(mut self) -> Self {
        self.crc = Some(None);
        self
    }
    fn proper(mut self) -> Self {
        self.proper = Some(true);
        self
    }
    fn repack(mut self) -> Self {
        self.repack = Some(true);
        self
    }
    fn ver(mut self, v: u8) -> Self {
        self.version = Some(Some(v));
        self
    }
    fn edition(mut self, e: &'static str) -> Self {
        self.edition = Some(Some(e));
        self
    }
    fn ext(mut self, e: &'static str) -> Self {
        self.ext = Some(Some(e));
        self
    }
}

fn check(case: &Case, r: &Release, errs: &mut Vec<String>) {
    macro_rules! eq {
        ($name:literal, $want:expr, $got:expr) => {
            if let Some(w) = &$want {
                if *w != $got {
                    errs.push(format!("  {}: want {:?}, got {:?}", $name, w, $got));
                }
            }
        };
    }
    eq!("kind", case.kind, r.kind);
    if let Some(t) = case.title {
        if t != r.title {
            errs.push(format!("  title: want {t:?}, got {:?}", r.title));
        }
    }
    eq!("year", case.year, r.year);
    eq!("season", case.season, r.season);
    eq!("episodes", case.episodes, r.episodes);
    eq!("abs", case.abs, r.absolute_episode);
    eq!("special", case.special, r.special);
    eq!("air", case.air, r.air_date);
    eq!(
        "ep_title",
        case.ep_title.map(|o| o.map(String::from)),
        r.episode_title
    );
    eq!("res", case.res, r.resolution);
    eq!("source", case.source, r.source);
    eq!(
        "service",
        case.service.map(|o| o.map(String::from)),
        r.service
    );
    eq!("vcodec", case.vcodec, r.video_codec);
    eq!("hdr", case.hdr, r.hdr);
    eq!("bits", case.bits, r.bit_depth);
    let got_audio = r
        .audio
        .as_ref()
        .map(|a| (a.codec, a.channels.clone(), a.atmos));
    eq!(
        "audio",
        case.audio.as_ref().map(|o| o
            .as_ref()
            .map(|(a, ch, at)| (*a, ch.map(String::from), *at))),
        got_audio
    );
    eq!(
        "langs",
        case.langs
            .as_ref()
            .map(|l| l.iter().map(|s| s.to_string()).collect::<Vec<_>>()),
        r.languages
    );
    eq!("dual", case.dual, r.dual_audio);
    eq!("msub", case.msub, r.multi_sub);
    eq!("group", case.group.map(|o| o.map(String::from)), r.group);
    eq!("crc", case.crc.map(|o| o.map(String::from)), r.crc);
    eq!("proper", case.proper, r.proper);
    eq!("repack", case.repack, r.repack);
    eq!("version", case.version, r.version);
    eq!(
        "edition",
        case.edition.map(|o| o.map(String::from)),
        r.edition
    );
    eq!("ext", case.ext.map(|o| o.map(String::from)), r.extension);
}

fn cases() -> Vec<Case> {
    use Kind::*;
    vec![
        // Plex-style "Title (Year)" folders beat whatever the release group named the file.
        movie("movies/Full Metal Jacket (1987)/090.Full.Metal.Jacket.1987.BluRay.1080p.x265.10bit.MNHD-FRDS.mkv", "Full Metal Jacket", 1987),
        movie("movies/Ladyhawke (1985)/00003.m2ts", "Ladyhawke", 1985),
        movie("movies/Brooklyn's Finest (2010)/Brooklyn.s.Finest.2010.1080p.AMZN.WEB-DL.AAC2.0.H.265.DUAL-Lup1n.mkv", "Brooklyn's Finest", 2010),
        movie("movies/Burnt (2015)/A.vif.2015.Burnt.1080p.VFF.EN.X264.AC3-2B1C.mkv", "Burnt", 2015),
        movie("movies/1992 (2024)/1992.2022.1080p.BluRay.H264-MiMESiS.mkv", "1992", 2024),
        movie("Movies/Dune (2021) {tmdb-438631}/Dune.2021.2160p.mkv", "Dune", 2021),
        ep("Shows/Doctor Who (2005)/Season 1/Doctor.Who.2005.S01E01.Rose.mkv", "Doctor Who", 1, &[1]),
        c("realdebrid/__all__/24 (2001) S01-S09 (1080p BluRay x265 10bit Mixed Silence)/06 - Prop Department Part 1 Weapons.mkv", Extra, "06 - Prop Department Part 1 Weapons"),
        // Percent-encoded debrid names; bonus files in a folder named after one of its episodes.
        ep("__all__/Scrubs%20S01E02%20My%20Mentor%20%20%5B1080p%20x265%2010bit%20Joy%5D.mkv/Scrubs S01E01 My First Day [1080p x265 10bit Joy].mkv", "Scrubs", 1, &[1]),
        c("__all__/Scrubs%20S01E02%20My%20Mentor%20%20%5B1080p%20x265%2010bit%20Joy%5D.mkv/Outtakes Reel [1080p x265 10bit Joy].mkv", Extra, "Scrubs"),
        ep("__all__/House%20%282004%29%20-%20S06E13%20-%205%20to%209%20%281080p%20BluRay%20SVT-AV1%20OPUS%205.1%20Panda%29.mkv/House (2004) - S01E01 - Pilot (1080p BluRay SVT-AV1 OPUS 5.1 Panda).mkv", "House", 1, &[1]),
        movie("movies/100% Wolf (2020)/100% Wolf 2020 1080p.mkv", "100% Wolf", 2020),
        // A "<Show> S00" folder of specials whose files lead with the special's own name.
        ep("misc/anime/pokemon S00/Movie 14 (White) - Victini And Zekrom S00E29 [BluRay].mkv", "pokemon", 0, &[29]),
        ep("tvs/The Office (US)/Uncategorized/The.Office.Superfan.Extended.Cut.720p.10bit.WEBRip.x265-budgetbits/The.Office.Extended.Cut.S01.720p.10bit.WEBRip.x265-budgetbits/The.Office.Extended.Cut.S01E01.Pilot.720p.10bit.WEBRip.x265-budgetbits.mkv", "The Office (US)", 1, &[1]),
        // ---------------- scene TV ----------------
        ep("shows/The Office (US)/Season 02/The.Office.US.S02E05.720p.WEB-DL.DD5.1.H.264-NTb.mkv", "The Office (US)", 2, &[5])
            .res(720).src(S::WebDl).audio(A::Ac3, Some("5.1")).vc(V::H264).group("NTb").ext("mkv").no_ep_title(),
        ep("Game.of.Thrones.S08E06.The.Iron.Throne.1080p.AMZN.WEB-DL.DDP5.1.H.264-GoT.mkv", "Game of Thrones", 8, &[6])
            .ep_title("The Iron Throne").res(1080).svc("AMZN").src(S::WebDl).audio(A::Eac3, Some("5.1")).vc(V::H264).group("GoT"),
        ep("Breaking.Bad.S05E14.Ozymandias.720p.BluRay.x264-DEMAND.mkv", "Breaking Bad", 5, &[14])
            .ep_title("Ozymandias").src(S::BluRay).vc(V::H264).group("DEMAND"),
        ep("Friends.S01E01.1080p.BluRay.x265-RARBG.mkv", "Friends", 1, &[1]).vc(V::H265).group("RARBG"),
        ep("Stranger.Things.S04E01.2160p.NF.WEB-DL.DDP5.1.Atmos.DV.HDR10+.H.265-FLUX.mkv", "Stranger Things", 4, &[1])
            .res(2160).svc("NF").atmos(A::Eac3, Some("5.1")).hdr(&[Hdr::DolbyVision, Hdr::Hdr10Plus]).vc(V::H265).group("FLUX"),
        ep("The.Mandalorian.S02E08.Chapter.16.The.Rescue.1080p.DSNP.WEB-DL.DDP5.1.Atmos.H.264-FLUX.mkv", "The Mandalorian", 2, &[8])
            .ep_title("Chapter 16 The Rescue").svc("DSNP").group("FLUX"),
        ep("Doctor.Who.2005.S10E01.The.Pilot.720p.HDTV.x264-FoV.mkv", "Doctor Who", 10, &[1]).year(2005).src(S::HdTv).group("FoV"),
        ep("House.S08E22.720p.HDTV.X264-DIMENSION.mkv", "House", 8, &[22]).vc(V::H264).group("DIMENSION"),
        ep("Supernatural.S15E20.Carry.On.720p.AMZN.WEBRip.DDP5.1.x264-NTb.mkv", "Supernatural", 15, &[20])
            .ep_title("Carry On").svc("AMZN").src(S::WebRip),
        ep("The.Simpsons.S33E01.The.Star.of.the.Backstage.1080p.DSNP.WEB-DL.DDP5.1.H.264-NTb.mkv", "The Simpsons", 33, &[1])
            .ep_title("The Star of the Backstage"),
        ep("Marvels.Agents.of.S.H.I.E.L.D.S02E03.720p.HDTV.x264-KILLERS.mkv", "Marvels Agents of S.H.I.E.L.D.", 2, &[3]).group("KILLERS"),
        ep("The.100.S03E04.720p.HDTV.x264-KILLERS.mkv", "The 100", 3, &[4]).no_year(),
        ep("9-1-1.S05E02.720p.HDTV.x264-SYNCOPY.mkv", "9-1-1", 5, &[2]).group("SYNCOPY"),
        ep("S.W.A.T.2017.S02E05.720p.HDTV.x264-KILLERS.mkv", "S.W.A.T.", 2, &[5]).year(2017),
        ep("Law.and.Order.SVU.S21E01.1080p.WEB.h264-GOSSIP.mkv", "Law and Order SVU", 21, &[1]).src(S::WebDl).group("GOSSIP"),
        ep("The.Walking.Dead.S11E24.Rest.in.Peace.1080p.AMZN.WEB-DL.DDP5.1.H.264-NTb.mkv", "The Walking Dead", 11, &[24]).ep_title("Rest in Peace"),
        ep("Mr.Robot.S04E13.1080p.WEB.H264-XLF.mkv", "Mr Robot", 4, &[13]).group("XLF"),
        ep("Dark.S01.GERMAN.DL.1080p.WEB.h264-WvF/Dark.S01E01.GERMAN.DL.1080p.WEB.h264-WvF.mkv", "Dark", 1, &[1]).langs(&["de"]).group("WvF").no_ep_title(),
        ep("Better.Call.Saul.S06E13.Saul.Gone.1080p.NF.WEB-DL.DDP5.1.x264-NTb.mkv", "Better Call Saul", 6, &[13]).ep_title("Saul Gone").svc("NF"),
        ep("Chernobyl.S01E05.Vichnaya.Pamyat.1080p.HMAX.WEB-DL.DD5.1.H.264-NTb.mkv", "Chernobyl", 1, &[5]).svc("HMAX").audio(A::Ac3, Some("5.1")),
        ep("Succession.S04E10.With.Open.Eyes.1080p.HMAX.WEB-DL.DD5.1.H.264-NTb.mkv", "Succession", 4, &[10]).ep_title("With Open Eyes").svc("HMAX"),
        ep("The.Last.of.Us.S01E01.When.Youre.Lost.in.the.Darkness.2160p.HMAX.WEB-DL.DDP5.1.Atmos.DV.HDR.H.265-FLUX.mkv", "The Last of Us", 1, &[1])
            .hdr(&[Hdr::DolbyVision, Hdr::Hdr]).svc("HMAX").res(2160),
        ep("Ted.Lasso.S03E12.So.Long.Farewell.2160p.ATVP.WEB-DL.DDP5.1.Atmos.DV.H.265-GRP.mkv", "Ted Lasso", 3, &[12]).svc("ATVP").hdr(&[Hdr::DolbyVision]),
        ep("Andor.S01E01.Kassa.1080p.DSNP.WEB-DL.DDP5.1.Atmos.H.264-GRP.mkv", "Andor", 1, &[1]).ep_title("Kassa").svc("DSNP"),
        ep("Attack.on.Titan.S04E28.1080p.CR.WEB-DL.AAC2.0.H.264-GRP.mkv", "Attack on Titan", 4, &[28]).svc("CR").audio(A::Aac, Some("2.0")),
        ep("Foundation.2021.S02E01.2160p.ATVP.WEB-DL.DDP5.1.Atmos.HDR10+.H.265-GRP.mkv", "Foundation", 2, &[1]).year(2021).hdr(&[Hdr::Hdr10Plus]),
        ep("Top.Gear.S33E01.1080p.iP.WEB-DL.AAC2.0.H.264-GRP.mkv", "Top Gear", 33, &[1]).svc("iP"),
        ep("Taskmaster.S15E01.1080p.ALL4.WEB-DL.AAC2.0.H.264-GRP.mkv", "Taskmaster", 15, &[1]).svc("ALL4"),
        ep("Planet.Earth.II.S01E01.Islands.2160p.UHD.BluRay.x265.HDR.DTS-HD.MA.5.1-GRP.mkv", "Planet Earth II", 1, &[1])
            .ep_title("Islands").res(2160).audio(A::DtsHdMa, Some("5.1")).group("GRP"),
        ep("Seinfeld.S01E01.DVDRip.XviD-GRP.avi", "Seinfeld", 1, &[1]).src(S::Dvd).vc(V::Xvid).ext("avi"),
        ep("Show.S01E01.1080i.HDTV.MPEG2-GRP.ts", "Show", 1, &[1]).res(1080).vc(V::Mpeg2).ext("ts"),
        ep("Some.Show.S01E01.REPACK.720p.HDTV.x264-GRP.mkv", "Some Show", 1, &[1]).repack(),
        ep("Some.Show.S01E01.PROPER.720p.HDTV.x264-GRP.mkv", "Some Show", 1, &[1]).proper(),
        ep("The.Expanse.S01E01.Dulcinea.1080p.BluRay.x265.10bit.DDP5.1-RARBG.mkv", "The Expanse", 1, &[1]).bits(10).group("RARBG"),
        ep("Shows\\Friends\\Season 1\\Friends.S01E01.720p.mkv", "Friends", 1, &[1]).res(720),
        // ---------------- multi-episode ----------------
        ep("Show.Name.S01E01E02.720p.HDTV.x264-GRP.mkv", "Show Name", 1, &[1, 2]),
        ep("Show.Name.S01E01-E03.720p.HDTV.x264-GRP.mkv", "Show Name", 1, &[1, 2, 3]),
        ep("Show Name 1x01-02 - Titles.avi", "Show Name", 1, &[1, 2]).ep_title("Titles"),
        ep("Show.Name.S02E03E04E05.1080p.WEB-DL-GRP.mkv", "Show Name", 2, &[3, 4, 5]),
        ep("Show Name - S01E01-E02 - Two Parter [WEBDL-1080p].mkv", "Show Name", 1, &[1, 2]).ep_title("Two Parter"),
        ep("Show.Name.S01E05-06.720p.HDTV.mkv", "Show Name", 1, &[5, 6]),
        ep("Show.Name.S01E10-1080p.WEB.x264-GRP.mkv", "Show Name", 1, &[10]).res(1080),
        ep("The Show 3x07.avi", "The Show", 3, &[7]),
        ep("Friends - 3x05 - The One With the Football.avi", "Friends", 3, &[5]).ep_title("The One With the Football"),
        ep("Show.Name.S01E01.720p.mkv", "Show Name", 1, &[1]).no_year(),
        // ---------------- P2P movies ----------------
        movie("The.Matrix.1999.1080p.BluRay.x264-SPARKS.mkv", "The Matrix", 1999).src(S::BluRay).group("SPARKS").res(1080).vc(V::H264),
        movie("Inception.2010.1080p.BluRay.DTS.x264-CtrlHD.mkv", "Inception", 2010).audio(A::Dts, None).group("CtrlHD"),
        movie("Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.Atmos.DV.HDR10+.H.265-FLUX.mkv", "Dune Part Two", 2024)
            .res(2160).src(S::WebDl).atmos(A::Eac3, Some("5.1")).hdr(&[Hdr::DolbyVision, Hdr::Hdr10Plus]).vc(V::H265).group("FLUX"),
        movie("Oppenheimer.2023.1080p.BluRay.REMUX.AVC.DTS-HD.MA.5.1-FGT.mkv", "Oppenheimer", 2023).src(S::Remux).vc(V::H264).audio(A::DtsHdMa, Some("5.1")).group("FGT"),
        movie("The.Batman.2022.2160p.UHD.BluRay.x265.10bit.HDR.TrueHD.Atmos.7.1-GRP.mkv", "The Batman", 2022)
            .res(2160).bits(10).hdr(&[Hdr::Hdr]).atmos(A::TrueHd, Some("7.1")),
        movie("Parasite.2019.KOREAN.1080p.BluRay.x264-GRP.mkv", "Parasite", 2019).langs(&["ko"]),
        movie("Avatar.The.Way.of.Water.2022.1080p.AMZN.WEB-DL.DDP5.1.Atmos.H.264-GRP.mkv", "Avatar The Way of Water", 2022).svc("AMZN"),
        movie("Blade.Runner.1982.The.Final.Cut.2007.1080p.BluRay.x264-GRP.mkv", "Blade Runner", 1982).edition("Final Cut"),
        movie("Das.Boot.1981.Directors.Cut.1080p.BluRay.x264-GRP.mkv", "Das Boot", 1981).edition("Director's Cut"),
        movie("Apocalypse.Now.1979.Final.Cut.1080p.BluRay.x264-GRP.mkv", "Apocalypse Now", 1979).edition("Final Cut"),
        movie("Movie.Name.2019.720p.BRRip.XviD.AC3-EVO.mkv", "Movie Name", 2019).src(S::BluRay).vc(V::Xvid).audio(A::Ac3, None).group("EVO"),
        movie("Movie.Name.2019.DVDRip.XviD-GRP.avi", "Movie Name", 2019).src(S::Dvd).ext("avi"),
        movie("Spider-Man.No.Way.Home.2021.1080p.WEB-DL.DDP5.1.Atmos.x264-GRP.mkv", "Spider-Man No Way Home", 2021),
        movie("Spider-Man: Into the Spider-Verse (2018) [1080p] [BluRay].mkv", "Spider-Man: Into the Spider-Verse", 2018).res(1080).src(S::BluRay),
        movie("Wonder.Woman.1984.2020.1080p.WEB-DL.DD5.1.H.264-GRP.mkv", "Wonder Woman 1984", 2020),
        movie("2001.A.Space.Odyssey.1968.1080p.BluRay.x264-GRP.mkv", "2001 A Space Odyssey", 1968),
        movie("1917.2019.1080p.BluRay.x264-GRP.mkv", "1917", 2019),
        movie("Blade.Runner.2049.2017.1080p.BluRay.x264-GRP.mkv", "Blade Runner 2049", 2017),
        movie("Fight.Club.1999.REMASTERED.1080p.BluRay.x264-GRP.mkv", "Fight Club", 1999).edition("Remastered"),
        movie("The.Lord.of.the.Rings.The.Fellowship.of.the.Ring.2001.EXTENDED.1080p.BluRay.x264-GRP.mkv", "The Lord of the Rings The Fellowship of the Ring", 2001).edition("Extended"),
        movie("Seven.Samurai.1954.Criterion.1080p.BluRay.x264-GRP.mkv", "Seven Samurai", 1954).edition("Criterion"),
        movie("Movie.Title.2020.PROPER.1080p.WEB-DL.x264-GRP.mkv", "Movie Title", 2020).proper(),
        movie("Movie.Title.2020.REPACK.1080p.BluRay.x264-GRP.mkv", "Movie Title", 2020).repack(),
        movie("Charlottes.Web.2006.1080p.BluRay.x264-GRP.mkv", "Charlottes Web", 2006),
        movie("Avengers.Endgame.2019.IMAX.2160p.WEB-DL.DDP5.1.Atmos.HDR.HEVC-GRP.mkv", "Avengers Endgame", 2019).edition("IMAX").vc(V::H265).hdr(&[Hdr::Hdr]).group("GRP"),
        movie("Nobody.2021.1080p.WEB-DL.H264.AC3-EVO.mkv", "Nobody", 2021).audio(A::Ac3, None).group("EVO"),
        movie("Titanic.1997.720p.BluRay.x264.YIFY.mp4", "Titanic", 1997).ext("mp4").res(720),
        movie("Everything.Everywhere.All.at.Once.2022.1080p.BluRay.DDP7.1.x265.10bit-GRP.mkv", "Everything Everywhere All at Once", 2022).audio(A::Eac3, Some("7.1")).bits(10).group("GRP"),
        movie("Movie.Name.2020.UHD.BluRay.2160p.HEVC.DV.TrueHD.7.1-GRP.mkv", "Movie Name", 2020).res(2160).hdr(&[Hdr::DolbyVision]).audio(A::TrueHd, Some("7.1")),
        movie("Movie.2018.1080p.BluRay.10bit.x265.mkv", "Movie", 2018).bits(10),
        movie("Movie.1995.1920x1080.BluRay.x264.mkv", "Movie", 1995).res(1080),
        movie("Movie.Name.2020.1080p.WEB-DL.DUAL.x264-GRP.mkv", "Movie Name", 2020).dual(),
        movie("Movie.Name.2020.MULTi.1080p.BluRay.x264-GRP.mkv", "Movie Name", 2020).langs(&["multi"]),
        movie("Film.2019.TRUEFRENCH.1080p.WEB.H264-GRP.mkv", "Film", 2019).langs(&["fr"]),
        movie("Mission.Impossible.Dead.Reckoning.Part.One.2023.1080p.WEB-DL.DDP5.1.Atmos.H.264-GRP.mkv", "Mission Impossible Dead Reckoning Part One", 2023),
        movie("The.Hunt.for.Red.October.1990.720p.BluRay.DTS.x264-GRP.mkv", "The Hunt for Red October", 1990).audio(A::Dts, None),
        movie("Se7en.1995.1080p.BluRay.x264-GRP.mkv", "Se7en", 1995),
        movie("Mad.Max.Fury.Road.2015.1080p.MAX.WEB-DL.DD5.1.H.264-GRP.mkv", "Mad Max Fury Road", 2015).svc("MAX"),
        movie("Joker.2019.2160p.WEB-DL.DDP5.1.Atmos.HDR10.H265-GRP.mkv", "Joker", 2019).hdr(&[Hdr::Hdr10]).vc(V::H265),
        movie("Heat.1995.Remastered.1080p.BluRay.x265.HEVC.DDP5.1-GRP.mkv", "Heat", 1995).edition("Remastered"),
        movie("/mnt/data/Movies/Heat.1995.1080p.BluRay.x264-GRP.mkv", "Heat", 1995),
        // ---------------- non-English ----------------
        movie("Amélie (2001)/Amélie.2001.1080p.BluRay.x264-GRP.mkv", "Amélie", 2001),
        movie("千と千尋の神隠し (2001) [1080p].mkv", "千と千尋の神隠し", 2001).res(1080),
        movie("La.Haine.1995.FRENCH.1080p.BluRay.x264-GRP.mkv", "La Haine", 1995).langs(&["fr"]),
        movie("Das Leben der Anderen (2006) GERMAN 1080p BluRay x264.mkv", "Das Leben der Anderen", 2006).langs(&["de"]),
        movie("Léon.The.Professional.1994.1080p.BluRay.x264-GRP.mkv", "Léon The Professional", 1994),
        movie("Oldboy.2003.KOREAN.720p.BluRay.x264-GRP.mkv", "Oldboy", 2003).langs(&["ko"]),
        movie("Cidade.de.Deus.2002.1080p.BluRay.x264-GRP.mkv", "Cidade de Deus", 2002),
        // ---------------- Sonarr / Radarr renamed ----------------
        ep("tvs/Two and a Half Men/Season 1/Two and a Half Men (2003) - S01E01 - Pilot Most Chicks Wont Eat Veal [WEBDL-1080p Proper][EAC3 2.0][x264]-TrollHD.mkv", "Two and a Half Men", 1, &[1])
            .year(2003).ep_title("Pilot Most Chicks Wont Eat Veal").src(S::WebDl).res(1080).proper().audio(A::Eac3, Some("2.0")).vc(V::H264).group("TrollHD"),
        ep("Never Mind the Buzzcocks (2021) - S04E03 - Mel B Alex James Julian Clary Sister Bliss [WEBDL-1080p][EAC3 5.1][h264]-EDITH.mkv", "Never Mind the Buzzcocks", 4, &[3])
            .year(2021).ep_title("Mel B Alex James Julian Clary Sister Bliss").audio(A::Eac3, Some("5.1")).vc(V::H264).group("EDITH"),
        ep("Breaking Bad (2008) - S05E14 - Ozymandias [Bluray-1080p][AC3 5.1][x264]-GRP.mkv", "Breaking Bad", 5, &[14]).year(2008).src(S::BluRay).audio(A::Ac3, Some("5.1")),
        ep("The Boys (2019) - S03E01 - Payback [AMZN WEBDL-2160p][EAC3 5.1][h265]-FLUX.mkv", "The Boys", 3, &[1]).ep_title("Payback").svc("AMZN").res(2160).vc(V::H265).group("FLUX"),
        ep("Marvel's Agents of S.H.I.E.L.D. (2013) - S01E01 - Pilot [HDTV-720p][AAC 2.0][x264]-GRP.mkv", "Marvel's Agents of S.H.I.E.L.D.", 1, &[1])
            .year(2013).ep_title("Pilot").src(S::HdTv).res(720).audio(A::Aac, Some("2.0")),
        movie("Movies/Dune (2021)/Dune (2021) [Bluray-2160p][HDR10][DTS-HD MA 5.1][x265]-GRP.mkv", "Dune", 2021).src(S::BluRay).res(2160).hdr(&[Hdr::Hdr10]).audio(A::DtsHdMa, Some("5.1")).vc(V::H265),
        movie("Movies/Everything Everywhere All at Once (2022)/Everything Everywhere All at Once (2022) Bluray-1080p.mkv", "Everything Everywhere All at Once", 2022).src(S::BluRay).res(1080),
        movie("Movies/Joker (2019)/Joker (2019) WEBDL-1080p Proper.mkv", "Joker", 2019).src(S::WebDl).proper(),
        movie("Movies/Inception (2010)/Inception (2010) [Bluray-1080p][DTS 5.1][x264]-GRP.mkv", "Inception", 2010).audio(A::Dts, Some("5.1")).group("GRP"),
        movie("Mad Max Fury Road (2015) [Bluray-2160p Remux][HDR10][TrueHD Atmos 7.1][x265]-GRP.mkv", "Mad Max Fury Road", 2015).src(S::Remux).res(2160).atmos(A::TrueHd, Some("7.1")),
        movie("Blade Runner 2049 (2017)/Blade Runner 2049 (2017) Bluray-1080p.mkv", "Blade Runner 2049", 2017),
        movie("1917 (2019)/1917 (2019) Bluray-2160p Remux.mkv", "1917", 2019).src(S::Remux).res(2160),
        movie("2001 A Space Odyssey (1968)/2001 A Space Odyssey (1968) Bluray-1080p.mkv", "2001 A Space Odyssey", 1968),
        movie("(500) Days of Summer (2009).mkv", "(500) Days of Summer", 2009),
        movie("Spider-Man Homecoming (2017) {imdb-tt2250912} [Bluray-1080p].mkv", "Spider-Man Homecoming", 2017),
        ep("Show Name (2020)/Season 01/Show Name (2020) - s01e02 - Title.mkv", "Show Name", 1, &[2]).ep_title("Title").year(2020),
        // ---------------- anime ----------------
        c("misc/anime/[Erai-raws] Akatsuki no Yona - 01 ~ 24 [1080p CR WEB-DL AVC AAC][MultiSub]/[Erai-raws] Akatsuki no Yona - 11 [1080p CR WEB-DL AVC AAC][MultiSub][5879D70E].mkv", Episode, "Akatsuki no Yona")
            .abs(11).no_season().eps(&[]).group("Erai-raws").crc("5879D70E").res(1080).svc("CR").src(S::WebDl).vc(V::H264).audio(A::Aac, None).msub().no_ep_title(),
        c("[SubsPlease] Sousou no Frieren - 12 (1080p) [A1B2C3D4].mkv", Episode, "Sousou no Frieren").abs(12).group("SubsPlease").crc("A1B2C3D4").res(1080),
        c("[HorribleSubs] One Piece - 594 [720p].mkv", Episode, "One Piece").abs(594).group("HorribleSubs").res(720),
        c("misc/anime/One Piece/One Piece - 0594.mkv", Episode, "One Piece").abs(594).no_group(),
        c("[Anime Time] Dragon Ball Z Kai - 092 [BD][1080p][HEVC 10bit x265][Dual Audio][Multi-Sub].mkv", Episode, "Dragon Ball Z Kai")
            .abs(92).group("Anime Time").src(S::BluRay).res(1080).vc(V::H265).bits(10).dual().msub(),
        c("Naruto Shippuuden/Naruto Shippuuden - 028.mkv", Episode, "Naruto Shippuuden").abs(28),
        ep("[Judas] Hunter x Hunter (2011) - S01E072.mkv", "Hunter x Hunter", 1, &[72]).year(2011).group("Judas"),
        c("[Coalgirls] Fullmetal Alchemist Brotherhood - 64 (1280x720 Blu-ray FLAC) [ABCDEF12].mkv", Episode, "Fullmetal Alchemist Brotherhood")
            .abs(64).res(720).src(S::BluRay).audio(A::Flac, None).crc("ABCDEF12").group("Coalgirls"),
        c("[Kametsu] Attack on Titan - 25v2 [1080p BD HEVC FLAC][ABCDEF12].mkv", Episode, "Attack on Titan").abs(25).ver(2).src(S::BluRay).vc(V::H265),
        c("[Group] Show Title - 05 [WEB 1080p x264 AAC].mkv", Episode, "Show Title").abs(5).src(S::WebDl).group("Group"),
        c("[ASW] Spy x Family - 07 [1080p HEVC x265 10Bit][AAC].mkv", Episode, "Spy x Family").abs(7).bits(10).group("ASW"),
        c("[GJM] Kimetsu no Yaiba - 26 (BD 1080p) [12345678].mkv", Episode, "Kimetsu no Yaiba").abs(26).no_crc().src(S::BluRay),
        c("Fullmetal Alchemist Brotherhood OVA 01 [BD 1080p].mkv", Episode, "Fullmetal Alchemist Brotherhood").special().season(0).eps(&[1]),
        c("[SubsPlease] Jujutsu Kaisen S2 - 05 (1080p) [ABCDEF12].mkv", Episode, "Jujutsu Kaisen").season(2).abs(5),
        c("Detective Conan S19 - [0724-0762]/Detective Conan - 0749.mkv", Episode, "Detective Conan").season(19).abs(749).eps(&[]),
        c("misc/anime/pokemon S00/Movie 01  Mewtwo Strikes Back [BluRay] S00E01.mkv", Episode, "pokemon")
            .season(0).eps(&[1]).special().src(S::BluRay).ep_title("Movie 01 Mewtwo Strikes Back"),
        c("Berserk.E06.1080p.BluRay.x264-HAiKU.mkv", Episode, "Berserk").no_season().eps(&[6]).group("HAiKU").src(S::BluRay),
        c("[Erai-raws] Kaiju No. 8 - 05 [1080p][HEVC][Multiple Subtitle].mkv", Episode, "Kaiju No. 8").abs(5).vc(V::H265),
        c("[SubsPlease] 86 - Eighty Six - 11 (1080p) [ABCDEF12].mkv", Episode, "86 - Eighty Six").abs(11),
        c("One.Piece.E1003.1080p.WEB.h264-GRP.mkv", Episode, "One Piece").eps(&[1003]).no_season(),
        c("[Judas] Bleach - 366 [1080p][HEVC x265 10bit][Multi-Subs].mkv", Episode, "Bleach").abs(366).msub().bits(10),
        // ---------------- daily shows ----------------
        c("The.Daily.Show.2024.03.15.Jane.Doe.1080p.WEB.h264-EDITH.mkv", Episode, "The Daily Show").air(2024, 3, 15).no_year().ep_title("Jane Doe").src(S::WebDl).group("EDITH").eps(&[]),
        c("Stephen.Colbert.2023.11.02.Guest.Name.720p.HDTV.x264-SORNY.mkv", Episode, "Stephen Colbert").air(2023, 11, 2).ep_title("Guest Name"),
        c("Jimmy Kimmel Live - 2024-03-15 - Guest Name [WEBDL-1080p][EAC3 2.0][h264]-EDITH.mkv", Episode, "Jimmy Kimmel Live").air(2024, 3, 15).ep_title("Guest Name").src(S::WebDl),
        c("Late.Night.with.Seth.Meyers.2022.05.12.720p.WEB.h264-BAE.mkv", Episode, "Late Night with Seth Meyers").air(2022, 5, 12).no_ep_title(),
        c("Show.15.03.2024.720p.HDTV.x264-GRP.mkv", Episode, "Show").air(2024, 3, 15),
        c("Talk Shows/The Tonight Show Starring Jimmy Fallon/Season 11/The.Tonight.Show.Starring.Jimmy.Fallon.2024.01.31.Tom.Hanks.1080p.WEB.h264-EDITH.mkv", Episode, "The Tonight Show Starring Jimmy Fallon")
            .air(2024, 1, 31).season(11).ep_title("Tom Hanks"),
        // ---------------- folder context ----------------
        ep("Vikings S01-S06 (2013-)/Vikings S05E08 The Joke.mp4", "Vikings", 5, &[8]).year(2013).ep_title("The Joke").ext("mp4"),
        ep("House Of The Dragon (2022) Season 1 S01 (1080p BluRay x265 HEVC 10bit AAC 7.1 Vyndros)/House.of.the.Dragon.S01E03.mkv", "House Of The Dragon", 1, &[3])
            .year(2022).res(1080).src(S::BluRay).vc(V::H265).bits(10).audio(A::Aac, Some("7.1")).group("Vyndros"),
        ep("tvs/Two and a Half Men/Season 1/S01E02.mkv", "Two and a Half Men", 1, &[2]),
        ep("Show Name/Season 02/Episode 05.mkv", "Show Name", 2, &[5]),
        ep("Breaking Bad/Specials/Good Cop Bad Cop.mkv", "Breaking Bad", 0, &[]).special(),
        ep("Shows/Chernobyl/Season 1/Chernobyl.S01E01.1080p.mkv", "Chernobyl", 1, &[1]),
        ep("Downloads/The.Office.US.S02.720p.WEB-DL.DD5.1.H.264-NTb/The.Office.US.S02E01.720p.WEB-DL.DD5.1.H.264-NTb.mkv", "The Office US", 2, &[1]).group("NTb"),
        movie("Movies/Inception (2010)/inception.mkv", "Inception", 2010),
        movie("Movies/Blade Runner 2049 (2017)/blade.runner.2049.mkv", "Blade Runner 2049", 2017),
        ep("The.Wire.S01-S05.1080p.BluRay.x264-GRP/The.Wire.S02E03.mkv", "The Wire", 2, &[3]),
        ep("Show/Season.3/Show.E04.mkv", "Show", 3, &[4]),
        ep("Seinfeld/Season 9/The Finale.mkv", "Seinfeld", 9, &[]).ep_title("The Finale"),
        ep("Some Show/Season 1/01 - Pilot.mkv", "Some Show", 1, &[1]).ep_title("Pilot"),
        // ---------------- extras ----------------
        c("Sample/sample.mkv", Extra, "sample"),
        c("Movie.2019.1080p.BluRay.x264-GRP/Sample/movie-sample.mkv", Extra, "movie-sample"),
        c("Movies/Inception (2010)/Extras/Making Of.mkv", Extra, "Making Of"),
        c("Movies/Inception (2010)/Trailers/Inception Trailer.mkv", Extra, "Inception Trailer"),
        c("Movies/Inception (2010)/Inception (2010)-trailer.mp4", Extra, "Inception").year(2010),
        c("Movies/Inception (2010)/Behind The Scenes/Featurette 1.mkv", Extra, "Featurette 1"),
        c("sample.mkv", Extra, "sample").ext("mkv"),
        c("Movie.Name.2019.1080p.BluRay.x264-GRP-sample.mkv", Extra, "Movie Name"),
        c("Trailer.Park.Boys.S01E01.720p.HDTV.x264-GRP.mkv", Episode, "Trailer Park Boys").season(1),
        c("Show.S01E02.The.Interview.720p.HDTV.x264-GRP.mkv", Episode, "Show").ep_title("The Interview"),
        // ---------------- garbage ----------------
        c("", Unknown, ""),
        c("   ", Unknown, ""),
        c("/", Unknown, ""),
        c("no_extension", Unknown, "no extension").ext_none(),
        c(".mkv", Unknown, "").ext("mkv"),
        c("movie.mkv", Movie, "movie"),
        c("README", Unknown, "README"),
        c("1080p.mkv", Unknown, "").res(1080),
        ep("S01E02.mkv", "", 1, &[2]),
        ep("Season 01/Episode 05.mkv", "", 1, &[5]),
        c("a/b/c/d/e.mkv", Movie, "e"),
        c("The.Matrix.1999.1080p.BluRay.x264-GRP", Movie, "The Matrix").year(1999).ext_none(),
        // Leftovers the title used to keep: resolution, subtitle and censorship notes, season tails.
        ep("Coffee Prince 450p/Coffee Prince 450p E01.mkv", "Coffee Prince", 0, &[1]).no_season(),
        ep("Bad Guys 2 - Vile City - English subtitles/Bad Guys 2 - Vile City E01.mkv", "Bad Guys 2 - Vile City", 0, &[1]).no_season(),
        c("Strongest Deliveryman - English subtitles/Strongest Deliveryman - 01.mkv", Episode, "Strongest Deliveryman").abs(1),
        ep("Queen Woo Censored/Queen Woo Censored E03.mkv", "Queen Woo", 0, &[3]).no_season(),
        c("Golden Kamuy 3rd Season/Golden Kamuy 3rd Season - 03.mkv", Episode, "Golden Kamuy").season(3).abs(3),
        c("Golden Kamuy 3rd Season/Golden Kamuy 3rd Season.mkv", Episode, "Golden Kamuy").season(3),
        c("Hiyokko Week 13 (2017).mkv", Episode, "Hiyokko").year(2017).abs(13),
        c("Movies/Chinese] (2004).mkv", Movie, "Chinese").year(2004),
        c("Kamen Rider Black 37 (US.mkv", Movie, "Kamen Rider Black 37"),
        c("Nightbreed 1990 DC.mkv", Movie, "Nightbreed").year(1990),
        c("Nightbreed (1989) DC.mkv", Movie, "Nightbreed").year(1989),
        // Episodes that are named like movies.
        c("Oshin/Oshin 068.mkv", Episode, "Oshin").abs(68),
        c("Oshin 068.mkv", Episode, "Oshin").abs(68),
        c("Gto/Gto SP01.mkv", Episode, "Gto").season(0).eps(&[1]).special(),
        c("夏空-なつぞら-/夏空-なつぞら- 第11週「なつよ、アニメーターは君だ」#064.mkv", Episode, "夏空-なつぞら").abs(64).ep_title("なつよ、アニメーターは君だ"),
        c("Family Outing/090412 SBS Family Outing Ep. 43 - Kim Won-hee.mkv", Episode, "Family Outing").abs(43).air(2009, 4, 12).ep_title("Kim Won-hee"),
        c("공주의 남자 스페셜 110815.mkv", Episode, "공주의 남자").special().air(2011, 8, 15),
        // Discs: the folder above is the film; only the first part of each title set is the film.
        movie("Movies/Die neun Pforten (1999)/VIDEO_TS/VTS_12_1.VOB", "Die neun Pforten", 1999),
        movie("Movies/Die neun Pforten (1999)/VIDEO_TS/VTS_01_1.VOB", "Die neun Pforten", 1999),
        c("Movies/Die neun Pforten (1999)/VIDEO_TS/VTS_01_2.VOB", Extra, "Die neun Pforten"),
        c("Movies/Die neun Pforten (1999)/VIDEO_TS/VTS_01_0.VOB", Extra, "Die neun Pforten"),
        c("Movies/Die neun Pforten (1999)/VIDEO_TS/VIDEO_TS.VOB", Extra, "Die neun Pforten"),
        movie("Movies/Heat (1995)/BDMV/STREAM/00001.m2ts", "Heat", 1995),
        movie("Movies/Heat (1995)/STREAM/00000.m2ts", "Heat", 1995),
        movie("Movies/Top 250/Alien (1979)/STREAM/00003.m2ts", "Alien", 1979),
        movie("Movies/Heat (1995)/VTS_01_1.VOB", "Heat", 1995),
        c("Movies/Heat (1995)/VTS_01_2.VOB", Extra, "Heat"),
        // Already-clean titles are left alone.
        movie("Wonder Woman 1984 (2020).mkv", "Wonder Woman 1984", 2020),
        c("....", Unknown, ""),
    ]
}

impl Case {
    fn ext_none(mut self) -> Self {
        self.ext = Some(None);
        self
    }
}

#[test]
fn table_of_real_world_paths() {
    let cases = cases();
    assert!(
        cases.len() >= 120,
        "need at least 120 cases, have {}",
        cases.len()
    );
    let mut failures = Vec::new();
    for case in &cases {
        let r = parse(case.path);
        let mut errs = Vec::new();
        check(case, &r, &mut errs);
        if !errs.is_empty() {
            failures.push(format!("{:?}\n{}", case.path, errs.join("\n")));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases failed:\n\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n\n")
    );
}

#[test]
fn normalize_title_table() {
    let t = [
        ("The Office (US)", "office us"),
        ("The.Office.US", "office us"),
        (
            "Marvel's Agents of S.H.I.E.L.D.",
            "marvels agents of shield",
        ),
        ("Marvels Agents of S H I E L D", "marvels agents of shield"),
        ("Law & Order", "law and order"),
        ("Law and Order", "law and order"),
        ("A Space Odyssey", "space odyssey"),
        ("An Education", "education"),
        ("The", "the"),
        (
            "Spider-Man: Into the Spider-Verse",
            "spider man into the spider verse",
        ),
        ("Amélie", "amelie"),
        ("  Lots   of   space  ", "lots of space"),
        ("9-1-1", "9 1 1"),
        ("The 100", "100"),
        ("Hunter x Hunter", "hunter x hunter"),
        ("Mr. Robot", "mr robot"),
        ("千と千尋の神隠し", "千と千尋の神隠し"),
        ("", ""),
        ("!!!", ""),
        ("Wall-E", "wall e"),
    ];
    for (input, want) in t {
        assert_eq!(normalize_title(input), want, "input {input:?}");
    }
    assert_eq!(
        normalize_title("The Office (US)"),
        normalize_title("The.Office.US")
    );
}

#[test]
fn never_panics_on_odd_input() {
    let frags = [
        "",
        " ",
        ".",
        "..",
        "-",
        "--",
        "[",
        "]",
        "[]",
        "()",
        "(",
        ")",
        "{",
        "}",
        "/",
        "\\",
        "S",
        "E",
        "S01",
        "E01",
        "S01E01",
        "S99E9999",
        "1x01",
        "99x999",
        "2019",
        "1900",
        "2035",
        "9999",
        "0000",
        "1080p",
        "720",
        "x264",
        "H.264",
        "DD5.1",
        "DDP",
        "DTS-HD",
        "DTS",
        "DTS-X",
        "HDR10+",
        "DV",
        "WEB-DL",
        "WEB",
        "BD",
        "BluRay",
        "REMUX",
        "-GROUP",
        "[Group]",
        "[5879D70E]",
        "(2019)",
        "OVA",
        "OVA 99",
        "- 05",
        " - ",
        "v2",
        "05v2",
        "ñ",
        "é",
        "日本語",
        "🎬",
        "\u{0}",
        "\u{200b}",
        "a\u{301}",
        "Ä",
        "ß",
        "İ",
        "\t",
        "\n",
        "  ",
        "..",
        "~",
        "S01-S06",
        "Season 1",
        "Season",
        "Specials",
        "2024.03.15",
        "15.03.2024",
        "99.99.2024",
        "00.00.0000",
        "E1-E999",
        "S01E01-E0",
        "S01E01-",
        "E",
        "ep",
        "Episode",
        "[[[",
        "]]]",
        "((",
        "))",
        "mkv",
        ".mkv",
        "Sample",
        "trailer",
        "AAC",
        "AAC2.0",
        "TrueHD",
        "Atmos",
        "10bit",
        "Hi10P",
        "MULTi",
        "GERMAN",
        "NF",
        "CR",
        "iP",
    ];
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let seps = ["", ".", " ", "-", "_", "/", " - ", "]["];
    let mut count = 0;
    for _ in 0..600 {
        let n = (next() % 9) as usize + 1;
        let mut s = String::new();
        for _ in 0..n {
            s.push_str(frags[(next() % frags.len() as u64) as usize]);
            s.push_str(seps[(next() % seps.len() as u64) as usize]);
        }
        if next() % 3 == 0 {
            s.push_str(".mkv");
        }
        let r = parse(&s);
        let _ = normalize_title(&r.title);
        let _ = normalize_title(&s);
        count += 1;
    }
    for f in frags {
        let _ = parse(f);
        let _ = parse(&f.repeat(50));
    }
    let long = "a.".repeat(5000) + "S01E01-E300.1080p.mkv";
    let _ = parse(&long);
    let _ = parse(&"/".repeat(10_000));
    let _ = parse(&"[".repeat(10_000));
    assert_eq!(count, 600);
}

#[test]
fn release_round_trips_through_serde() {
    let r = parse("Show.S01E01E02.2160p.NF.WEB-DL.DDP5.1.Atmos.DV.HDR10+.H.265-FLUX.mkv");
    let json = serde_json::to_string(&r).unwrap();
    let back: Release = serde_json::from_str(&json).unwrap();
    assert_eq!(back, r);
}

#[test]
fn edition_comes_from_the_folder_name_too() {
    for (path, want) in [
        (
            "Movies/Blade Runner (1982) {edition-Final Cut}/Blade Runner (1982).mkv",
            Some("Final Cut"),
        ),
        (
            "Movies/Blade.Runner.1982.Directors.Cut.1080p.BluRay.x264-GRP/blade.runner.mkv",
            Some("Director's Cut"),
        ),
        (
            "Movies/Alien (1979) Extended Edition/Alien (1979) 1080p.mkv",
            Some("Extended"),
        ),
        ("Movies/Heat (1995) [IMAX]/Heat (1995).mkv", Some("IMAX")),
        (
            "Movies/Heat (1995)/Heat (1995) - Theatrical Cut.mkv",
            Some("Theatrical"),
        ),
        ("Movies/Heat (1995)/Heat (1995).mkv", None),
    ] {
        assert_eq!(parse(path).edition.as_deref(), want, "{path}");
    }
}

#[test]
fn pack_labels_are_not_part_of_the_show_name() {
    for (p, t) in [
        (
            "__all__/Vikings Complete Series Mp4 1080p/Vikings S01E01.mp4",
            "Vikings",
        ),
        (
            "shows/Bones Complete Series/Season 1/Bones S01E01.mkv",
            "Bones",
        ),
        (
            "shows/Friends - The Complete Series (1994-2004)/Season 2/Friends S02E03.mkv",
            "Friends",
        ),
    ] {
        assert_eq!(parse(p).title, t, "{p}");
    }
}

#[test]
fn files_named_by_tools_take_the_folder_title() {
    let r = tachyon_release_parser::parse(
        "movies/Play.Dead.2025.1080P.BLURAY.X264-WATCHABLE/watchable-playdead2025-1080.mkv",
    );
    assert_eq!((r.title.as_str(), r.year), ("Play Dead", Some(2025)));
    let r = tachyon_release_parser::parse("movies/Slither (2006)/00000.m2ts");
    assert_eq!((r.title.as_str(), r.year), ("Slither", Some(2006)));
    let r = tachyon_release_parser::parse("movies/www UIndex org - Money Heist The Phenomenon 2020 1080p MultiAudio NF WEB-DL DDP5 1 H 264-maez/1dd5bd8e33944e4ba2c273aafd4cb12b.mkv");
    assert_eq!(
        (r.title.as_str(), r.year),
        ("Money Heist The Phenomenon", Some(2020))
    );
    // a real one-word title stays
    let r = tachyon_release_parser::parse("movies/Films 2020/Tenet (2020).mkv");
    assert_eq!(r.title, "Tenet");
}

/// A release site's address in front of the name ("www.1TamilMV.de - Title") is not part of the
/// title, whatever the site's domain ending this week. Real file names from a library.
#[test]
fn a_leading_release_site_address_is_not_part_of_the_title() {
    let cases = [
        (
            "movies/A Deadly Affair The Pamela Smart Story (2026) HQ HDRip - 720p - x264 - [Tam + Tel + Hin + Eng] - (DD+5.1 - 192Kbps) - 950MB - ESub/www.1TamilMV.de - A Deadly Affair The Pamela Smart Story (2026) HQ HDRip - 720p - x264 - [Tam + Tel + Hin + Eng] - (DD+5.1 - 192Kbps) - 950MB - ESub.mkv",
            "A Deadly Affair The Pamela Smart Story",
            Some(2026),
        ),
        (
            "www.1TamilMV.cz - Heart Beat (2024) S01 EP01 - 720p - HQ HDRip.mkv",
            "Heart Beat",
            Some(2024),
        ),
        (
            "www.1TamilMV.tax - Heart Beat (2024) S01 EP02 - 720p.mkv",
            "Heart Beat",
            Some(2024),
        ),
        (
            "www 1TamilMV cards - Sshhh (2023) S01 EP01 - 1080p.mkv",
            "Sshhh",
            Some(2023),
        ),
        (
            "www.TamilBlasters.durban - Sshhh (2023) S01E02 1080p.mkv",
            "Sshhh",
            Some(2023),
        ),
    ];
    for (path, title, year) in cases {
        let r = parse(path);
        assert_eq!(r.title, title, "{path}");
        assert_eq!(r.year, year, "{path}");
    }
    // Two episodes from differently-ended addresses of the same site are the same show.
    assert_eq!(
        normalize_title(&parse("www.1TamilMV.cz - Heart Beat (2024) S01 EP01.mkv").title),
        normalize_title(&parse("www.1TamilMV.yt - Heart Beat (2024) S01 EP03.mkv").title),
    );
    // Titles that only look a little like it are left alone.
    assert_eq!(parse("Wwe Raw 2024 01 08 720p.mkv").title, "Wwe Raw");
    assert_eq!(
        parse("Ewww That's Growth (2020).mkv").title,
        "Ewww That's Growth"
    );
}
