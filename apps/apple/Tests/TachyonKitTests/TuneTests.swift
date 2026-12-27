import XCTest
import TachyonKit

final class TuneTests: XCTestCase {
    func testDecodesACardWithAndWithoutTheExtras() throws {
        let json = ##"{"id":"7","kind":"movie","title":"Heat","year":1995,"art":{"poster":null,"backdrop":"/b","thumb":null,"bg":"#000","ink":"#fff"},"runtimeMin":170,"rating":8.3,"trailerKey":"abc"}"##
        let card = try JSONDecoder().decode(TuneCard.self, from: Data(json.utf8))
        XCTAssertEqual(card.facts, "1995 · 170 min · ★ 8.3")
        XCTAssertEqual(card.trailerKey, "abc")
        XCTAssertNil(card.overview)
    }

    func testGenresCycleLoveAvoidNeither() {
        let loved = GenrePicks().cycled("family")
        XCTAssertEqual(loved, GenrePicks(love: ["family"]))
        let avoided = loved.cycled("family")
        XCTAssertEqual(avoided, GenrePicks(avoid: ["family"]))
        XCTAssertEqual(avoided.cycled("family"), GenrePicks())
    }
}
