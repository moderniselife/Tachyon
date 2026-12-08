import XCTest
import TachyonKit

final class OfflineTests: XCTestCase {
    private var client: TachyonClient!
    private var dir: URL!

    override func setUp() {
        super.setUp()
        MockURLProtocol.requests = []
        MockURLProtocol.handler = nil
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockURLProtocol.self]
        client = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "tok", profileId: "p1", session: URLSession(configuration: cfg))
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("offline-\(UUID().uuidString)", isDirectory: true)
    }

    override func tearDown() {
        try? FileManager.default.removeItem(at: dir)
        super.tearDown()
    }

    static let readyJob = #"""
    {"id":"12","titleId":"812","kind":"episode","title":"Severance","subtitle":"S01E02 · Half Loop",
     "art":{"poster":"/api/v1/art/1","bg":"#16202B","ink":"#E8EEF5"},"year":2022,
     "quality":"medium","requestedQuality":"original","state":"ready","progress":1.0,"sizeBytes":812000000,"estimatedBytes":840000000,"durationMs":3120000,
     "fileUrl":"/api/v1/downloads/12/file?token=abc",
     "subtitles":[{"index":2,"language":"eng","title":"English","url":"/api/v1/downloads/12/subtitles/2.vtt?token=abc"}],
     "error":null,"createdAt":"2026-01-01T00:00:00Z","readyAt":"2026-01-01T00:10:00Z","expiresAt":"2026-01-08T00:10:00Z","reasons":[]}
    """#

    // MARK: Models and requests

    func testDecodesServerDownload() throws {
        let job = try JSONDecoder().decode(ServerDownload.self, from: Data(Self.readyJob.utf8))
        XCTAssertEqual(job.id, "12")
        XCTAssertEqual(job.titleId, "812")
        XCTAssertEqual(job.quality, "medium")
        XCTAssertEqual(job.requestedQuality, "original")
        XCTAssertEqual(job.state, "ready")
        XCTAssertEqual(job.sizeBytes, 812_000_000)
        XCTAssertEqual(job.subtitles.first?.index, 2)
        XCTAssertEqual(job.fileUrl, "/api/v1/downloads/12/file?token=abc")
        XCTAssertEqual(OfflineLogic.phase(for: job), .downloading)
    }

    func testDecodesQueuedJobWithMissingFields() throws {
        let job = try JSONDecoder().decode(ServerDownload.self, from: Data(#"{"id":"3","titleId":"9","title":"Movie","quality":"high","state":"queued"}"#.utf8))
        XCTAssertEqual(job.progress, 0)
        XCTAssertNil(job.fileUrl)
        XCTAssertTrue(job.subtitles.isEmpty)
        XCTAssertEqual(OfflineLogic.phase(for: job), .preparing)
    }

    func testCreateDownloadPostsToTitle() async throws {
        MockURLProtocol.handler = { _ in (201, Self.readyJob) }
        let job = try await client.createDownload(titleId: "812", quality: .medium)
        XCTAssertEqual(job.id, "12")
        let req = try XCTUnwrap(MockURLProtocol.requests.first)
        XCTAssertEqual(req.httpMethod, "POST")
        XCTAssertEqual(req.url?.path, "/api/v1/titles/812/downloads")
        XCTAssertEqual(req.value(forHTTPHeaderField: "X-Tachyon-Profile"), "p1")
    }

    func testListAndDelete() async throws {
        MockURLProtocol.handler = { req in
            req.httpMethod == "DELETE" ? (204, "") : (200, "[\(Self.readyJob)]")
        }
        let jobs = try await client.downloads()
        XCTAssertEqual(jobs.count, 1)
        try await client.deleteDownload(id: "12")
        XCTAssertEqual(MockURLProtocol.requests.last?.httpMethod, "DELETE")
        XCTAssertEqual(MockURLProtocol.requests.last?.url?.path, "/api/v1/downloads/12")
    }

    func testFileUrlGetsTheTokenOnlyForTheServer() {
        XCTAssertEqual(client.mediaURL("/api/v1/downloads/12/file?token=abc")?.query, "token=abc")
        XCTAssertEqual(client.mediaURL("/api/v1/downloads/12/file")?.query, "token=tok")
    }

    // MARK: Logic

    func testEstimateBytes() {
        // medium: (4000 + 128) kbps for an hour, plus 3%.
        let medium = OfflineLogic.estimateBytes(.medium, durationMs: 3_600_000)
        XCTAssertEqual(medium, Int64(4128.0 * 1000 / 8 * 3600 * 1.03))
        XCTAssertEqual(OfflineLogic.estimateBytes(.original, durationMs: 3_600_000, sourceBytes: 5_000), 5_000)
        XCTAssertNil(OfflineLogic.estimateBytes(.original, durationMs: 3_600_000))
        XCTAssertNil(OfflineLogic.estimateBytes(.low, durationMs: nil))
        XCTAssertLessThan(OfflineLogic.estimateBytes(.low, durationMs: 60_000)!, OfflineLogic.estimateBytes(.high, durationMs: 60_000)!)
    }

    func testResumeAndPlayed() {
        XCTAssertEqual(OfflineLogic.resumeMs(positionMs: 3_000, durationMs: 100_000), 0)
        XCTAssertEqual(OfflineLogic.resumeMs(positionMs: 60_000, durationMs: 100_000), 60_000)
        XCTAssertEqual(OfflineLogic.resumeMs(positionMs: 97_000, durationMs: 100_000), 0)
        XCTAssertTrue(OfflineLogic.isPlayed(positionMs: 96_000, durationMs: 100_000))
        XCTAssertFalse(OfflineLogic.isPlayed(positionMs: 50_000, durationMs: 100_000))
        XCTAssertFalse(OfflineLogic.isPlayed(positionMs: 50_000, durationMs: nil))
    }

    func testTimestampIsRfc3339WithMilliseconds() {
        let s = OfflineLogic.timestamp(Date(timeIntervalSince1970: 1_700_000_000.25))
        XCTAssertEqual(s, "2023-11-14T22:13:20.250Z")
    }

    func testOfflineErrorsAreRecognised() {
        XCTAssertTrue(OfflineLogic.isOffline(ApiError.transport(URLError(.notConnectedToInternet))))
        XCTAssertTrue(OfflineLogic.isOffline(URLError(.timedOut)))
        XCTAssertFalse(OfflineLogic.isOffline(ApiError(status: 500, code: "x", message: "x")))
        XCTAssertTrue(OfflineLogic.keepsPending(status: 0))
        XCTAssertTrue(OfflineLogic.keepsPending(status: 503))
        XCTAssertFalse(OfflineLogic.keepsPending(status: 404))
    }

    func testMergeKeepsTheNewerReport() {
        let t0 = Date(timeIntervalSince1970: 1_000)
        let old = PendingProgress(titleId: "a", positionMs: 10_000, played: false, at: t0)
        let newer = PendingProgress(titleId: "a", positionMs: 20_000, played: false, at: t0.addingTimeInterval(60))
        let other = PendingProgress(titleId: "b", positionMs: 1_000, played: true, at: t0)
        var q = OfflineLogic.merge([], adding: old)
        q = OfflineLogic.merge(q, adding: newer)
        q = OfflineLogic.merge(q, adding: old)
        q = OfflineLogic.merge(q, adding: other)
        XCTAssertEqual(q.count, 2)
        XCTAssertEqual(q.first { $0.titleId == "a" }?.positionMs, 20_000)
    }

    func testQualityCaps() {
        XCTAssertNil(DownloadQuality.original.totalKbps)
        XCTAssertEqual(DownloadQuality.high.totalKbps, 8128)
        XCTAssertEqual(DownloadQuality.low.totalKbps, 1596)
        XCTAssertEqual(DownloadQuality.allCases.map(\.rawValue), ["original", "high", "medium", "low"])
    }

    func testWifiOnlyIsOnByDefault() {
        let suite = "offline-tests-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let settings = AppSettings(defaults: defaults)
        XCTAssertTrue(settings.downloadWifiOnly)
        settings.downloadWifiOnly = false
        XCTAssertFalse(AppSettings(defaults: defaults).downloadWifiOnly)
    }

    // MARK: Store

    func testStoreKeepsItemsAcrossLaunches() {
        let store = OfflineStore(directory: dir)
        store.upsert(OfflineItem(id: "12", titleId: "812", title: "Severance", quality: "medium"))
        store.update(id: "12") { $0.phase = .ready; $0.fileName = OfflineStore.videoName(id: "12") }
        let again = OfflineStore(directory: dir)
        XCTAssertEqual(again.items.count, 1)
        XCTAssertTrue(again.items[0].isPlayable)
        XCTAssertEqual(again.item(titleId: "812")?.id, "12")
    }

    func testRemoveDeletesFiles() throws {
        let store = OfflineStore(directory: dir)
        let video = OfflineStore.videoName(id: "12")
        let sub = OfflineStore.subtitleName(id: "12", index: 2)
        try Data("x".utf8).write(to: store.fileURL(named: video))
        try Data("y".utf8).write(to: store.fileURL(named: sub))
        store.upsert(OfflineItem(id: "12", titleId: "812", title: "T", quality: "high", phase: .ready, fileName: video,
                                 subtitles: [LocalSub(index: 2, language: "eng", title: "English", url: "/s", fileName: sub)]))
        store.remove(id: "12")
        XCTAssertTrue(store.items.isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: store.fileURL(named: video).path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: store.fileURL(named: sub).path))
    }

    func testFileNamesAreSafe() {
        XCTAssertEqual(OfflineStore.videoName(id: "../a/b"), "___a_b.mp4")
        XCTAssertEqual(OfflineStore.subtitleName(id: "12", index: 3), "12-3.vtt")
    }

    func testRecordWatchQueuesAndUpdatesTheItem() {
        let store = OfflineStore(directory: dir)
        store.upsert(OfflineItem(id: "12", titleId: "812", title: "T", quality: "high", phase: .ready, fileName: "12.mp4"))
        let t0 = Date(timeIntervalSince1970: 5_000)
        store.recordWatch(titleId: "812", positionMs: 30_000, played: false, at: t0)
        store.recordWatch(titleId: "812", positionMs: 45_000, played: false, at: t0.addingTimeInterval(10))
        XCTAssertEqual(store.pending.count, 1)
        XCTAssertEqual(store.pending[0].positionMs, 45_000)
        XCTAssertEqual(store.item(id: "12")?.positionMs, 45_000)
        store.recordWatch(titleId: "812", positionMs: 100_000, played: true, at: t0.addingTimeInterval(20))
        XCTAssertEqual(store.item(id: "12")?.positionMs, 0)
        XCTAssertEqual(store.item(id: "12")?.watched, true)
        // The queue survives a restart.
        XCTAssertEqual(OfflineStore(directory: dir).pending.first?.played, true)
    }

    // MARK: Sync

    func testFlushSendsAndClearsTheQueue() async {
        let store = OfflineStore(directory: dir)
        store.recordWatch(titleId: "812", positionMs: 30_000, played: false)
        store.recordWatch(titleId: "900", positionMs: 5_000, played: true)
        MockURLProtocol.handler = { _ in (200, #"{"applied":true}"#) }
        let sent = await OfflineSync.flush(store: store, client: client)
        XCTAssertEqual(sent, 2)
        XCTAssertTrue(store.pending.isEmpty)
        let paths = MockURLProtocol.requests.compactMap { $0.url?.path }.sorted()
        XCTAssertEqual(paths, ["/api/v1/titles/812/progress-offline", "/api/v1/titles/900/progress-offline"])
    }

    func testFlushKeepsReportsWhenTheServerIsDown() async {
        let store = OfflineStore(directory: dir)
        store.recordWatch(titleId: "812", positionMs: 30_000, played: false)
        MockURLProtocol.handler = { _ in (503, "{}") }
        let sent = await OfflineSync.flush(store: store, client: client)
        XCTAssertEqual(sent, 0)
        XCTAssertEqual(store.pending.count, 1)
    }

    func testFlushDropsReportsTheServerRefuses() async {
        let store = OfflineStore(directory: dir)
        store.recordWatch(titleId: "gone", positionMs: 30_000, played: false)
        MockURLProtocol.handler = { _ in (404, #"{"error":{"code":"not_found","message":"no such title"}}"#) }
        _ = await OfflineSync.flush(store: store, client: client)
        XCTAssertTrue(store.pending.isEmpty)
    }

    func testEngineTagsRoundTrip() {
        XCTAssertEqual(DownloadEngine.parse("12").id, "12")
        XCTAssertNil(DownloadEngine.parse("12").sub)
        XCTAssertEqual(DownloadEngine.parse("12#3").id, "12")
        XCTAssertEqual(DownloadEngine.parse("12#3").sub, 3)
    }

    func testSubtitleDisplayName() {
        XCTAssertEqual(LocalSub(index: 1, language: "eng", title: "English", url: "").displayName, "English")
        XCTAssertEqual(LocalSub(index: 1, language: "eng", title: "", url: "").displayName, "ENG")
        XCTAssertEqual(LocalSub(index: 7, language: "", title: "", url: "").displayName, "Track 7")
    }
}
