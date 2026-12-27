import XCTest
@testable import TachyonKit

final class UpdateVoteTests: XCTestCase {
    // 1_800_000_000 = 2027-01-15 08:00:00 UTC = 19:00 in Sydney (UTC+11 in January)
    private let t0 = 1_800_000_000
    private let utc = TimeZone(identifier: "UTC")!
    private let sydney = TimeZone(identifier: "Australia/Sydney")!
    private let us = Locale(identifier: "en_US")
    private var choices: [UpdateChoice] {
        [UpdateChoice(id: "now", label: "Now", at: t0, votes: 0),
         UpdateChoice(id: "1h", label: "In 1 hour", at: t0 + 3600, votes: 1),
         UpdateChoice(id: "night", label: "Tonight at 3 am", at: t0 + 7 * 3600, votes: 2),
         UpdateChoice(id: "tomorrow", label: "Tomorrow", at: t0 + 24 * 3600, votes: 0)]
    }
    private var voting: UpdateNotice { UpdateNotice(state: "voting", closesAt: t0 + 3000, installAt: nil, summary: ["Fix subtitles"], choices: choices, decided: nil) }

    func testClockIsInTheViewersZone() {
        XCTAssertEqual(UpdateVoteLogic.clock(t0, timeZone: utc, locale: us), "8:00 AM")
        XCTAssertEqual(UpdateVoteLogic.clock(t0, timeZone: sydney, locale: us), "7:00 PM")
    }

    func testNightAndTomorrowCarryLocalTime() {
        XCTAssertEqual(UpdateVoteLogic.choiceText(choices[0], timeZone: utc, locale: us), "Now")
        XCTAssertEqual(UpdateVoteLogic.choiceText(choices[2], timeZone: utc, locale: us), "Tonight \u{00B7} 3:00 PM")
        XCTAssertEqual(UpdateVoteLogic.buttonText(choices[2], timeZone: sydney, locale: us), "Tonight \u{00B7} 2:00 AM \u{00B7} 2")
        XCTAssertEqual(UpdateVoteLogic.buttonText(choices[1], timeZone: utc, locale: us), "In 1 hour \u{00B7} 1")
        XCTAssertEqual(UpdateVoteLogic.choiceText(choices[3], timeZone: sydney, locale: us), "Tomorrow \u{00B7} 7:00 PM")
    }

    func testLines() {
        XCTAssertTrue(UpdateVoteLogic.line(voting, now: t0, timeZone: utc, locale: us).hasSuffix("Voting closes in 50 min."))
        XCTAssertTrue(UpdateVoteLogic.line(voting, now: t0 + 2990, timeZone: utc, locale: us).hasSuffix("Voting closes in 1 min."))
        let decided = UpdateNotice(state: "decided", closesAt: t0 + 3000, installAt: t0 + 3600, summary: [], choices: choices, decided: "1h")
        XCTAssertEqual(UpdateVoteLogic.line(decided, now: t0, timeZone: utc, locale: us), "The update goes in at 9:00 AM, or earlier if nobody is watching. You'll get a 30 second warning.")
        XCTAssertTrue(UpdateVoteLogic.line(decided, now: t0, timeZone: sydney, locale: us).hasPrefix("The update goes in at 8:00 PM"))
    }

    func testUrgentHasNoVote() {
        let urgent = UpdateNotice(state: "urgent", closesAt: t0 + 3000, installAt: t0 + 300, summary: [], choices: choices, decided: nil)
        XCTAssertTrue(UpdateVoteLogic.line(urgent, now: t0).hasPrefix("An urgent fix is going in, in 5 minutes."))
        XCTAssertTrue(UpdateVoteLogic.line(urgent, now: t0 + 270).hasPrefix("An urgent fix is going in, in 30 s."))
        XCTAssertTrue(UpdateVoteLogic.line(urgent, now: t0 + 400).hasPrefix("An urgent fix is going in."))
        XCTAssertFalse(UpdateVoteLogic.canVote(urgent, now: t0))
    }

    func testVotingIsOnlyOpenWhileItLasts() {
        XCTAssertTrue(UpdateVoteLogic.canVote(voting, now: t0))
        XCTAssertFalse(UpdateVoteLogic.canVote(voting, now: t0 + 3001))
        XCTAssertFalse(UpdateVoteLogic.canVote(nil, now: t0))
    }

    func testSelected() {
        XCTAssertEqual(UpdateVoteLogic.selected(voting, myVote: "1h"), "1h")
        XCTAssertNil(UpdateVoteLogic.selected(voting, myVote: "gone"))
        let decided = UpdateNotice(state: "decided", closesAt: 0, installAt: t0, summary: [], choices: choices, decided: "night")
        XCTAssertEqual(UpdateVoteLogic.selected(decided, myVote: nil), "night")
    }

    func testOlderServersSendNoUpdate() throws {
        let old = try JSONDecoder().decode(ServerNotice.self, from: Data(#"{"restartAt":null}"#.utf8))
        XCTAssertNil(old.update)
        let n = try JSONDecoder().decode(ServerNotice.self, from: Data(#"{"restartAt":null,"update":{"state":"voting","closesAt":5,"installAt":null,"summary":["a"],"choices":[{"id":"now","label":"Now","at":7,"votes":2}],"decided":null,"extra":1}}"#.utf8))
        XCTAssertEqual(n.update?.choices.first?.votes, 2)
        XCTAssertEqual(n.update?.choices.first?.at, 7)
    }
}
