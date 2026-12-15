import XCTest
@testable import TachyonKit

final class ImpressionsTests: XCTestCase {
    func testAGlimpseDoesNotCountAndShowingsAddUp() throws {
        let log = ImpressionLog()
        log.record(titleId: "1", surface: "home-top", slot: 2, visibleMs: 300)
        XCTAssertNil(log.take())
        log.record(titleId: "1", surface: "home-top", slot: 2, visibleMs: 4000)
        log.record(titleId: "1", surface: "home-top", slot: 1, visibleMs: 2000, focusMs: 1500)
        let data = try XCTUnwrap(log.take())
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let items = try XCTUnwrap(json["items"] as? [[String: Any]])
        XCTAssertEqual(items.count, 1)
        XCTAssertEqual(items[0]["visibleMs"] as? Int, 6000)
        XCTAssertEqual(items[0]["slot"] as? Int, 1)
        XCTAssertNil(log.take())
    }

    func testOpeningAPageCountsForTheRowItWasLastSeenIn() throws {
        let log = ImpressionLog()
        log.opened(titleId: "9")
        XCTAssertNil(log.take())
        log.onScreen(titleId: "9", surface: "because-you-watched", slot: 3)
        log.opened(titleId: "9")
        let data = try XCTUnwrap(log.take())
        XCTAssertTrue(String(decoding: data, as: UTF8.self).contains("\"opened\":true"))
    }
}
