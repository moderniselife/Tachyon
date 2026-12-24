import XCTest
@testable import TachyonKit

final class StartNoticeTests: XCTestCase {
    func testNothingBeforeFiveSeconds() {
        XCTAssertNil(StartNotice.message(elapsed: 0, heavy: false))
        XCTAssertNil(StartNotice.message(elapsed: 4.9, heavy: true))
    }

    func testFirstNoticeAtFiveSeconds() {
        XCTAssertEqual(StartNotice.message(elapsed: 5, heavy: false), StartNotice.first)
        XCTAssertEqual(StartNotice.message(elapsed: 19.9, heavy: false), StartNotice.first)
    }

    func testFirstNoticeSaysSoUpFrontFor4KHDR() {
        let m = StartNotice.message(elapsed: 6, heavy: true)
        XCTAssertEqual(m, StartNotice.firstHeavy)
        XCTAssertTrue(m?.hasPrefix("This is a 4K HDR file, so it can take longer to start.") == true)
    }

    func testSecondNoticeAtTwentySecondsForEveryone() {
        XCTAssertEqual(StartNotice.message(elapsed: 20, heavy: false), StartNotice.second)
        XCTAssertEqual(StartNotice.message(elapsed: 44, heavy: true), StartNotice.second)
    }

    func testWhichFilesAreHeavy() {
        XCTAssertTrue(StartNotice.isHeavy(width: 3840, height: 2160, hdr: nil))
        XCTAssertTrue(StartNotice.isHeavy(width: nil, height: 2160, hdr: nil))
        XCTAssertTrue(StartNotice.isHeavy(width: 1920, height: 1080, hdr: "Dolby Vision"))
        XCTAssertTrue(StartNotice.isHeavy(width: 1920, height: 1080, hdr: "HDR10"))
        XCTAssertFalse(StartNotice.isHeavy(width: 1920, height: 1080, hdr: nil))
        XCTAssertFalse(StartNotice.isHeavy(width: 1920, height: 1080, hdr: "SDR"))
        XCTAssertFalse(StartNotice.isHeavy(width: nil, height: nil, hdr: ""))
    }
}
