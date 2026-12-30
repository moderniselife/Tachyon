import XCTest
@testable import TachyonKit

final class ConnectionTests: XCTestCase {
    private func dec<T: Decodable>(_ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    func testTheTitleTestDecodesAndOlderServersAreFine() throws {
        let t: TitleConnectionTest = try dec("""
        {"titleId":"1","fileId":"2","sourceKind":"remote","sourceLabel":"a remote store","bitrateMbps":8.0,"sourceMbps":9.5,
         "firstByteMs":420,"sampleBytes":6000000,"sourceTested":true,"clientMbps":80.0,"pingMs":24.0,
         "verdict":{"code":"source_slow","text":"The server's link to where this is stored is the slow part.","needMbps":12.0}}
        """)
        XCTAssertEqual(t.verdict.code, "source_slow")
        XCTAssertEqual(t.firstByteMs, 420)
        XCTAssertTrue(t.sourceTested)
        let none: SampleTitle = try dec(#"{"titleId":null,"name":null}"#)
        XCTAssertNil(none.titleId)
        let bare: TitleConnectionTest = try dec("{}")
        XCTAssertEqual(bare.verdict.text, "")
        XCTAssertFalse(bare.sourceTested)
    }

    func testSpeedsSubtractTheWaitForTheFirstByte() {
        // 5 MB in one second: 40 Mbit/s
        XCTAssertEqual(ConnectionLogic.mbps(bytes: 5_000_000, seconds: 1), 40, accuracy: 0.01)
        // the same with 100 ms spent waiting for the first byte: a little faster
        XCTAssertEqual(ConnectionLogic.mbps(bytes: 5_000_000, seconds: 1, pingMs: 100), 40 / 0.9, accuracy: 0.01)
        // never more than half the time is taken off
        XCTAssertEqual(ConnectionLogic.mbps(bytes: 1_000_000, seconds: 0.1, pingMs: 5000), 160, accuracy: 0.01)
        XCTAssertEqual(ConnectionLogic.mbps(bytes: 0, seconds: 1), 0)
        XCTAssertEqual(ConnectionLogic.mbps(bytes: 1, seconds: 0), 0)
        XCTAssertEqual(ConnectionLogic.median([9, 1, 5]), 5)
        XCTAssertEqual(ConnectionLogic.median([]), 0)
    }

    func testASlowLinkIsNotReadForMinutes() {
        // one read of a fast link is enough
        XCTAssertFalse(ConnectionLogic.moreReads(reads: 1, elapsed: 0.1, mbps: ConnectionLogic.enoughMbps + 1))
        // a slow one is read again only while the budget lasts
        XCTAssertTrue(ConnectionLogic.moreReads(reads: 1, elapsed: 0.5, mbps: 2))
        XCTAssertFalse(ConnectionLogic.moreReads(reads: 1, elapsed: ConnectionLogic.downloadBudget, mbps: 2))
        XCTAssertFalse(ConnectionLogic.moreReads(reads: ConnectionLogic.maxReads, elapsed: 0.1, mbps: 2))
        // the first probe is small; later reads fit the time left, never over 8 MB or under 256 KB
        XCTAssertEqual(ConnectionLogic.nextReadBytes(mbps: 0, secondsLeft: 3), 512 * 1024)
        XCTAssertEqual(ConnectionLogic.nextReadBytes(mbps: 1000, secondsLeft: 3), 8 * 1024 * 1024)
        XCTAssertEqual(ConnectionLogic.nextReadBytes(mbps: 1, secondsLeft: 2), 256 * 1024)
        XCTAssertEqual(ConnectionLogic.nextReadBytes(mbps: 16, secondsLeft: 2), Int(16.0 * 1_000_000 / 8 * 2 * 0.7))
    }

    func testSpeedTextShowsBothUnits() {
        XCTAssertEqual(ConnectionLogic.speedText(80), "80.0 Mbit/s (10.0 MB/s)")
        XCTAssertEqual(ConnectionLogic.speedText(9.5), "9.5 Mbit/s (1.2 MB/s)")
        XCTAssertEqual(ConnectionLogic.speedText(252), "252 Mbit/s (31.5 MB/s)")
    }

    func testTheResultListsEachPartAndNamesTheSlowOne() {
        let title = TitleConnectionTest(
            sourceLabel: "a remote store", sourceMbps: 9.5, firstByteMs: 420, sourceTested: true,
            verdict: ConnectionVerdict(code: "source_slow", text: "The server's link to where this is stored is the slow part.", needMbps: 12)
        )
        let r = ConnectionResult(deviceMbps: 80, pingMs: 24, device: ConnectionVerdict(code: "fast_4k", text: "Fast."), title: title, titleName: "Heat")
        XCTAssertEqual(r.verdict.code, "source_slow")
        let lines = ConnectionLogic.lines(r)
        XCTAssertEqual(lines[0].label, "Your device to Tachyon")
        XCTAssertTrue(lines[0].value.hasSuffix("delay 24 ms"))
        XCTAssertTrue(lines.contains { $0.label == "Tachyon to where this is stored" && $0.value.contains("first data after 420 ms") })
        XCTAssertTrue(lines.contains { $0.label == "This needs about" && $0.value == "12.0 Mbit/s" })
        XCTAssertEqual(lines.last?.value, "Heat")
        // no title: the device's own sentence
        let device = ConnectionResult(deviceMbps: 80, pingMs: 24, device: ConnectionVerdict(code: "fast_4k", text: "Fast."), title: nil, titleName: nil)
        XCTAssertEqual(device.verdict.code, "fast_4k")
    }

    func testErrorsSayWhatToDo() {
        XCTAssertTrue(ConnectionLogic.errorText(nil).contains("try again"))
        XCTAssertEqual(ConnectionLogic.errorText("No server."), "No server. Check that you are online and try again.")
    }
}
