import XCTest
@testable import TachyonKit

final class MusicRequestsTests: XCTestCase {
    func testReadsTheServersAnswers() throws {
        let s = try JSONDecoder().decode(MusicSearchResult.self, from: Data("""
        {"artists":[{"mbid":"a","name":"Radiohead","country":"GB","disambiguation":null,"requested":null}],
         "albums":[{"mbid":"b","title":"OK Computer","artist":"Radiohead","artistMbid":"a","year":1997,"type":"Album","studio":true,"cover":"https://x","inLibrary":false,"requested":"sent"}]}
        """.utf8))
        XCTAssertEqual(s.artists.first?.name, "Radiohead")
        XCTAssertEqual(s.albums.first?.meta, "Radiohead \u{00B7} 1997 \u{00B7} Album")
        XCTAssertEqual(s.albums.first?.requested, "sent")
        let st = try JSONDecoder().decode(RequestsStatus.self, from: Data(#"{"enabled":true,"canRequest":true,"music":true}"#.utf8))
        XCTAssertTrue(st.music)
        let old = try JSONDecoder().decode(RequestsStatus.self, from: Data(#"{"enabled":true,"canRequest":true}"#.utf8))
        XCTAssertFalse(old.music, "an older server says nothing about music")
    }

    func testLabelsAndOwnList() throws {
        XCTAssertEqual(MusicLogic.statusLabel("sent"), "Downloading")
        let list = try JSONDecoder().decode(MusicRequestList.self, from: Data("""
        {"canManage":false,"requests":[
          {"id":"1","kind":"artist","mbid":"a","title":"Radiohead","artist":"Radiohead","watch":true,"status":"approved","userName":"joe","createdAt":"2026-12-15T00:00:00Z"},
          {"id":"2","kind":"album","mbid":"b","title":"OK Computer","artist":"Radiohead","year":1997,"watch":false,"parentId":"1","status":"sent","detail":"Sent x (FLAC)","userName":"joe","createdAt":"2026-12-15T00:00:00Z"}]}
        """.utf8))
        XCTAssertEqual(MusicLogic.own(list.requests).count, 2)
        XCTAssertEqual(MusicAlbum(mbid: "c", title: "x", type: "EP").meta, "EP")
    }
}

final class BookRequestsTests: XCTestCase {
    func testReadsBooks() throws {
        let s = try JSONDecoder().decode(BookSearchResult.self, from: Data("""
        {"books":[{"work":"OL893415W","title":"Dune","author":"Frank Herbert","year":1965,"cover":null,"inLibrary":false,"requested":null}]}
        """.utf8))
        XCTAssertEqual(s.books.first?.meta, "Frank Herbert \u{00B7} 1965")
        XCTAssertEqual(BookLogic.kindLabel("ebook"), "E-book")
        let st = try JSONDecoder().decode(RequestsStatus.self, from: Data(#"{"enabled":true,"canRequest":true,"music":true,"books":true}"#.utf8))
        XCTAssertTrue(st.books)
    }
}
