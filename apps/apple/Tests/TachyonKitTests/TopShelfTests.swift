import XCTest
@testable import TachyonKit

final class TopShelfTests: XCTestCase {
    func testLinksRoundTrip() {
        for link in [TopShelfLink.title("t1"), .play("e5")] {
            XCTAssertEqual(TopShelfLink(url: link.url), link)
        }
        XCTAssertEqual(TopShelfLink.title("t1").url.absoluteString, "tachyon://title/t1")
        XCTAssertEqual(TopShelfLink.play("e5").url.absoluteString, "tachyon://play/e5")
    }

    func testPartyAndLiveLinks() {
        XCTAssertEqual(TopShelfLink(url: URL(string: "tachyon://party/abc234")!), .party("ABC234"))
        XCTAssertEqual(TopShelfLink(url: URL(string: "TACHYON://party/ABC-234?x=1")!), .party("ABC234"))
        XCTAssertNil(TopShelfLink(url: URL(string: "tachyon://party/ABC")!))
        XCTAssertEqual(TopShelfLink(url: URL(string: "tachyon://live/ch%201")!), .live("ch 1"))
        for link in [TopShelfLink.party("ABC234"), .live("c9")] {
            XCTAssertEqual(TopShelfLink(url: link.url), link)
        }
    }

    func testSharedLinksCarryTheServer() {
        XCTAssertEqual(TopShelfLink(url: URL(string: "tachyon://title/t1?s=https%3A%2F%2Ftv.example.com%2F")!), .shared(.title, "t1", server: "https://tv.example.com"))
        XCTAssertEqual(TopShelfLink(url: URL(string: "tachyon://album/a1")!), .shared(.album, "a1", server: nil))
        XCTAssertEqual(TopShelfLink(url: URL(string: "tachyon://book/b1?s=ftp%3A%2F%2Fx")!), .shared(.book, "b1", server: nil))
        let link = TopShelfLink.shared(.book, "b1", server: "http://10.0.0.2:8790")
        XCTAssertEqual(TopShelfLink(url: link.url), link)
        XCTAssertTrue(TopShelfLink.sameServer("https://TV.example.com/", "https://tv.example.com"))
        XCTAssertFalse(TopShelfLink.sameServer("https://a.example.com", "https://b.example.com"))
    }

    func testOtherLinksAreIgnored() {
        XCTAssertNil(TopShelfLink(url: URL(string: "https://title/t1")!))
        XCTAssertNil(TopShelfLink(url: URL(string: "tachyon://settings/x")!))
        XCTAssertNil(TopShelfLink(url: URL(string: "tachyon://title")!))
    }

    func testSectionsComeFromContinueWatchingThenRecentlyAdded() throws {
        let home = try JSONDecoder().decode(HomeData.self, from: Data(Fixtures.home.utf8))
        let client = TachyonClient(baseURL: URL(string: "https://media.example.com")!, token: "tok")
        let sections = TopShelfBuilder.sections(from: home, client: client)

        XCTAssertEqual(sections.map(\.title), ["Continue watching", "Recently added"])
        let episode = try XCTUnwrap(sections.first?.entries.first)
        XCTAssertEqual(episode.title, "The Office · S02 E05")
        XCTAssertEqual(episode.progress, 0.46)
        XCTAssertEqual(episode.open, TopShelfLink.title("e5").url)
        XCTAssertEqual(episode.play, TopShelfLink.play("e5").url)
        // The episode has no thumb, so the backdrop stands in; the system loads it with no headers, so the token rides along.
        let image = try XCTUnwrap(episode.image2x?.absoluteString)
        XCTAssertTrue(image.hasPrefix("https://media.example.com/api/v1/art/b1?"), image)
        XCTAssertTrue(image.contains("token=tok") && image.contains("w=1280"), image)

        let show = try XCTUnwrap(sections.last?.entries.first)
        XCTAssertEqual(show.title, "The Office")
    }

    func testNoRowsMeansNoSections() throws {
        let home = try JSONDecoder().decode(HomeData.self, from: Data(Fixtures.heroNull.utf8))
        let client = TachyonClient(baseURL: URL(string: "https://media.example.com")!, token: "tok")
        XCTAssertTrue(TopShelfBuilder.sections(from: home, client: client).isEmpty)
    }
}
