import XCTest
import TachyonKit

final class FormatterTests: XCTestCase {
    func testDuration() {
        XCTAssertEqual(Format.duration(ms: 7_860_000), "2h 11m")
        XCTAssertEqual(Format.duration(ms: 3_600_000), "1h")
        XCTAssertEqual(Format.duration(ms: 1_320_000), "22m")
        XCTAssertEqual(Format.duration(ms: 10_000), "1m")
    }

    func testTimecode() {
        XCTAssertEqual(Format.timecode(ms: 362_000), "6:02")
        XCTAssertEqual(Format.timecode(ms: 3_723_000), "1:02:03")
        XCTAssertEqual(Format.timecode(ms: -5), "0:00")
        XCTAssertEqual(Format.remaining(positionMs: 362_000, durationMs: 1_440_000), "\u{2212}17:58")
    }

    func testLeft() {
        XCTAssertEqual(Format.left(positionMs: 480_000, durationMs: 1_320_000), "14 min left")
        XCTAssertNil(Format.left(positionMs: nil, durationMs: 1_000))
        XCTAssertNil(Format.left(positionMs: 2_000, durationMs: 1_000))
    }

    func testFacts() {
        XCTAssertEqual(Format.facts(genres: ["Comedy"], firstAired: "2005-03-24", lastAired: "2013-05-16", seasonCount: 9), "Comedy \u{00B7} 2005\u{2013}2013 \u{00B7} 9 seasons")
        XCTAssertEqual(Format.facts(genres: [], firstAired: "2019-01-01", lastAired: "2019-12-01", seasonCount: 1), "2019 \u{00B7} 1 season")
    }

    func testPlayLabel() throws {
        let ep = try JSONDecoder().decode(EpisodeCard.self, from: Data(Fixtures.episodeCard.utf8))
        XCTAssertEqual(Format.playLabel(next: ep, progress: nil), "Resume S02 E05")
        XCTAssertEqual(Format.playLabel(next: nil, progress: 0.3), "Resume")
        XCTAssertEqual(Format.playLabel(next: nil, progress: nil), "Play")
    }

    func testClampAndHex() {
        XCTAssertEqual(Format.clamp(1.4), 1)
        XCTAssertEqual(Format.clamp(nil), 0)
        XCTAssertEqual(RGB(hex: "#7C9CFF")?.b, 1.0)
        XCTAssertEqual(RGB(hex: "fff")?.r, 1.0)
        XCTAssertNil(RGB(hex: "nope"))
    }

    func testServerAddress() {
        XCTAssertEqual(ServerAddress.normalize("nas.local:8080")?.absoluteString, "http://nas.local:8080")
        XCTAssertEqual(ServerAddress.normalize(" https://tachyon.example.com/ ")?.absoluteString, "https://tachyon.example.com")
        XCTAssertEqual(ServerAddress.normalize("http://10.0.0.5:9000/api/v1")?.absoluteString, "http://10.0.0.5:9000")
        XCTAssertNil(ServerAddress.normalize("   "))
        XCTAssertNil(ServerAddress.normalize("ftp://x"))
    }

    func testAccentFallback() {
        XCTAssertEqual(Accent.from(hex: "#5eead4"), .teal)
        XCTAssertEqual(Accent.from(hex: "#000000"), .periwinkle)
        XCTAssertEqual(Accent.from(hex: nil), .periwinkle)
    }

    func testTokenStoreRoundTrip() {
        let store = MemoryTokenStore()
        store.setToken("abc", for: "srv")
        XCTAssertEqual(store.token(for: "srv"), "abc")
        store.setToken(nil, for: "srv")
        XCTAssertNil(store.token(for: "srv"))
    }

    func testImageCacheKeyIgnoresToken() {
        let a = ImageCache.key(for: URL(string: "http://h/api/v1/art/x?w=300&token=a")!)
        let b = ImageCache.key(for: URL(string: "http://h/api/v1/art/x?w=300&token=b")!)
        let c = ImageCache.key(for: URL(string: "http://h/api/v1/art/x?w=600&token=a")!)
        XCTAssertEqual(a, b)
        XCTAssertNotEqual(a, c)
    }

    func testPlaybackPlanner() throws {
        let client = TachyonClient(baseURL: URL(string: "http://h:1")!, token: "t")
        func session(_ json: String) throws -> PlaySession { try JSONDecoder().decode(PlaySession.self, from: Data(json.utf8)) }

        if case .play(let url, let hls) = PlaybackPlanner.plan(session: try session(Fixtures.playHls), client: client) {
            XCTAssertTrue(hls)
            XCTAssertEqual(url.path, "/hls/sess2/index.m3u8")
        } else { XCTFail("expected HLS plan") }

        if case .unsupported = PlaybackPlanner.plan(session: try session(Fixtures.playDirectMkv), client: client) {} else { XCTFail("mkv without HLS must be unsupported") }

        if case .play(let url, let hls) = PlaybackPlanner.plan(session: try session(Fixtures.playMp4), client: client) {
            XCTAssertFalse(hls)
            XCTAssertEqual(url.absoluteString, "http://h:1/stream/local/film.mp4?token=t")
        } else { XCTFail("expected direct play") }
    }
}
