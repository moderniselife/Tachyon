import XCTest
@testable import TachyonKit

final class CategoriesTests: XCTestCase {
    func testReadsACategoryPageWithFieldsLeftOut() throws {
        let p = try JSONDecoder().decode(CategoryPage.self, from: Data("""
        {"id":"heist","name":"Heist","libraryCount":42,"narrow":[{"id":"shows","name":"Shows","count":9}],"nextCursor":"24"}
        """.utf8))
        XCTAssertEqual(p.libraryCount, 42)
        XCTAssertEqual(p.narrow.first?.count, 9)
        XCTAssertEqual(p.items, [])
        XCTAssertEqual(p.toRequest, [])
        XCTAssertNil(p.only)
        XCTAssertEqual(p.description, "")
    }

    func testReadsWhatHomeSaysAboutARow() throws {
        let about = try JSONDecoder().decode([String: RowAbout].self, from: Data("""
        {"category:short":{"subtitle":"Under 90 minutes","category":"short","tags":{"t1":"84 min"}},"for-you:1":{}}
        """.utf8))
        XCTAssertEqual(about["category:short"]?.tags["t1"], "84 min")
        XCTAssertEqual(about["for-you:1"]?.requests, [])
        XCTAssertNil(about["for-you:1"]?.category)
    }

    func testReadsNewHotForYou() throws {
        let n = try JSONDecoder().decode(NewHotForYou.self, from: Data("""
        {"region":"AU","regionName":"Australia","chips":[{"id":"all","name":"Everything"}],"chip":"all",
         "coming":[{"date":"2026-12-18","title":"Severance","reason":"You watched season 1","tags":"Drama","backdrop":null,
                    "titleId":"t9","mediaType":"tv","tmdbId":95396,"action":"remind"}],
         "watching":[],"arrived":[]}
        """.utf8))
        XCTAssertEqual(n.coming.first?.action, "remind")
        XCTAssertNil(n.top)
        XCTAssertEqual(CategoryText.dayParts("2026-12-18").day, "18")
        XCTAssertEqual(CategoryText.dayParts("not a date").day, "")
    }

    func testShortCounts() {
        XCTAssertEqual(CategoryText.shortCount(999), "999")
        XCTAssertEqual(CategoryText.shortCount(1234), "1.2K")
        XCTAssertEqual(CategoryText.shortCount(12_600), "13K")
    }
}

final class HideCategoriesTests: XCTestCase {
    private var client: TachyonClient!

    override func setUp() {
        super.setUp()
        MockURLProtocol.requests = []
        MockURLProtocol.handler = nil
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockURLProtocol.self]
        client = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "tok", profileId: "p1", session: URLSession(configuration: cfg))
    }

    func testReadsWhatCanBeHiddenAndSavesTheWholeList() async throws {
        let body = #"{"categories":[{"id":"anime","name":"Anime","group":"Genres","hidden":true},{"id":"dark","name":"Dark","group":"Moods","hidden":false}]}"#
        MockURLProtocol.handler = { _ in (200, body) }
        let rows = try await client.hiddenCategories()
        XCTAssertEqual(rows.map(\.id), ["anime", "dark"])
        XCTAssertEqual(rows.map(\.hidden), [true, false])
        let saved = try await client.setHiddenCategories(["anime", "dark"])
        XCTAssertEqual(saved.count, 2)
        let put = try XCTUnwrap(MockURLProtocol.requests.last)
        XCTAssertEqual(put.httpMethod, "PUT")
        XCTAssertEqual(put.url?.path, "/api/v1/categories/hidden")
        let sent = try XCTUnwrap(put.httpBody ?? put.httpBodyStream.map { s -> Data in
            s.open(); defer { s.close() }
            var d = Data(); var buf = [UInt8](repeating: 0, count: 1024)
            while s.hasBytesAvailable { let n = s.read(&buf, maxLength: 1024); if n <= 0 { break }; d.append(buf, count: n) }
            return d
        })
        XCTAssertEqual(String(data: sent, encoding: .utf8), #"{"ids":["anime","dark"]}"#)
    }

    func testLibraryAndSearchSendTheCategories() async throws {
        MockURLProtocol.handler = { _ in (200, Fixtures.page(items: [Fixtures.titleCard], next: nil)) }
        _ = try await client.libraryTitles(id: "lib1", categories: ["action", "british"])
        let q = Dictionary(uniqueKeysWithValues: (URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.last?.url), resolvingAgainstBaseURL: false)?.queryItems ?? []).map { ($0.name, $0.value ?? "") })
        XCTAssertEqual(q["categories"], "action,british")
        _ = try await client.libraryTitles(id: "lib1")
        let none = URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.last?.url), resolvingAgainstBaseURL: false)?.queryItems ?? []
        XCTAssertFalse(none.contains { $0.name == "categories" })
        MockURLProtocol.handler = { _ in (200, #"{"items":[]}"#) }
        _ = try await client.search("cartoon", categories: ["anime"])
        let s = URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.last?.url), resolvingAgainstBaseURL: false)?.queryItems ?? []
        XCTAssertEqual(s.first { $0.name == "categories" }?.value, "anime")
        XCTAssertFalse(s.contains { $0.name == "match" }, "one category, nothing to match")
        // Match any: several categories, in any of them; Match all (the default) sends nothing
        MockURLProtocol.handler = { _ in (200, Fixtures.page(items: [Fixtures.titleCard], next: nil)) }
        _ = try await client.libraryTitles(id: "lib1", categories: ["horror", "rom-coms"], matchAny: true)
        let a = URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.last?.url), resolvingAgainstBaseURL: false)?.queryItems ?? []
        XCTAssertEqual(a.first { $0.name == "match" }?.value, "any")
        _ = try await client.libraryTitles(id: "lib1", categories: ["horror", "rom-coms"])
        let d = URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.last?.url), resolvingAgainstBaseURL: false)?.queryItems ?? []
        XCTAssertFalse(d.contains { $0.name == "match" })
        MockURLProtocol.handler = { _ in (200, Fixtures.page(items: [Fixtures.titleCard], next: nil)) }
        _ = try await client.watchlist(kind: "movie")
        let w = URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.last?.url), resolvingAgainstBaseURL: false)?.queryItems ?? []
        XCTAssertEqual(w.first { $0.name == "kind" }?.value, "movie")
    }

    func testPillsAreGenresMoodsAndPlacesWithThePickedFirst() {
        func g(_ id: String, _ ids: [String]) -> CategoryGroup {
            CategoryGroup(id: id, name: id, items: ids.map { CategoryRef(id: $0, name: $0, count: 1) })
        }
        let pills = CategoryPills.pills([g("genres", ["action", "zombies"]), g("moods", ["dark"]), g("length", ["under-90"]), g("madeIn", ["korea"])])
        XCTAssertEqual(pills.map(\.id), ["action", "zombies", "dark", "korea"])
        XCTAssertEqual(CategoryPills.ordered(pills, selected: ["dark"]).map(\.id), ["dark", "action", "zombies", "korea"])
        XCTAssertEqual(CategoryPills.toggled(["a"], "b"), ["a", "b"])
        XCTAssertEqual(CategoryPills.toggled(["a", "b"], "a"), ["b"])
    }
}

final class PickRequestTests: XCTestCase {
    func testKnowsWhatWasAlreadyRequested() throws {
        let row = try JSONDecoder().decode(PickRequestRow.self, from: Data("""
        {"id":"books-request-trending","title":"Trending to request","after":1,"items":[
          {"kind":"book","id":"OL1W","title":"Atomic Habits","subtitle":"James Clear","image":null,"requested":"searching"},
          {"kind":"book","id":"OL2W","title":"Dune"}]}
        """.utf8))
        XCTAssertEqual(row.items.map(\.requested), ["searching", nil])
    }
}

final class MusicPageTests: XCTestCase {
    func testReadsAnArtistsPage() throws {
        let p = try JSONDecoder().decode(MusicArtistPage.self, from: Data("""
        {"artist":{"mbid":"a","name":"Daft Punk","image":null,"country":"FR"},"requested":null,
         "songs":[{"id":"dz:1","title":"Get Lucky","artist":"Daft Punk","album":"Random Access Memories","seconds":369,"inLibrary":false}],
         "albums":[{"mbid":"b","title":"Discovery","artist":"Daft Punk","year":2001,"type":"Album","studio":true,"cover":"","inLibrary":true}]}
        """.utf8))
        XCTAssertEqual(p.songs.first?.meta(withAlbum: true), "Random Access Memories \u{00B7} 6:09")
        XCTAssertEqual(p.songs.first?.meta(withAlbum: false), "6:09")
        XCTAssertEqual(p.albums.first?.inLibrary, true)
        XCTAssertEqual(p.singles, [])
    }

    func testPageLine() throws {
        let p = try JSONDecoder().decode(CategoryPage.self, from: Data("""
        {"id":"crime","name":"Crime","description":"Crews and vaults.","libraryCount":6311,"requestCount":7122,
         "toRequest":[{"mediaType":"movie","tmdbId":1,"title":"Big"}]}
        """.utf8))
        XCTAssertEqual(CategoryText.pageLine(p), "Crews and vaults. 6,311 in your library, 7,122 more you can ask for.")
        let none = try JSONDecoder().decode(CategoryPage.self, from: Data(#"{"id":"x","name":"X","description":"Crews.","libraryCount":42}"#.utf8))
        XCTAssertEqual(CategoryText.pageLine(none), "Crews. 42 in your library.")
    }
}

final class CategoryTreeTests: XCTestCase {
    func testReadsALevelOfTheTreeWithItsBreadcrumbAndFlags() throws {
        let l = try JSONDecoder().decode(TreeLevel.self, from: Data("""
        {"parent":{"id":"thrillers.kw-bank-robbery","name":"Bank robbery","count":7,"path":[{"id":"thrillers","name":"Thrillers"}]},
         "items":[{"id":"thrillers.kw-bank-robbery.kw-vault","name":"Vault","count":5,"hiddenAbove":true,"future":1}],"nextCursor":"60"}
        """.utf8))
        XCTAssertEqual(l.parent?.path.first?.name, "Thrillers")
        XCTAssertEqual(l.items.first?.hiddenAbove, true)
        XCTAssertEqual(l.items.first?.hasChildren, false)
        XCTAssertEqual(l.nextCursor, "60")
        let r = try JSONDecoder().decode(CategoryRef.self, from: Data(#"{"id":"anime","name":"Anime","count":3}"#.utf8))
        XCTAssertFalse(r.hasChildren, "an older server leaves it out")
        let s = try JSONDecoder().decode(TreeLevel.self, from: Data(#"{"items":[{"id":"kw-heist","name":"Heist","count":9,"path":["Thrillers"],"hasChildren":true}]}"#.utf8))
        XCTAssertEqual(s.items.first?.ref.hasChildren, true)
        XCTAssertEqual(s.items.first?.path, ["Thrillers"])
    }
}
