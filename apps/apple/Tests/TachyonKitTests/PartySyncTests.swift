import XCTest
import TachyonKit

final class PartySyncTests: XCTestCase {
    private let p = Party(code: "K7MQ2X", titleId: "t1", title: "Arrival", playing: true, positionMs: 60_000, positionNowMs: 60_000, version: 4)

    func testJoinsAtTheParty() {
        XCTAssertEqual(PartySync.step(p, titleId: "t1", positionMs: 0, paused: true, lastVersion: nil, partyTitleBefore: nil, halfTripMs: 100), PartyStep(seekMs: 60_100, play: true))
    }

    func testInStepIsLeftAlone() {
        XCTAssertEqual(PartySync.step(p, titleId: "t1", positionMs: 61_500, paused: false, lastVersion: 4, partyTitleBefore: "t1"), PartyStep())
    }

    func testDriftIsCaughtUp() {
        XCTAssertEqual(PartySync.step(p, titleId: "t1", positionMs: 52_000, paused: false, lastVersion: 4, partyTitleBefore: "t1"), PartyStep(seekMs: 60_000))
    }

    func testFollowsSomeoneElsesPause() {
        let paused = Party(code: "K7MQ2X", titleId: "t1", title: "Arrival", playing: false, positionMs: 90_000, positionNowMs: 90_000, version: 5)
        XCTAssertEqual(PartySync.step(paused, titleId: "t1", positionMs: 61_000, paused: false, lastVersion: 4, partyTitleBefore: "t1"), PartyStep(seekMs: 90_000, play: false))
    }

    func testOpensWhereThePartyMovedAndAnnouncesOurMove() {
        let moved = Party(code: "K7MQ2X", titleId: "t2", title: "Next", playing: true, positionMs: 0, positionNowMs: 0, version: 5)
        XCTAssertEqual(PartySync.step(moved, titleId: "t1", positionMs: 0, paused: false, lastVersion: 4, partyTitleBefore: "t1"), PartyStep(open: "t2"))
        XCTAssertEqual(PartySync.step(p, titleId: "t2", positionMs: 0, paused: false, lastVersion: 4, partyTitleBefore: "t1"), PartyStep(announce: true))
    }

    func testCodesAndLinks() {
        XCTAssertEqual(PartySync.normalise("abc-23x"), "ABC23X")
        let c = TachyonClient(baseURL: URL(string: "https://tv.example.com/tachyon/")!)
        XCTAssertEqual(c.partyLink(code: "ABC23X")?.absoluteString, "https://tv.example.com/tachyon/party/ABC23X")
    }
}
