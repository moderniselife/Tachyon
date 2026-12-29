import XCTest
@testable import TachyonKit

final class WhatToWatchTests: XCTestCase {
    func testReadsPicksAndShelves() throws {
        let w = try JSONDecoder().decode(WhatToWatch.self, from: Data("""
        {"picks":[{"id":"7","kind":"movie","title":"Paddington","year":2014,"badge":null,
                   "art":{"poster":null,"backdrop":null,"thumb":null,"bg":"#000000","ink":"#FFFFFF"},
                   "meta":"1h 35m","progress":null,"playable":true,
                   "reason":"Because you loved Up. A cozy pick, easy to settle into.","detail":"1 h 35 min","overview":"A bear."}],
         "loosened":["time","mood"],
         "shelves":[{"id":"gems","title":"Hidden gems you never opened","subtitle":"Well reviewed","style":"poster","items":[]}],
         "personalised":true}
        """.utf8))
        XCTAssertEqual(w.picks.first?.card.title, "Paddington")
        XCTAssertEqual(w.picks.first?.detail, "1 h 35 min")
        XCTAssertEqual(w.shelves.first?.title, "Hidden gems you never opened")
        XCTAssertEqual(w.loosenedNote, "Nothing fit that exactly, so I set aside the time and the mood.")
    }

    func testFieldsLeftOutStillDecode() throws {
        let w = try JSONDecoder().decode(WhatToWatch.self, from: Data("{}".utf8))
        XCTAssertEqual(w.picks, [])
        XCTAssertNil(w.loosenedNote)
        XCTAssertFalse(w.personalised)
    }

    func testAnswersBecomeTheQuery() {
        var a = WhatAnswers(kind: "movie", mood: "cozy", audience: "family")
        a.like = ["3", "4"]
        a.exclude = ["9"]
        let q = a.query
        XCTAssertEqual(q["kind"] ?? nil, "movie")
        XCTAssertEqual(q["like"] ?? nil, "3,4")
        XCTAssertEqual(q["exclude"] ?? nil, "9")
        XCTAssertNil(q["time"] ?? nil)
        XCTAssertNil(WhatAnswers().query["like"] ?? nil)
    }
}
