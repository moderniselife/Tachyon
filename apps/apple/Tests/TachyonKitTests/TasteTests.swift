import XCTest
import TachyonKit

final class TasteTests: XCTestCase {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    private let card = ##""id":"7","kind":"movie","title":"Arrival","year":2016,"badge":null,"art":{"poster":"/p","backdrop":"/b","thumb":null,"bg":"#112233","ink":"#FFFFFF"},"meta":"2016","progress":null,"playable":true"##

    func testDiscoverPage() throws {
        let json = """
        {"pick":{\(card),"reason":"Because you liked Interstellar","overview":"Talks with visitors.","logo":null},
         "genres":[{"id":"scifi","name":"Sci-fi","art":"/b"}],
         "rows":[{"id":"because:1","title":"Because you liked Interstellar","style":"poster","items":[{\(card),"reason":null}]},
                 {"id":"hidden","title":"Hidden in your library","subtitle":"Well reviewed, never played here","style":"landscape","items":[{\(card),"reason":"Because you love sci-fi"}]}],
         "personalised":true}
        """
        let p = try decode(DiscoverPage.self, json)
        XCTAssertEqual(p.pick?.card.title, "Arrival")
        XCTAssertEqual(p.pick?.reason, "Because you liked Interstellar")
        XCTAssertEqual(p.rows.count, 2)
        XCTAssertFalse(p.rows[0].landscape)
        XCTAssertTrue(p.rows[1].landscape)
        XCTAssertNil(p.rows[0].items[0].reason)
        XCTAssertEqual(p.rows[1].items[0].reason, "Because you love sci-fi")
        XCTAssertEqual(p.genres.first?.id, "scifi")
        XCTAssertTrue(p.personalised)
        XCTAssertTrue(p.requestRows.isEmpty, "an older server sends none")
    }

    func testDiscoverRequestRowsSitAmongTheLibraryRows() throws {
        let json = """
        {"pick":null,"genres":[],"personalised":true,
         "rows":[{"id":"a","title":"A","style":"poster","items":[]},{"id":"b","title":"B","style":"poster","items":[]}],
         "requestRows":[{"id":"r","title":"More like Arrival","subtitle":"Not on the server yet: ask for one","after":1,
           "items":[{"mediaType":"movie","tmdbId":329865,"title":"Dune","year":2021,"poster":"https://image.tmdb.org/t/p/w342/d.jpg","requested":true},
                    {"mediaType":"tv","tmdbId":95396,"title":"Severance","year":null,"poster":null}]}]}
        """
        let p = try decode(DiscoverPage.self, json)
        XCTAssertEqual(p.sections.map(\.id), ["library-a", "request-r", "library-b"])
        let items = p.requestRows[0].items
        XCTAssertTrue(items[0].requested)
        XCTAssertFalse(items[1].requested, "missing means not requested")
        XCTAssertEqual(items[1].id, "tv-95396")
    }

    func testTaste() throws {
        let t = try decode(Taste.self, ##"{"needsOnboarding":true,"onboarded":false,"skipped":false,"genres":{"love":["comedy"],"avoid":["horror"]},"titles":[{\##(card)}]}"##)
        XCTAssertTrue(t.needsOnboarding)
        XCTAssertEqual(t.genres.avoid, ["horror"])
        XCTAssertEqual(t.titles.first?.id, "7")
    }

    func testTasteUpdateLeavesOutWhatDidNotChange() throws {
        let data = try JSONEncoder().encode(TasteUpdate(skip: true))
        let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        XCTAssertEqual(obj?["skip"] as? Bool, true)
        XCTAssertNil(obj?["genres"], "a skip doesn't wipe the genres")
        XCTAssertNil(obj?["titles"])
    }

    func testEpisodeRatingAndCredits() throws {
        let e = try decode(EpisodeCard.self, """
        {"id":"e1","kind":"episode","title":"Woe's Hollow","year":null,"badge":null,"art":{"poster":null,"backdrop":null,"thumb":null,"bg":"#000000","ink":"#FFFFFF"},"meta":"","progress":null,"playable":true,
         "showId":"s1","showTitle":"Severance","seasonNumber":2,"episodeNumber":4,"absoluteNumber":null,"code":"S02 E04","durationMs":null,"positionMs":null,"watched":false,"ready":false,"overview":null,
         "rating":8.4,"credits":{"directors":["Ben Stiller"],"writers":[],"guestStars":[{"name":"Christopher Walken","character":"Burt"}]}}
        """)
        XCTAssertEqual(e.rating, 8.4)
        XCTAssertEqual(e.credits?.line, "Directed by Ben Stiller \u{00B7} Guest starring Christopher Walken")
        let plain = try decode(EpisodeCard.self, Fixtures.episodeCard)
        XCTAssertNil(plain.rating)
        XCTAssertNil(plain.credits)
    }

    func testAConversionIsToldOnceAndJoinsTheEpisodeNote() {
        var n = StartNotes()
        XCTAssertEqual(n.text(episode: nil, conversion: "Converting A."), "Converting A.")
        XCTAssertNil(n.text(episode: nil, conversion: "Converting A."))
        XCTAssertEqual(n.text(episode: "Now on S1E8.", conversion: "Converting B."), "Now on S1E8. Converting B.")
        XCTAssertEqual(n.text(episode: "Now on S1E9.", conversion: nil), "Now on S1E9.")
    }

    func testEpisodeNote() throws {
        let plain = try decode(EpisodeCard.self, Fixtures.episodeCard)
        XCTAssertNil(plain.note)
        let e = try decode(EpisodeCard.self, """
        {"id":"e7","kind":"episode","title":"Seven","year":null,"badge":null,"art":{"poster":null,"backdrop":null,"thumb":null,"bg":"#000000","ink":"#FFFFFF"},"meta":"","progress":null,"playable":true,
         "showId":"s1","showTitle":"Show","seasonNumber":1,"episodeNumber":7,"absoluteNumber":null,"code":"S01 E07","durationMs":null,"positionMs":null,"watched":false,"ready":false,"overview":null,
         "note":"Episode 6 isn't available, so it was skipped. Now on S1E7."}
        """)
        XCTAssertEqual(e.note, "Episode 6 isn't available, so it was skipped. Now on S1E7.")
    }

    func testRatingsLine() throws {
        let r = try decode(ExternalRatings.self, #"{"tmdb":8.4,"imdb":null,"rottenTomatoes":92,"metacritic":null}"#)
        XCTAssertEqual(r.line, "TMDB 8.4 \u{00B7} Rotten Tomatoes 92%")
    }
}
