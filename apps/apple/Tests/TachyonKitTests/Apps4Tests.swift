import XCTest
import TachyonKit

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

final class ChapterTests: XCTestCase {
    private func session() throws -> PlaySession { try decode(PlaySession.self, Fixtures.playWithChaptersLoudness) }

    func testDecodesChaptersAndLoudness() throws {
        let s = try session()
        XCTAssertEqual(s.chapters.count, 3)
        XCTAssertEqual(s.chapters[1].startMs, 312_000)
        XCTAssertEqual(s.loudness?.gainDb ?? 0, -5.8, accuracy: 0.0001)
        let plain = try decode(PlaySession.self, Fixtures.playMp4)
        XCTAssertTrue(plain.chapters.isEmpty)
        XCTAssertNil(plain.loudness)
    }

    func testChapterAt() throws {
        let c = try session().chapters
        XCTAssertNil(ChapterLogic.index(at: 5, in: []))
        XCTAssertEqual(ChapterLogic.index(at: 0, in: c), 0)
        XCTAssertEqual(ChapterLogic.index(at: 311_999, in: c), 0)
        XCTAssertEqual(ChapterLogic.index(at: 312_000, in: c), 1)
        XCTAssertEqual(ChapterLogic.index(at: 9_000_000, in: c), 2)
        XCTAssertNil(ChapterLogic.index(at: 5_000, in: [Chapter(startMs: 10_000)]))
    }

    func testNamesAreNumberedWhenMissing() throws {
        let c = try session().chapters
        XCTAssertEqual(ChapterLogic.name(c[0], index: 0), "Opening")
        XCTAssertEqual(ChapterLogic.name(c[1], index: 1), "Chapter 2")
        XCTAssertEqual(ChapterLogic.name(Chapter(startMs: 0, title: "  "), index: 0), "Chapter 1")
        XCTAssertEqual(ChapterLogic.label(at: 100, in: c), "Opening")
        XCTAssertNil(ChapterLogic.label(at: 100, in: []))
    }

    func testTicksSkipTheFirstAndTheEnds() throws {
        let c = try session().chapters
        let t = ChapterLogic.ticks(c, durationMs: 1_500_000)
        XCTAssertEqual(t.count, 2)
        XCTAssertEqual(t[0], 0.208, accuracy: 0.001)
        XCTAssertEqual(t[1], 0.5633, accuracy: 0.001)
        XCTAssertTrue(ChapterLogic.ticks(c, durationMs: 0).isEmpty)
        XCTAssertTrue(ChapterLogic.ticks([], durationMs: 1000).isEmpty)
        XCTAssertTrue(ChapterLogic.ticks([Chapter(startMs: 0), Chapter(startMs: 999_900)], durationMs: 1_000_000).isEmpty)
    }
}

final class LoudnessTests: XCTestCase {
    func testNegativeGainTurnsDown() throws {
        let s = try decode(PlaySession.self, Fixtures.playWithChaptersLoudness)
        XCTAssertEqual(LoudnessLogic.factor(s.loudness, enabled: true), 0.5129, accuracy: 0.001)
        XCTAssertEqual(LoudnessLogic.factor(Loudness(integratedLufs: -20, truePeakDb: -3, gainDb: -6.0206), enabled: true), 0.5, accuracy: 0.001)
    }

    func testOtherwiseUntouched() throws {
        let s = try decode(PlaySession.self, Fixtures.playWithChaptersLoudness)
        XCTAssertEqual(LoudnessLogic.factor(s.loudness, enabled: false), 1)
        XCTAssertEqual(LoudnessLogic.factor(nil, enabled: true), 1)
        XCTAssertEqual(LoudnessLogic.factor(Loudness(integratedLufs: -24, truePeakDb: -3, gainDb: 4), enabled: true), 1)
        XCTAssertEqual(LoudnessLogic.factor(Loudness(integratedLufs: -20, truePeakDb: -3, gainDb: 0), enabled: true), 1)
    }

    func testNeverSilent() {
        XCTAssertEqual(LoudnessLogic.factor(Loudness(integratedLufs: 0, truePeakDb: 0, gainDb: -60), enabled: true), 0.05, accuracy: 0.0001)
    }
}

final class SubtitleDownloadTests: XCTestCase {
    func testLanguageDefault() throws {
        XCTAssertEqual(SubtitleLogic.defaultLanguage(preferred: "fr", device: "de"), "fr")
        XCTAssertEqual(SubtitleLogic.defaultLanguage(preferred: " PT ", device: nil), "pt")
        XCTAssertEqual(SubtitleLogic.defaultLanguage(preferred: nil, device: "de"), "de")
        XCTAssertEqual(SubtitleLogic.defaultLanguage(preferred: "  ", device: "de-AT"), "de")
        XCTAssertEqual(SubtitleLogic.defaultLanguage(preferred: nil, device: "en_AU"), "en")
        XCTAssertEqual(SubtitleLogic.defaultLanguage(preferred: nil, device: nil), "en")
        XCTAssertEqual(SubtitleLogic.defaultLanguage(preferred: "", device: ""), "en")
        let prefs = try decode(SubtitlePreferences.self, Fixtures.preferences)
        XCTAssertEqual(SubtitleLogic.defaultLanguage(preferred: prefs.subtitleLanguage, device: "en"), "fr")
    }

    func testLanguageOptions() {
        XCTAssertEqual(SubtitleLogic.options(including: "en").first?.code, "en")
        let o = SubtitleLogic.options(including: "pl")
        XCTAssertEqual(o.first?.code, "pl")
        XCTAssertEqual(o.first?.name, "PL")
        XCTAssertEqual(o.count, 13)
        XCTAssertEqual(SubtitleLogic.languageName("de"), "German")
        XCTAssertEqual(SubtitleLogic.languageName("xx"), "XX")
    }

    func testResultsAndBadges() throws {
        let hits = try decode(SubtitleSearchResponse.self, Fixtures.subtitleSearch).items
        XCTAssertEqual(hits.count, 2)
        XCTAssertEqual(SubtitleLogic.badges(hits[0]), ["Trusted uploader"])
        XCTAssertEqual(SubtitleLogic.badges(hits[1]), ["Hearing impaired", "Machine translated", "AI translated"])
        XCTAssertEqual(SubtitleLogic.title(hits[0]), "Movie.2010.1080p.BluRay.x264-GRP")
        XCTAssertEqual(SubtitleLogic.title(hits[1]), "Unnamed release")
        XCTAssertEqual(SubtitleLogic.meta(hits[0]), "12,400 downloads \u{00B7} 23.976 fps")
        XCTAssertEqual(SubtitleLogic.meta(hits[1]), "1 download")
        XCTAssertEqual(SubtitleLogic.meta(SubtitleHit(osFileId: 1, downloads: 5, fps: 25)), "5 downloads \u{00B7} 25 fps")
        XCTAssertEqual(SubtitleLogic.meta(SubtitleHit(osFileId: 1, downloads: 1_234_567)), "1,234,567 downloads")
        XCTAssertEqual(SubtitleLogic.meta(SubtitleHit(osFileId: -1, provider: "SubDL")), "SubDL")
        XCTAssertEqual(SubtitleLogic.meta(SubtitleHit(osFileId: -2, downloads: 5, provider: "Gestdown")), "Gestdown \u{00B7} 5 downloads")
    }

    func testNewTrackAfterDownload() throws {
        XCTAssertTrue(try decode(SubtitlesStatus.self, Fixtures.subtitlesStatus).enabled)
        XCTAssertEqual(try decode(SubtitleDownload.self, Fixtures.subtitleDownload).remaining, 18)
        let after = try decode(PlaySession.self, Fixtures.playWithChaptersLoudness).subtitles ?? []
        XCTAssertEqual(SubtitleLogic.pickDownloaded(before: [], after: after)?.index, 2000)
        XCTAssertNil(SubtitleLogic.pickDownloaded(before: [2000], after: after))
        XCTAssertTrue(SubtitleLogic.isOpenSubtitlesTrack(after[1]))
        XCTAssertFalse(SubtitleLogic.isOpenSubtitlesTrack(after[0]))
    }

    func testErrors() {
        XCTAssertEqual(SubtitleLogic.errorMessage(ApiError(status: 404, code: "not_found", message: "x")), "Subtitle search is not set up on this server.")
        XCTAssertEqual(SubtitleLogic.errorMessage(ApiError(status: 503, code: "unavailable", message: "Quota used")), "Quota used")
        XCTAssertTrue(SubtitleLogic.errorMessage(ApiError(status: 503, code: "unavailable", message: "")).contains("limit"))
    }
}

final class RequestsTests: XCTestCase {
    func testStatusMapping() throws {
        XCTAssertEqual(RequestLogic.statusLabel("none"), "Not requested")
        XCTAssertEqual(RequestLogic.statusLabel("pending"), "Requested")
        XCTAssertEqual(RequestLogic.statusLabel("processing"), "Downloading")
        XCTAssertEqual(RequestLogic.statusLabel("partial"), "Partly available")
        XCTAssertEqual(RequestLogic.statusLabel("available"), "Available")
        XCTAssertEqual(RequestLogic.statusLabel("approved"), "Approved")
        XCTAssertEqual(RequestLogic.statusLabel("declined"), "Declined")
        XCTAssertEqual(RequestLogic.statusLabel("failed"), "Failed")
        XCTAssertEqual(RequestLogic.statusLabel("mystery"), "Mystery")
        let mine = try decode(MediaRequestsResponse.self, Fixtures.requestList).items
        XCTAssertEqual(RequestLogic.statusLabel(mine[0].status), "Requested")
        XCTAssertEqual(RequestLogic.statusLabel(mine[1].status), "Approved")
        XCTAssertEqual(mine[1].seasons, [1, 2])
        XCTAssertNil(mine[0].seasons)
    }

    func testSearchHits() throws {
        let hits = try decode(RequestSearchResponse.self, Fixtures.requestSearch).items
        XCTAssertEqual(hits.count, 3)
        XCTAssertEqual(RequestLogic.kindLabel(hits[0].mediaType), "Film")
        XCTAssertEqual(RequestLogic.kindLabel(hits[1].mediaType), "Series")
        XCTAssertEqual(RequestLogic.meta(year: hits[0].year, mediaType: hits[0].mediaType), "1999 \u{00B7} Film")
        XCTAssertEqual(RequestLogic.meta(year: nil, mediaType: "movie"), "Film")
        XCTAssertTrue(RequestLogic.canRequest(hits[0], allowed: true))
        XCTAssertFalse(RequestLogic.canRequest(hits[0], allowed: false))
        XCTAssertFalse(RequestLogic.canRequest(hits[1], allowed: true))
        XCTAssertFalse(RequestLogic.canRequest(hits[2], allowed: true))
        XCTAssertEqual(RequestLogic.requestLabel(hits[0]), "Request")
        XCTAssertEqual(RequestLogic.requestLabel(hits[1]), "Request all seasons")
        XCTAssertEqual(hits[2].titleId, "t42")
        XCTAssertEqual(hits[0].id, "movie-603")
    }

    func testStatusGatesTheSection() throws {
        let st = try decode(RequestsStatus.self, Fixtures.requestsStatus)
        XCTAssertTrue(RequestLogic.visible(st))
        XCTAssertFalse(RequestLogic.visible(RequestsStatus(enabled: false, canRequest: true)))
        XCTAssertFalse(RequestLogic.visible(nil))
        XCTAssertFalse(RequestLogic.visible(.disabled))
    }
}

final class AppSettingsPrefsTests: XCTestCase {
    func testToggleDefaultsAreOn() {
        let suite = UserDefaults(suiteName: "apps4.tests.\(UUID().uuidString)")!
        let s = AppSettings(defaults: suite)
        XCTAssertTrue(s.evenOutVolume)
        XCTAssertTrue(s.showCastButton)
        s.evenOutVolume = false
        s.showCastButton = false
        XCTAssertFalse(s.evenOutVolume)
        XCTAssertFalse(s.showCastButton)
    }
}
