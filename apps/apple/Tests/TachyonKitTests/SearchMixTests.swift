import XCTest
@testable import TachyonKit

final class SearchMixTests: XCTestCase {
    func testScoresExactStartsWithContains() {
        XCTAssertEqual(SearchMix.score(query: "ted", title: "Ted"), 0)
        XCTAssertEqual(SearchMix.score(query: "ted", title: "Ted: The Animated Series"), 1)
        XCTAssertEqual(SearchMix.score(query: "ted", title: "Bill & Ted"), 2)
        XCTAssertEqual(SearchMix.score(query: "ted", title: "Something else"), 3)
        XCTAssertEqual(SearchMix.score(query: "amelie", title: "Am\u{00E9}lie"), 0)
    }

    func testRankKeepsLibraryFirstOnATie() {
        let out = SearchMix.rank(["Ted Lasso", "Ted: The Animated Series", "Bill and Ted", "Ted", "Ted (request)"], query: "ted") { $0 }
        XCTAssertEqual(out, ["Ted", "Ted Lasso", "Ted: The Animated Series", "Ted (request)", "Bill and Ted"])
        XCTAssertEqual(SearchMix.rank(["b", "a"], query: "zzz") { $0 }, ["b", "a"])
    }

    func testPillSaysRequestedOnceAsked() {
        XCTAssertEqual(SearchPill.forRequest(status: "pending"), .requested)
        XCTAssertEqual(SearchPill.forRequest(status: "none"), .request)
        XCTAssertEqual(SearchPill.forRequest(status: nil), .request)
        XCTAssertEqual(SearchPill.request.label, "Request")
    }

    func testMixesTitlesBestMatchFirst() throws {
        let card = try JSONDecoder().decode(TitleCard.self, from: Data(Fixtures.titleCard.replacingOccurrences(of: "The Office", with: "Ted Lasso").utf8))
        let hit = RequestHit(mediaType: "tv", tmdbId: 1, title: "Ted: The Animated Series")
        let exact = RequestHit(mediaType: "movie", tmdbId: 2, title: "Ted")
        let owned = RequestHit(mediaType: "movie", tmdbId: 3, title: "Ted Lasso", titleId: "t1")
        let out = SearchMix.titles(library: [card], requestable: [hit, exact, owned], query: "ted")
        let names = out.map { e -> String in
            switch e {
            case .library(let c): return c.title
            case .request(let h): return h.title
            }
        }
        XCTAssertEqual(names, ["Ted", "Ted Lasso", "Ted: The Animated Series"])
    }

    func testFilmsRequestInOneTapShowsOpenTheirPage() {
        XCTAssertTrue(SearchChips.requestsInOneTap(mediaType: "movie"))
        XCTAssertFalse(SearchChips.requestsInOneTap(mediaType: "tv"))
    }

    func testPlayChipStartsAFilmItselfAndAShowAtItsNextEpisode() {
        XCTAssertEqual(SearchChips.playTargetId(isShow: false, id: "m1", nextId: nil), "m1")
        XCTAssertEqual(SearchChips.playTargetId(isShow: true, id: "s1", nextId: "e5"), "e5")
        XCTAssertEqual(SearchChips.playTargetId(isShow: true, id: "s1", nextId: nil), "s1")
    }
}
