import XCTest
import TachyonKit

// The same cases as apps/android/.../LocalMediaTest.kt.
final class LocalMediaTests: XCTestCase {
    private func parse(_ path: String) -> ParsedName {
        let parts = path.components(separatedBy: "/")
        return LocalNames.parse(dirs: Array(parts.dropLast()), fileName: parts.last!)
    }

    func testReleaseNamedEpisode() {
        let p = parse("Shows/Severance.S02E05.Trojans.Horse.1080p.WEB-DL.x265-GRP.mkv")
        XCTAssertEqual(p.kind, LocalKind.episode); XCTAssertEqual(p.show, "Severance")
        XCTAssertEqual(p.season, 2); XCTAssertEqual(p.episode, 5); XCTAssertEqual(p.title, "Trojans Horse")
    }

    func testNxmAndFolderShow() {
        let p = parse("Breaking Bad/Breaking Bad - 3x07 - One Minute.mp4")
        XCTAssertEqual(p.show, "Breaking Bad"); XCTAssertEqual(p.season, 3); XCTAssertEqual(p.episode, 7); XCTAssertEqual(p.title, "One Minute")
        let q = parse("The Wire/S01E01.mkv")
        XCTAssertEqual(q.show, "The Wire"); XCTAssertEqual(q.title, "Episode 1")
    }

    func testSeasonFolderWithNumberedFiles() {
        let p = parse("Dark/Season 2/05 - Dark Matter.mkv")
        XCTAssertEqual(p.kind, LocalKind.episode); XCTAssertEqual(p.show, "Dark")
        XCTAssertEqual(p.season, 2); XCTAssertEqual(p.episode, 5); XCTAssertEqual(p.title, "Dark Matter")
        XCTAssertEqual(parse("Dark/Specials/E03.mkv").season, 0)
    }

    func testMoviesNeedAYear() {
        let a = parse("Blade.Runner.2049.2017.2160p.BluRay.x265.mkv")
        XCTAssertEqual(a.kind, LocalKind.movie); XCTAssertEqual(a.title, "Blade Runner 2049"); XCTAssertEqual(a.year, 2017)
        let b = parse("Arrival (2016)/movie.mkv")
        XCTAssertEqual(b.title, "Arrival"); XCTAssertEqual(b.year, 2016)
        let c = parse("Heat (1995).mp4")
        XCTAssertEqual(c.title, "Heat"); XCTAssertEqual(c.year, 1995)
        XCTAssertEqual(parse("Holiday/IMG_0042.mov").kind, LocalKind.video)
    }

    func testMusicFromFolders() {
        let p = parse("Daft Punk/Discovery (2001)/03 - Digital Love.flac")
        XCTAssertEqual(p.kind, LocalKind.track); XCTAssertEqual(p.artist, "Daft Punk"); XCTAssertEqual(p.album, "Discovery")
        XCTAssertEqual(p.year, 2001); XCTAssertEqual(p.track, 3); XCTAssertEqual(p.title, "Digital Love")
        let d = parse("Pink Floyd/The Wall/Disc 2/1-04 - Comfortably Numb.mp3")
        XCTAssertEqual(d.album, "The Wall"); XCTAssertEqual(d.artist, "Pink Floyd"); XCTAssertEqual(d.disc, 1); XCTAssertEqual(d.track, 4)
        XCTAssertEqual(parse("Single/Some Artist - Some Song.mp3").title, "Some Song")
    }

    private var root: URL!
    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("local-media-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }
    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: root) }

    private func f(_ p: String) throws {
        let u = root.appendingPathComponent(p)
        try FileManager.default.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("x".utf8).write(to: u)
    }
    private func tree() throws {
        for p in ["Shows/Dark/poster.jpg", "Shows/Dark/Season 1/Dark.S01E02.mkv", "Shows/Dark/Season 1/Dark.S01E01.mkv",
                  "Shows/Dark/Season 2/05 - Dark Matter.mkv", "Movies/Arrival (2016)/Arrival (2016).mkv", "Movies/Arrival (2016)/folder.jpg",
                  "Music/Daft Punk/Discovery (2001)/02 - Aerodynamic.flac", "Music/Daft Punk/Discovery (2001)/01 - One More Time.flac",
                  "Music/Daft Punk/Discovery (2001)/cover.png", "Music/readme.txt", ".Trash/old.mkv"] { try f(p) }
    }

    func testScanFindsAndGroups() throws {
        try tree()
        let items = try LocalScanner.scan(FolderFileSource(root: root), rootId: "r")
        XCTAssertEqual(items.count, 6)
        let shows = LocalLibrary.shows(items)
        XCTAssertEqual(shows.count, 1)
        XCTAssertEqual(shows[0].name, "Dark")
        XCTAssertEqual(shows[0].seasons.map { $0.season }, [1, 2])
        XCTAssertEqual(shows[0].seasons[0].episodes.map { $0.episode }, [1, 2])
        XCTAssertNotNil(shows[0].art, "season folder uses the show's poster")
        XCTAssertEqual(LocalLibrary.movies(items).map { $0.title }, ["Arrival"])
        XCTAssertNotNil(LocalLibrary.movies(items)[0].art)
        let albums = LocalLibrary.albums(items)
        XCTAssertEqual(albums.count, 1)
        XCTAssertEqual(albums[0].tracks.map { $0.title }, ["One More Time", "Aerodynamic"])
        XCTAssertNotNil(albums[0].art)
    }

    func testRescanKeepsUnchangedItemsAndDropsRemovedOnes() throws {
        try tree()
        let first = try LocalScanner.scan(FolderFileSource(root: root), rootId: "r")
        try FileManager.default.removeItem(at: root.appendingPathComponent("Movies/Arrival (2016)/Arrival (2016).mkv"))
        let second = try LocalScanner.scan(FolderFileSource(root: root), rootId: "r", previous: first)
        XCTAssertEqual(second.count, 5)
        XCTAssertEqual(first.first { $0.title == "Dark Matter" }!.id, second.first { $0.title == "Dark Matter" }!.id)
    }

    func testUnreadableRootIsReportedAndKeepsTheCatalog() throws {
        try tree()
        let items = try LocalScanner.scan(FolderFileSource(root: root), rootId: "r")
        let cat = LocalCatalog().withRoot(LocalRoot(id: "r", address: "a", name: "USB"), scanned: items)
        XCTAssertThrowsError(try LocalScanner.scan(FolderFileSource(root: root.appendingPathComponent("gone")), rootId: "r"))
        let absent = cat.markAbsent("r")
        XCTAssertEqual(absent.items.count, items.count)
        XCTAssertTrue(absent.items.allSatisfy { !$0.present })
        XCTAssertTrue(cat.withoutRoot("r").items.isEmpty)
    }

    func testCatalogSurvivesTheDisk() throws {
        try tree()
        let store = LocalCatalogStore(file: root.appendingPathComponent("c/catalog.json"))
        XCTAssertTrue(store.load().items.isEmpty)
        let cat = LocalCatalog().withRoot(LocalRoot(id: "r", address: "a", name: "USB"), scanned: try LocalScanner.scan(FolderFileSource(root: root), rootId: "r"))
        try store.save(cat)
        XCTAssertEqual(store.load(), cat)
    }

    func testWatchedAndResume() throws {
        try tree()
        let items = try LocalScanner.scan(FolderFileSource(root: root), rootId: "r")
        let ep = items.first { $0.title == "Dark Matter" }!
        let mv = items.first { $0.title == "Arrival" }!
        let file = root.appendingPathComponent("state.json")
        var t = 1000.0
        let s = LocalStateStore(file: file) { t }
        s.record(ep.id, positionMs: 5_000, durationMs: 100_000)
        XCTAssertEqual(s.resumeAt(ep.id), 0, "under 10s is not worth resuming")
        t = 2000; s.record(ep.id, positionMs: 40_000, durationMs: 100_000)
        t = 3000; s.record(mv.id, positionMs: 20_000, durationMs: 100_000)
        XCTAssertEqual(s.resumeAt(ep.id), 40_000)
        XCTAssertEqual(s.continueWatching(items).map { $0.id }, [mv.id, ep.id])
        s.record(ep.id, positionMs: 95_000, durationMs: 100_000)
        XCTAssertTrue(s.get(ep.id)!.watched); XCTAssertEqual(s.resumeAt(ep.id), 0)
        XCTAssertEqual(s.continueWatching(items).map { $0.id }, [mv.id])
        let again = LocalStateStore(file: file) { t }
        XCTAssertTrue(again.get(ep.id)!.watched)
        again.setWatched(ep.id, false)
        XCTAssertFalse(again.get(ep.id)!.watched)
    }
}
