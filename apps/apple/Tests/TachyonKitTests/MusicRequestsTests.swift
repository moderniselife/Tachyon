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

final class PicksTests: XCTestCase {
    func testReadsMusicPicks() throws {
        let p = try JSONDecoder().decode(MusicPicks.self, from: Data("""
        {"rows":[{"id":"music-recent","title":"Jump back in","items":[
          {"id":"5","title":"OK Computer","artist":"Radiohead","artistId":"2","year":1997,"genre":"Rock","compilation":false,"trackCount":12,"durationMs":3200000,
           "art":{"poster":null,"backdrop":null,"thumb":null,"bg":"#222","ink":"#fff"},"meta":"1997"}]}],
         "suggestedArtists":[{"mbid":"c","name":"Portishead"}]}
        """.utf8))
        XCTAssertEqual(p.rows.first?.title, "Jump back in")
        XCTAssertEqual(p.rows.first?.items.first?.title, "OK Computer")
        XCTAssertEqual(p.suggestedArtists.first?.name, "Portishead")
    }

    func testReadsNewPicksFieldsAndOldServers() throws {
        let old = try JSONDecoder().decode(MusicPicks.self, from: Data(#"{"rows":[],"suggestedArtists":[]}"#.utf8))
        XCTAssertNil(old.pick)
        XCTAssertNil(old.genres)
        let p = try JSONDecoder().decode(BookPicks.self, from: Data("""
        {"rows":[],"suggestedBooks":[],"suggestedTitle":"Trending to request","canRequest":true,
         "genres":[{"id":"fantasy","name":"Fantasy"}],
         "empty":{"title":"No audiobooks yet","message":"Request one below.","canRequest":true},"pick":null}
        """.utf8))
        XCTAssertEqual(p.genres?.first?.name, "Fantasy")
        XCTAssertEqual(p.empty?.title, "No audiobooks yet")
        XCTAssertEqual(p.suggestedTitle, "Trending to request")
        XCTAssertNil(p.pick)
    }

    func testReadsEmptyBookPicks() throws {
        let p = try JSONDecoder().decode(BookPicks.self, from: Data(#"{"rows":[],"suggestedBooks":[]}"#.utf8))
        XCTAssertTrue(p.rows.isEmpty)
    }
}

final class RequestProgressTests: XCTestCase {
    func testReadsAFilmDownloading() throws {
        let r = try JSONDecoder().decode(MediaRequest.self, from: Data("""
        {"id":"1","title":"Film","mediaType":"movie","status":"sent","progress":
          {"state":"downloading","label":"Downloading","percent":40,"speedBps":20000000,"etaSecs":120,"episodes":null,"parts":[]}}
        """.utf8))
        let p = try XCTUnwrap(r.progress)
        XCTAssertEqual(RequestProgressLogic.line(p), "Downloading \u{00B7} 40% \u{00B7} 20 MB/s \u{00B7} 2 min left")
        XCTAssertEqual(RequestProgressLogic.fraction(p), 0.4)
        XCTAssertTrue(RequestProgressLogic.isMoving(p))
        XCTAssertNil(RequestProgressLogic.episodes(p))
    }

    func testASeasonPackIsOneBarWithItsEpisodes() throws {
        let r = try JSONDecoder().decode(MediaRequest.self, from: Data("""
        {"id":"2","title":"Show","mediaType":"tv","status":"sent","progress":
          {"state":"queued","label":"Queued at Real-Debrid","percent":0,"episodes":{"done":3,"total":10},"parts":[{"name":"x"}]}}
        """.utf8))
        let p = try XCTUnwrap(r.progress)
        XCTAssertEqual(RequestProgressLogic.line(p), "Queued at Real-Debrid")
        XCTAssertEqual(RequestProgressLogic.episodes(p), "3 of 10 episodes in")
    }

    func testOlderServersAndMissingNumbersStillWork() throws {
        let old = try JSONDecoder().decode(MediaRequest.self, from: Data(#"{"id":"3","title":"Old","status":"sent"}"#.utf8))
        XCTAssertNil(old.progress)
        XCTAssertFalse(RequestProgressLogic.isMoving(old.progress))
        let sent = try JSONDecoder().decode(MusicRequestList.self, from: Data("""
        {"canManage":false,"requests":[{"id":"4","kind":"album","mbid":"b","title":"T","watch":false,"status":"sent",
          "progress":{"state":"sent","label":"Sent to the download client","percent":null}}]}
        """.utf8))
        let p = try XCTUnwrap(sent.requests.first?.progress)
        XCTAssertNil(RequestProgressLogic.fraction(p), "no percentage, so no bar")
        XCTAssertEqual(RequestProgressLogic.line(p), "Sent to the download client")
        XCTAssertEqual(RequestProgressLogic.eta(20), "under a minute left")
        XCTAssertEqual(RequestProgressLogic.eta(4500), "1 h 15 min left")
        XCTAssertEqual(RequestProgressLogic.speed(800_000), "800 KB/s")
    }
}
