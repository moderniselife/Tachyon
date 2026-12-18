import XCTest
@testable import TachyonKit

final class PlaylistImportTests: XCTestCase {
    func testReadsTheServersAnswer() throws {
        let l = try JSONDecoder().decode(PlaylistImports.self, from: Data("""
        {"enabled":true,"youtube":true,"limit":{"daily":200,"used":200,"remaining":0,"resumesAt":"2030-01-01T00:00:00Z"},
         "imports":[{"id":"7","playlistId":"3","title":"Road trip","syncMode":"mirror","state":"working","truncated":false,"maxTracks":2000,
           "progress":{"total":800,"ready":52,"requested":148,"queued":600,"finding":0,"notFound":0},
           "progressText":"52 of 800 ready, 148 requested, 600 waiting for tomorrow",
           "limitMessage":"Today's limit of 200 songs is used up.",
           "unmatched":[{"position":4,"title":"Song","artist":"Band","reason":"No match","status":"not_found"}]}]}
        """.utf8))
        XCTAssertEqual(l.limit.daily, 200)
        let i = try XCTUnwrap(l.imports.first)
        XCTAssertEqual(i.syncMode, "mirror")
        XCTAssertEqual(i.progress.queued, 600)
        XCTAssertEqual(i.unmatched.first?.reason, "No match")
        XCTAssertTrue(l.anyBusy)
        XCTAssertEqual(i.progress.fraction, 52.0 / 800.0, accuracy: 0.0001)
    }

    func testAnOlderServerWithoutImportsStillDecodes() throws {
        let l = try JSONDecoder().decode(PlaylistImports.self, from: Data("{}".utf8))
        XCTAssertTrue(l.imports.isEmpty)
        XCTAssertFalse(l.anyBusy)
        let i = try JSONDecoder().decode(PlaylistImport.self, from: Data(#"{"id":"1"}"#.utf8))
        XCTAssertEqual(i.syncMode, "off")
        XCTAssertEqual(ImportLogic.status(i), "Working on it")
    }

    func testRecognisesLinks() {
        XCTAssertTrue(ImportLogic.looksLikePlaylistLink("https://music.youtube.com/playlist?list=PLabc"))
        XCTAssertTrue(ImportLogic.looksLikePlaylistLink(" https://www.youtube.com/watch?v=x&list=PLabc "))
        XCTAssertFalse(ImportLogic.looksLikePlaylistLink("https://www.youtube.com/watch?v=x"))
        XCTAssertFalse(ImportLogic.looksLikePlaylistLink("https://example.com/?list=1"))
    }
}

final class MusicPlaylistTests: XCTestCase {
    func testReadsAnImportedPlaylistWithSongsOnTheirWay() throws {
        let d = try JSONDecoder().decode(MusicPlaylistDetail.self, from: Data("""
        {"id":"3","name":"Road trip","description":null,"trackCount":2,"durationMs":400000,"covers":["/a.jpg"],"updatedAt":"2030-01-01T00:00:00Z",
         "importId":"7","waiting":148,
         "items":[{"itemId":"11","id":"t1","title":"One","artist":"Band","album":"LP","albumId":"a1","durationMs":200000},
                  {"itemId":"12","id":"t1","title":"One","artist":"Band"}]}
        """.utf8))
        XCTAssertEqual(d.card.name, "Road trip")
        XCTAssertEqual(d.items.count, 2)
        XCTAssertEqual(d.items[0].track.title, "One")
        XCTAssertEqual(d.items[1].itemId, "12")
        XCTAssertEqual(d.importId, "7")
        XCTAssertTrue(PlaylistLogic.needsRefresh(d))
        XCTAssertEqual(PlaylistLogic.waitingText(148), "148 songs are still on their way")
    }

    func testAnOlderServerWithoutImportFieldsStillDecodes() throws {
        let d = try JSONDecoder().decode(MusicPlaylistDetail.self, from: Data(#"{"id":"1","name":"Mine"}"#.utf8))
        XCTAssertEqual(d.waiting, 0)
        XCTAssertNil(d.importId)
        XCTAssertTrue(d.items.isEmpty)
        XCTAssertFalse(PlaylistLogic.needsRefresh(d))
    }

    func testMovesAnEntry() {
        XCTAssertEqual(PlaylistLogic.moved(["a", "b", "c"], from: 0, to: 1), ["b", "a", "c"])
        XCTAssertEqual(PlaylistLogic.moved(["a", "b", "c"], from: 2, to: 1), ["a", "c", "b"])
        XCTAssertEqual(PlaylistLogic.moved(["a", "b"], from: 0, to: -1), ["a", "b"])
        XCTAssertEqual(PlaylistLogic.countText(1), "1 song")
    }

    func testQueueRequestCarriesThePlaylist() throws {
        let data = try JSONEncoder().encode(MusicQueueRequest(playlistId: "3", shuffle: true, startTrackId: "t1"))
        let j = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(j["playlistId"] as? String, "3")
        XCTAssertEqual(j["shuffle"] as? Bool, true)
    }
}
