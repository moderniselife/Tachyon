import XCTest
@testable import TachyonKit

final class HistoryImportTests: XCTestCase {
    func testReadsStatusAndDescribes() throws {
        let s = try JSONDecoder().decode(HistoryImports.self, from: Data("""
        {"running":false,"last":{"source":"netflix","rows":900,"titles":240,"matched":212,"notFound":28,"inLibrary":31,"markedWatched":40,"at":"2026-12-16T00:00:00Z"},
         "sources":[{"source":"netflix","titles":212,"lastWatched":null}]}
        """.utf8))
        XCTAssertEqual(s.sources.first?.titles, 212)
        XCTAssertEqual(HistoryImportText.describe(s.last!), "Found 212 of 240 titles. 31 are on this server; 40 films and episodes marked watched.")
        let running = try JSONDecoder().decode(HistoryImports.self, from: Data(#"{"running":true,"done":3,"total":10}"#.utf8))
        XCTAssertTrue(running.running)
        XCTAssertEqual(running.sources, [])
    }

    func testKnowsANetflixFile() {
        XCTAssertEqual(HistoryImportText.source(fileName: "NetflixViewingHistory.csv", text: ""), "netflix")
        XCTAssertEqual(HistoryImportText.source(fileName: "history.csv", text: "\u{FEFF}\"Title\",\"Date\"\n"), "netflix")
        XCTAssertEqual(HistoryImportText.source(fileName: "mine.csv", text: "name,watched\n"), "csv")
        XCTAssertEqual(HistoryImportText.sourceName("trakt"), "Trakt")
    }
}
