import XCTest
@testable import TachyonKit

final class PlayerStatsTests: XCTestCase {
    private let facts = PlayerStatsFacts(
        title: "A Film", versionLabel: "4K HDR10 \u{00B7} Remux", container: "mkv", videoCodec: "hevc", videoWidth: 3840, videoHeight: 2160,
        sourceBitrateKbps: 20000, hdr: "hdr10", audioCodec: "eac3", audioLanguage: "eng", audioChannels: 6,
        method: "transcode", reasons: ["The video is HEVC and this device cannot decode it"], sourceLabel: "Real Drive \u{00B7} indexed",
        sessionId: "abcd-1234-efgh-5678"
    )

    func testLabelsAreShortAndPlain() {
        XCTAssertEqual(PlayerStats.rate(12_400_000), "12.4 Mbps")
        XCTAssertEqual(PlayerStats.rate(850_000), "850 kbps")
        XCTAssertEqual(PlayerStats.rate(nil), "\u{2013}")
        XCTAssertEqual([2, 6, 8].map(PlayerStats.channels), ["stereo", "5.1", "7.1"])
        XCTAssertEqual(PlayerStats.shortSession("abcd-1234-efgh-5678"), "abcd1234")
    }

    func testBufferAheadUsesTheRangeHoldingThePlayhead() {
        let ranges: [(start: Double, end: Double)] = [(0, 10), (20, 60)]
        XCTAssertEqual(PlayerStats.bufferAhead(ranges: ranges, at: 25), 35, accuracy: 0.001)
        XCTAssertEqual(PlayerStats.bufferAhead(ranges: ranges, at: 15), 0)
    }

    func testReportedBitratesThatMeanUnknownAreDropped() {
        XCTAssertNil(PlayerStats.bitsPerSecond(-1))
        XCTAssertNil(PlayerStats.bitsPerSecond(0))
        XCTAssertNil(PlayerStats.bitsPerSecond(.nan))
        XCTAssertNil(PlayerStats.bitsPerSecond(nil))
        XCTAssertEqual(PlayerStats.bitsPerSecond(8_000_000), 8_000_000)
    }

    func testErrorsNeverCarryAddresses() {
        XCTAssertEqual(PlayerStats.errorPhrase(status: 404, domainIsNetwork: true), "The server answered with an error (404)")
        XCTAssertEqual(PlayerStats.errorPhrase(status: nil, domainIsNetwork: true), "The connection dropped")
        XCTAssertEqual(PlayerStats.errorPhrase(status: -1, domainIsNetwork: false), "The player reported an error")
    }

    func testThePanelShowsWhatHowAndHowItIsGoingWithNoAddresses() {
        let live = PlayerStatsLive(playerName: "AVPlayer", frameRate: 23.976, levelBps: 8_000_000, throughputBps: 30_000_000,
                                   bufferAheadSeconds: 12.34, droppedFrames: 3, stalls: 1, app: "iPhone 1.0 (5)")
        let text = PlayerStats.text(PlayerStats.sections(facts, live))
        for line in ["Video: HEVC \u{00B7} 3840\u{00D7}2160", "HDR: HDR10", "Frame rate: 24.0 fps", "Audio: EAC3 \u{00B7} ENG \u{00B7} 5.1", "Mode: Transcode",
                     "Network speed: 30.0 Mbps", "Stream needs: 8.0 Mbps", "Buffer ahead: 12.3 s", "Dropped frames: 3", "Stalls: 1", "Last error: None",
                     "Session: abcd1234"] {
            XCTAssertTrue(text.contains(line), line)
        }
        XCTAssertNil(text.range(of: "https?:|token|secret|abcd-1234", options: .regularExpression))
    }
}

final class PlayerBarLayoutTests: XCTestCase {
    func testAPhoneHeldUprightFoldsTheButtons() {
        XCTAssertTrue(PlayerBarLayout.collapses(width: 390)) // iPhone 15, portrait
        XCTAssertTrue(PlayerBarLayout.collapses(width: 430)) // iPhone 15 Pro Max, portrait
    }

    func testWideScreensKeepTheButtonsInOneRow() {
        XCTAssertFalse(PlayerBarLayout.collapses(width: 844)) // iPhone 15, landscape
        XCTAssertFalse(PlayerBarLayout.collapses(width: 1024)) // iPad
    }

    func testBeforeTheWidthIsKnownNothingIsFolded() {
        XCTAssertFalse(PlayerBarLayout.collapses(width: 0))
    }
}
