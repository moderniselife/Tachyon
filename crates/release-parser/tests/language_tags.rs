//! Language tags in release names and folders: which language the audio is in, and the words
//! that name a subtitle language or a dub instead.

use tachyon_release_parser::parse;

fn langs(p: &str) -> Vec<String> {
    parse(p).languages
}

#[test]
fn audio_language_tags() {
    assert_eq!(langs("Film.2019.KOREAN.1080p.WEB.H264-GRP.mkv"), ["ko"]);
    assert_eq!(
        langs("Film.2019.JAPANESE.1080p.BluRay.x264-GRP.mkv"),
        ["ja"]
    );
    assert_eq!(langs("Film.2019.iTALiAN.1080p.BluRay.x264-GRP.mkv"), ["it"]);
    assert_eq!(langs("Film.2019.ITA.1080p.BluRay.x264-GRP.mkv"), ["it"]);
    assert_eq!(
        langs("Film.2019.GERMAN.DL.1080p.BluRay.x264-GRP.mkv"),
        ["de"]
    );
    assert_eq!(langs("Film.2019.GER.1080p.BluRay.x264-GRP.mkv"), ["de"]);
    assert_eq!(
        langs("Film.2019.TRUEFRENCH.1080p.BluRay.x264-GRP.mkv"),
        ["fr"]
    );
    assert_eq!(langs("Film.2019.VFF.1080p.BluRay.x264-GRP.mkv"), ["fr"]);
    assert_eq!(langs("Film.2019.VFQ.1080p.BluRay.x264-GRP.mkv"), ["fr"]);
    assert_eq!(langs("Film.2019.SPANISH.1080p.BluRay.x264-GRP.mkv"), ["es"]);
    assert_eq!(
        langs("Film.2019.CASTELLANO.1080p.BluRay.x264-GRP.mkv"),
        ["es"]
    );
    assert_eq!(langs("Film.2019.LATiNO.1080p.BluRay.x264-GRP.mkv"), ["es"]);
    assert_eq!(langs("Film.2019.ESP.1080p.BluRay.x264-GRP.mkv"), ["es"]);
    assert_eq!(langs("Film.2019.HINDI.1080p.WEB-DL.x264-GRP.mkv"), ["hi"]);
    assert_eq!(langs("Film.2019.TAMIL.1080p.WEB-DL.x264-GRP.mkv"), ["ta"]);
    assert_eq!(langs("Film.2019.TELUGU.1080p.WEB-DL.x264-GRP.mkv"), ["te"]);
    assert_eq!(langs("Film.2019.RUSSIAN.1080p.BluRay.x264-GRP.mkv"), ["ru"]);
    assert_eq!(langs("Film.2019.RUS.1080p.BluRay.x264-GRP.mkv"), ["ru"]);
    assert_eq!(langs("Film.2019.POLISH.1080p.BluRay.x264-GRP.mkv"), ["pl"]);
    assert_eq!(langs("Film.2019.PL.1080p.BluRay.x264-GRP.mkv"), ["pl"]);
    assert_eq!(
        langs("Show.S01E02.NORDIC.1080p.WEB.h264-GRP.mkv"),
        ["nordic"]
    );
}

#[test]
fn multi_and_dual() {
    assert_eq!(
        langs("Film.2019.MULTi.1080p.BluRay.x264-GRP.mkv"),
        ["multi"]
    );
    assert!(parse("Anime.S01E01.1080p.Dual.Audio.BluRay-GRP.mkv").dual_audio);
}

#[test]
fn subtitle_languages_are_not_audio() {
    let r = parse("Film.2019.VOSTFR.1080p.WEB.H264-GRP.mkv");
    assert!(r.subbed && r.languages.is_empty(), "{r:?}");
    let r = parse("Film.2019.1080p.BluRay.ENGLISH.SUBS.x264-GRP.mkv");
    assert!(r.subbed && r.languages.is_empty(), "{r:?}");
    let r = parse("Film.2019.KOREAN.1080p.BluRay.English.Subtitles.x264-GRP.mkv");
    assert!(r.subbed && r.languages == ["ko"], "{r:?}");
    let r = parse("Film.2019.1080p.SUBBED.BluRay.x264-GRP.mkv");
    assert!(r.subbed && r.languages.is_empty(), "{r:?}");
}

#[test]
fn dubbed_is_a_flag() {
    let r = parse("Film.2019.DUBBED.1080p.BluRay.x264-GRP.mkv");
    assert!(r.dubbed && r.languages.is_empty(), "{r:?}");
    let r = parse("Film.2019.GERMAN.DUBBED.1080p.BluRay.x264-GRP.mkv");
    assert!(r.dubbed && r.languages == ["de"], "{r:?}");
}

#[test]
fn title_words_are_not_tags() {
    assert!(langs("The.German.Doctor.2013.1080p.WEB.x264-GRP.mkv").is_empty());
    assert!(langs("The Italian Job (2003)/The Italian Job 2003 1080p BluRay.mkv").is_empty());
}
