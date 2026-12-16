import XCTest
import TachyonKit

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

/// Top 10 titles that aren't here: who asked, Notify me, My List; and the default profile.
final class ListsAndDefaultsTests: XCTestCase {
    private func item(_ extra: String = "") throws -> ChartItem {
        try decode(ChartItem.self, #"{"rank": 3, "mediaType": "movie", "tmdbId": 7, "title": "Rio", "year": 2011, "titleId": null\#(extra)}"#)
    }

    func testRequestWhenNobodyAsked() throws {
        let s = ChartRequestState(try item())
        XCTAssertEqual(s.requested, .none)
        XCTAssertEqual(s.primary, "Request")
        XCTAssertFalse(s.primaryDone)
        XCTAssertEqual(ChartRequestState.badge(try item()), "Not here yet")
    }

    func testKnowsYouAskedAfterAReload() throws {
        let s = ChartRequestState(try item(#", "requested": "mine""#))
        XCTAssertEqual(s.primary, "Requested")
        XCTAssertTrue(s.primaryDone)
        XCTAssertEqual(ChartRequestState(try item(), created: "pending").requested, .mine)
    }

    func testRequestedPageSaysWhereTheRequestIs() throws {
        let mine = try item(#", "requested": "mine""#)
        XCTAssertEqual(ChartRequestState(mine, requestStatus: "pending").status, "Waiting for approval")
        XCTAssertEqual(ChartRequestState(mine, requestStatus: "sent").status, "Downloading")
        XCTAssertEqual(ChartRequestState(try item(), created: "pending").status, "Waiting for approval")
        XCTAssertEqual(TmdbRequests.statusLabel("failed"), "Not found yet")
    }

    func testNotifyMeWhenSomeoneElseAsked() throws {
        let s = ChartRequestState(try item(#", "requested": "others""#))
        XCTAssertEqual(s.primary, "Requested · Notify me")
        XCTAssertFalse(s.primaryDone)
        let on = ChartRequestState(try item(#", "requested": "others", "wanted": true"#))
        XCTAssertTrue(on.primaryDone)
        XCTAssertTrue(on.onList)
        let raced = ChartRequestState(try item(), created: "watching")
        XCTAssertEqual(raced.requested, .others)
        XCTAssertTrue(raced.onList)
        XCTAssertEqual(ChartRequestState.badge(try item(#", "requested": "others""#)), "Requested")
    }

    func testWantedBecomesAChartItem() throws {
        let w = try decode(WantedItem.self, #"{"mediaType": "tv", "tmdbId": 9, "title": "Silo", "year": 2023, "poster": null, "createdAt": "2026-12-15T00:00:00Z"}"#)
        XCTAssertEqual(w.chartItem.wanted, true)
        XCTAssertEqual(ChartRequestState(w.chartItem).status, "On your list: you'll be told when it's here")
        XCTAssertEqual(ChartRequestState(w.chartItem).primary, "Request all seasons")
    }

    func testDefaultProfileOpensUnlessItNeedsAPin() throws {
        let r = try decode(LoginResponse.self, #"""
        {"token": "t", "user": {"id": "u1", "name": "joe", "admin": false},
         "profiles": [{"id": "p1", "name": "Joe", "hasPin": true, "isDefault": false}, {"id": "p2", "name": "Family", "isDefault": true}]}
        """#)
        XCTAssertEqual(ProfileStart.profile(in: r.profiles, boundProfileId: nil)?.id, "p2")
        let pinned = try decode(LoginResponse.self, #"""
        {"token": "t", "user": {"id": "u1", "name": "joe", "admin": false},
         "profiles": [{"id": "p1", "name": "Joe", "hasPin": true, "isDefault": true}, {"id": "p2", "name": "Family"}]}
        """#)
        XCTAssertNil(ProfileStart.profile(in: pinned.profiles, boundProfileId: nil))
        XCTAssertEqual(ProfileStart.profile(in: pinned.profiles, boundProfileId: "p1")?.id, "p1")
    }
}
