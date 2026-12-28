import XCTest
@testable import TachyonKit

final class ResumeAfterRestartTests: XCTestCase {
    func testWaitsWhileNothingIsWrong() {
        XCTAssertEqual(ResumeAfterRestart.decide(endedByServer: false, warned: false, silent: 0, tries: 0, positionMs: 754_000), .wait)
        // slow, but no restart warning
        XCTAssertEqual(ResumeAfterRestart.decide(endedByServer: false, warned: false, silent: 60, tries: 0, positionMs: 754_000), .wait)
        XCTAssertEqual(ResumeAfterRestart.decide(endedByServer: false, warned: true, silent: 9.9, tries: 0, positionMs: 754_000), .wait)
    }

    func testNewSessionAtThePositionWhenTheServerSaysItEnded() {
        XCTAssertEqual(ResumeAfterRestart.decide(endedByServer: true, warned: false, silent: 0, tries: 0, positionMs: 754_322),
                       .restart(atMs: 754_322, delay: 0))
    }

    func testNewSessionAfterTenSecondsOfSilenceOnceARestartWasAnnounced() {
        XCTAssertEqual(ResumeAfterRestart.decide(endedByServer: false, warned: true, silent: 10, tries: 0, positionMs: 754_322),
                       .restart(atMs: 754_322, delay: 0))
    }

    func testBacksOffThenGivesUp() {
        let delays = (0...3).map { tries -> Double in
            if case .restart(_, let d) = ResumeAfterRestart.decide(endedByServer: true, warned: false, silent: 0, tries: tries, positionMs: 1_000) { return d }
            return -1
        }
        XCTAssertEqual(delays, [0, 2, 5, 10])
        XCTAssertEqual(ResumeAfterRestart.decide(endedByServer: true, warned: false, silent: 0, tries: ResumeAfterRestart.maxTries, positionMs: 1_000), .giveUp)
    }

    func testNeverStartsBeforeTheBeginning() {
        XCTAssertEqual(ResumeAfterRestart.decide(endedByServer: true, warned: false, silent: 0, tries: 0, positionMs: -5), .restart(atMs: 0, delay: 0))
    }

    func testTheSessionEndedBodyIsRecognised() {
        let ended = Data(#"{"error":{"code":"session_ended","message":"x"}}"#.utf8)
        let stopped = Data(#"{"error":{"code":"stream_stopped","message":"x"}}"#.utf8)
        XCTAssertTrue(ResumeAfterRestart.isSessionEnded(status: 410, body: ended))
        XCTAssertFalse(ResumeAfterRestart.isSessionEnded(status: 410, body: stopped))
        XCTAssertFalse(ResumeAfterRestart.isSessionEnded(status: 502, body: ended))
        XCTAssertFalse(ResumeAfterRestart.isSessionEnded(status: 410, body: nil))
        XCTAssertTrue(ApiError(status: 410, code: "session_ended", message: "x").isSessionEnded)
    }
}

final class ResumeNoticeTests: XCTestCase {
    func testTheRestartNoticeReplacesStillStartingFromTheFirstSecond() {
        XCTAssertEqual(StartNotice.message(elapsed: 0, heavy: false, resumed: true), "Tachyon restarted, picking up where you left off")
        XCTAssertEqual(StartNotice.message(elapsed: 30, heavy: true, resumed: true), "Tachyon restarted, picking up where you left off")
        XCTAssertNil(StartNotice.message(elapsed: 1, heavy: false))
    }
}
