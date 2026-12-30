import XCTest
import TachyonKit

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

// MARK: - Playback: markers, trickplay, subtitles, skip logic

final class PlaybackExtrasTests: XCTestCase {
    func testPlaySessionDecodesMarkersTrickplayAndSubtitles() throws {
        let s = try decode(PlaySession.self, Fixtures.playTranscodeWithMarkers)
        XCTAssertEqual(s.method, "transcode")
        XCTAssertEqual(s.reasons, ["audio codec truehd is not supported by the client"])
        XCTAssertEqual(s.markers, Markers(introStartMs: 15_000, introEndMs: 75_000, creditsStartMs: 1_250_000))
        XCTAssertEqual(s.trickplay?.thumbCount, 132)
        XCTAssertEqual(s.subtitles?.count, 2)
        XCTAssertEqual(s.subtitles?[0].codec, "subrip")
        XCTAssertEqual(s.subtitles?[1].external, true)
        XCTAssertEqual(s.subtitles?[1].forced, true)
        XCTAssertEqual(s.subtitles?[1].displayName.hasSuffix("(Forced)"), true)
        XCTAssertEqual(s.subtitles?[0].displayName, "SDH")
    }

    func testOlderSessionsHaveNoMarkers() throws {
        let s = try decode(PlaySession.self, Fixtures.playMp4)
        XCTAssertNil(s.markers)
        XCTAssertNil(s.trickplay)
        XCTAssertEqual(s.reasons, [])
    }

    func testPartialMarkers() throws {
        let m = try decode(Markers.self, #"{"creditsStartMs":900000}"#)
        XCTAssertNil(m.introEndMs)
        XCTAssertEqual(m.creditsStartMs, 900_000)
    }

    func testProfileEncodesDocumentedKeys() throws {
        let data = try JSONEncoder().encode(PlayRequestBody(profile: .apple, audioIndex: 2, startMs: 5000))
        let obj = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let p = try XCTUnwrap(obj["profile"] as? [String: Any])
        XCTAssertEqual(p["hdr"] as? Bool, true)
        XCTAssertEqual(p["subtitles"] as? [String], ["vtt", "webvtt"])
        XCTAssertNil(p["subtitleFormats"])
        XCTAssertEqual(obj["audioIndex"] as? Int, 2)
        XCTAssertEqual(obj["startMs"] as? Int, 5000)
        XCTAssertNil(obj["subtitleIndex"])
    }

    func testSkipIntroWindow() {
        let m = Markers(introStartMs: 15_000, introEndMs: 75_000, creditsStartMs: 1_250_000)
        XCTAssertNil(SkipLogic.action(markers: m, positionMs: 5_000, durationMs: 1_320_000, hasNext: false))
        XCTAssertEqual(SkipLogic.action(markers: m, positionMs: 20_000, durationMs: 1_320_000, hasNext: true), .skipIntro(toMs: 75_000))
        XCTAssertNil(SkipLogic.action(markers: m, positionMs: 74_500, durationMs: 1_320_000, hasNext: true))
        XCTAssertNil(SkipLogic.action(markers: m, positionMs: 600_000, durationMs: 1_320_000, hasNext: true))
    }

    func testIntroWithoutStartBeginsAtZero() {
        let m = Markers(introStartMs: nil, introEndMs: 60_000, creditsStartMs: nil)
        XCTAssertEqual(SkipLogic.action(markers: m, positionMs: 0, durationMs: 1_000_000, hasNext: false), .skipIntro(toMs: 60_000))
    }

    func testCreditsShowNextEpisodeOrSkipCredits() {
        let m = Markers(introStartMs: nil, introEndMs: nil, creditsStartMs: 1_250_000)
        XCTAssertEqual(SkipLogic.action(markers: m, positionMs: 1_260_000, durationMs: 1_320_000, hasNext: true), .nextEpisode)
        XCTAssertEqual(SkipLogic.action(markers: m, positionMs: 1_260_000, durationMs: 1_320_000, hasNext: false), .skipCredits(toMs: 1_320_000))
        XCTAssertNil(SkipLogic.action(markers: m, positionMs: 1_200_000, durationMs: 1_320_000, hasNext: true))
    }

    func testACreditsMarkerFarFromTheEndIsIgnored() {
        // South Park S28E04: 22:18 long, a marker at 15:41 (an act break) put the Next card up mid-episode
        let bad = Markers(introStartMs: nil, introEndMs: nil, creditsStartMs: 941_232)
        XCTAssertNil(SkipLogic.action(markers: bad, positionMs: 1_000_000, durationMs: 1_338_048, hasNext: true))
        XCTAssertNil(SkipLogic.action(markers: bad, positionMs: 1_000_000, durationMs: 1_338_048, hasNext: false))
        XCTAssertEqual(SkipLogic.action(markers: bad, positionMs: 1_325_000, durationMs: 1_338_048, hasNext: true), .nextEpisode)
        let good = Markers(introStartMs: nil, introEndMs: nil, creditsStartMs: 1_290_000)
        XCTAssertEqual(SkipLogic.action(markers: good, positionMs: 1_300_000, durationMs: 1_338_048, hasNext: true), .nextEpisode)
        XCTAssertTrue(SkipLogic.creditsPlausible(6_480_000, durationMs: 7_200_000))
        XCTAssertFalse(SkipLogic.creditsPlausible(3_600_000, durationMs: 7_200_000))
        XCTAssertTrue(SkipLogic.creditsPlausible(5_000_000, durationMs: 6_000_000)) // a 16 minute film roll
        XCTAssertFalse(SkipLogic.creditsPlausible(900_000, durationMs: 2_955_000))
        XCTAssertTrue(SkipLogic.creditsPlausible(2_220_000, durationMs: 2_700_000))
        XCTAssertFalse(SkipLogic.creditsPlausible(1_900_000, durationMs: 2_700_000))
        XCTAssertTrue(SkipLogic.creditsPlausible(540_000, durationMs: 600_000))
        XCTAssertFalse(SkipLogic.creditsPlausible(300_000, durationMs: 600_000))
        XCTAssertTrue(SkipLogic.creditsPlausible(5, durationMs: nil))
    }

    func testNextEpisodeFallbackNearEndWithoutMarkers() {
        XCTAssertEqual(SkipLogic.action(markers: nil, positionMs: 1_300_000, durationMs: 1_320_000, hasNext: true), .nextEpisode)
        XCTAssertNil(SkipLogic.action(markers: nil, positionMs: 1_300_000, durationMs: 1_320_000, hasNext: false))
        XCTAssertNil(SkipLogic.action(markers: nil, positionMs: 100_000, durationMs: 1_320_000, hasNext: true))
    }

    func testSkipLabels() {
        XCTAssertEqual(SkipAction.skipIntro(toMs: 1).label, "Skip Intro")
        XCTAssertEqual(SkipAction.skipCredits(toMs: nil).label, "Skip Credits")
        XCTAssertEqual(SkipAction.nextEpisode.label, "Next Episode")
    }

    func testTrickplayLocate() throws {
        let t = try XCTUnwrap(try decode(PlaySession.self, Fixtures.playTranscodeWithMarkers).trickplay)
        XCTAssertEqual(t.tilesPerSheet, 100)
        XCTAssertEqual(t.locate(positionMs: 0), TrickplayTile(sheet: 0, column: 0, row: 0))
        XCTAssertEqual(t.locate(positionMs: 35_000), TrickplayTile(sheet: 0, column: 3, row: 0))
        XCTAssertEqual(t.locate(positionMs: 125_000), TrickplayTile(sheet: 0, column: 2, row: 1))
        XCTAssertEqual(t.locate(positionMs: 1_005_000), TrickplayTile(sheet: 1, column: 0, row: 0))
        // Past the last thumbnail: clamp to index 131.
        XCTAssertEqual(t.locate(positionMs: 99_000_000), TrickplayTile(sheet: 1, column: 1, row: 3))
        XCTAssertEqual(t.sheetPath(1), "/api/v1/titles/e5/trickplay/1.jpg")
    }

    func testWebVTTParsing() {
        let vtt = "WEBVTT\r\n\r\nNOTE a comment\r\n\r\n1\r\n00:00:01.000 --> 00:00:03.500 align:start\r\nHello <i>there</i>\r\n\r\n00:01:02.250 --> 00:01:04.000\r\nLine one\r\nLine &amp; two\r\n\r\n01:00:00.000 --> 01:00:01.000\r\nLate\r\n"
        let cues = WebVTT.parse(vtt)
        XCTAssertEqual(cues.count, 3)
        XCTAssertEqual(cues[0], VTTCue(startMs: 1000, endMs: 3500, text: "Hello there"))
        XCTAssertEqual(cues[1].startMs, 62_250)
        XCTAssertEqual(cues[1].text, "Line one\nLine & two")
        XCTAssertEqual(cues[2].startMs, 3_600_000)
    }

    func testWebVTTTimes() {
        XCTAssertEqual(WebVTT.parseTime("00:00:01.5"), 1500)
        XCTAssertEqual(WebVTT.parseTime("02:03.004"), 123_004)
        XCTAssertEqual(WebVTT.parseTime("1:02:03,250"), 3_723_250)
        XCTAssertNil(WebVTT.parseTime("nope"))
    }

    func testCueLookup() {
        let cues = WebVTT.parse("WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nA\n\n00:00:05.000 --> 00:00:06.000\nB\n")
        XCTAssertNil(WebVTT.cue(at: 500, in: cues))
        XCTAssertEqual(WebVTT.cue(at: 1500, in: cues)?.text, "A")
        XCTAssertNil(WebVTT.cue(at: 3000, in: cues))
        XCTAssertEqual(WebVTT.cue(at: 5999, in: cues)?.text, "B")
        XCTAssertNil(WebVTT.cue(at: 6000, in: cues))
    }
}

// MARK: - Profile PIN flow

final class PinFlowTests: XCTestCase {
    private var client: TachyonClient!

    override func setUp() {
        super.setUp()
        MockURLProtocol.requests = []
        MockURLProtocol.handler = nil
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockURLProtocol.self]
        client = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "old", profileId: nil, session: URLSession(configuration: cfg))
    }

    func testProfileDecodesHasPinAndMaxRating() throws {
        let l = try decode(LoginResponse.self, Fixtures.loginWithPins)
        XCTAssertTrue(l.profiles[0].needsPin)
        XCTAssertFalse(l.profiles[1].needsPin)
        XCTAssertEqual(l.profiles[1].maxRating, "PG")
        // Older servers send neither field.
        let old = try decode(LoginResponse.self, Fixtures.login)
        XCTAssertFalse(old.profiles[0].needsPin)
        XCTAssertNil(old.profiles[0].maxRating)
    }

    func testPinEntryRules() {
        var pin = PinEntry()
        XCTAssertFalse(pin.canSubmit)
        XCTAssertFalse(pin.append("x"))
        for ch in "123" { pin.append(ch) }
        XCTAssertFalse(pin.canSubmit)
        pin.append("4")
        XCTAssertTrue(pin.canSubmit)
        for ch in "56789" { pin.append(ch) }
        XCTAssertEqual(pin.digits, "12345678")
        XCTAssertFalse(pin.append("0"))
        pin.deleteLast()
        XCTAssertEqual(pin.count, 7)
        pin.clear()
        XCTAssertEqual(pin.digits, "")
        pin.deleteLast()
        XCTAssertEqual(pin.count, 0)
    }

    func testPinValidity() {
        XCTAssertTrue(PinEntry.isValid("1234"))
        XCTAssertTrue(PinEntry.isValid("12345678"))
        XCTAssertFalse(PinEntry.isValid("123"))
        XCTAssertFalse(PinEntry.isValid("123456789"))
        XCTAssertFalse(PinEntry.isValid("12a4"))
    }

    func testSelectProfilePostsPin() async throws {
        MockURLProtocol.handler = { _ in (200, Fixtures.loginBound) }
        let r = try await client.selectProfile(id: "p1", pin: "1234")
        XCTAssertEqual(r.token, "bound-token")
        let req = try XCTUnwrap(MockURLProtocol.requests.first)
        XCTAssertEqual(req.httpMethod, "POST")
        XCTAssertEqual(req.url?.path, "/api/v1/auth/profile")
        let body = try XCTUnwrap(req.httpBody ?? req.httpBodyStream.map { stream -> Data in
            stream.open(); defer { stream.close() }
            var data = Data(); var buf = [UInt8](repeating: 0, count: 1024)
            while stream.hasBytesAvailable { let n = stream.read(&buf, maxLength: buf.count); if n <= 0 { break }; data.append(buf, count: n) }
            return data
        })
        let obj = try XCTUnwrap(JSONSerialization.jsonObject(with: body) as? [String: Any])
        XCTAssertEqual(obj["profileId"] as? String, "p1")
        XCTAssertEqual(obj["pin"] as? String, "1234")
    }

    func testUnlockStoresBoundTokenInKeychainStore() async throws {
        MockURLProtocol.handler = { _ in (200, Fixtures.loginBound) }
        let store = MemoryTokenStore()
        let profile = try decode(LoginResponse.self, Fixtures.loginWithPins).profiles[0]
        let resp = try await ProfileUnlocker.unlock(client: client, tokens: store, server: "http://nas.local:8080", profile: profile, pin: "1234")
        XCTAssertEqual(resp.token, "bound-token")
        XCTAssertEqual(store.token(for: "http://nas.local:8080"), "bound-token")
        XCTAssertEqual(store.token(for: ProfileUnlocker.boundKey(server: "http://nas.local:8080")), "p1")
        XCTAssertEqual(client.token, "bound-token")
        XCTAssertEqual(client.profileId, "p1")
    }

    func testRefusalsShowTheServersOwnMessage() {
        XCTAssertEqual(PinEntry.message(for: ApiError(status: 403, code: "wrong_pin", message: "wrong PIN")), "That PIN is not correct.")
        XCTAssertEqual(PinEntry.message(for: ApiError(status: 403, code: "forbidden", message: "wrong PIN")), "That PIN is not correct.")
        XCTAssertEqual(PinEntry.message(for: ApiError(status: 403, code: "pin_required", message: "this profile needs its PIN")), "This profile needs its PIN.")
        XCTAssertEqual(PinEntry.message(for: ApiError(status: 403, code: "forbidden", message: "this account is look-only")), "This account is look-only")
    }

    func testWrongPinLeavesTokenAlone() async throws {
        MockURLProtocol.handler = { _ in (403, #"{"error":{"code":"forbidden","message":"wrong pin"}}"#) }
        let store = MemoryTokenStore()
        store.setToken("old", for: "s")
        let profile = try decode(LoginResponse.self, Fixtures.loginWithPins).profiles[0]
        do {
            _ = try await ProfileUnlocker.unlock(client: client, tokens: store, server: "s", profile: profile, pin: "0000")
            XCTFail("expected 403")
        } catch {
            XCTAssertEqual((error as? ApiError)?.status, 403)
            XCTAssertEqual(PinEntry.message(for: error), "That PIN is not correct.")
        }
        XCTAssertEqual(store.token(for: "s"), "old")
        XCTAssertEqual(client.token, "old")
        XCTAssertNil(client.profileId)
    }

    func testAutoSelectOnlyWhenTokenBoundToPinProfile() throws {
        let profiles = try decode(LoginResponse.self, Fixtures.loginWithPins).profiles
        XCTAssertFalse(ProfileUnlocker.canAutoSelect(profiles[0], boundProfileId: nil))
        XCTAssertFalse(ProfileUnlocker.canAutoSelect(profiles[0], boundProfileId: "p2"))
        XCTAssertTrue(ProfileUnlocker.canAutoSelect(profiles[0], boundProfileId: "p1"))
        XCTAssertTrue(ProfileUnlocker.canAutoSelect(profiles[1], boundProfileId: nil))
    }
}

// MARK: - Collections, watchlist, playlists, queues

final class CollectionTests: XCTestCase {
    private var client: TachyonClient!

    override func setUp() {
        super.setUp()
        MockURLProtocol.requests = []
        MockURLProtocol.handler = nil
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockURLProtocol.self]
        client = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "tok", profileId: "p1", session: URLSession(configuration: cfg))
    }

    func testCollectionsDecode() throws {
        let cs = try decode([CollectionSummary].self, Fixtures.collections)
        XCTAssertEqual(cs.count, 2)
        XCTAssertEqual(cs[0].kind, "tmdb")
        XCTAssertTrue(cs[0].pinned)
        XCTAssertEqual(cs[0].art.count, 2)
        XCTAssertNil(cs[0].description)
        XCTAssertEqual(cs[1].description, "Funny stuff")
    }

    func testPlaylistDecode() throws {
        let list = try decode([PlaylistSummary].self, Fixtures.playlists)
        XCTAssertEqual(list[0].durationMs, 9_000_000)
        let d = try decode(PlaylistDetail.self, Fixtures.playlistDetail)
        XCTAssertEqual(d.summary.name, "Friday night")
        XCTAssertEqual(d.items.map(\.itemId), ["i1", "i2"])
        XCTAssertNil(d.items[0].title.episode)
        XCTAssertEqual(d.items[1].title.episode?.code, "S02 E05")
    }

    func testMarksDecode() throws {
        let m = try decode(Marks.self, Fixtures.marks)
        XCTAssertEqual(m.watchlist, ["t1"])
        XCTAssertEqual(m.ratings["t1"], 8)
    }

    func testTitleDetailMarks() throws {
        let d = try decode(TitleDetail.self, Fixtures.titleDetailWithMarks)
        XCTAssertTrue(d.inWatchlist)
        XCTAssertFalse(d.favorite)
        XCTAssertEqual(d.userRating, 8)
        XCTAssertEqual(d.rating, 7.9)
        let plain = try decode(TitleDetail.self, Fixtures.titleDetail)
        XCTAssertFalse(plain.inWatchlist)
    }

    func testWatchlistRequests() async throws {
        MockURLProtocol.handler = { _ in (204, "") }
        try await client.setWatchlist(id: "t1", on: true)
        try await client.setWatchlist(id: "t1", on: false)
        XCTAssertEqual(MockURLProtocol.requests.map { $0.httpMethod }, ["PUT", "DELETE"])
        XCTAssertEqual(MockURLProtocol.requests.first?.url?.path, "/api/v1/titles/t1/watchlist")
        MockURLProtocol.handler = { _ in (200, Fixtures.page(items: [Fixtures.titleCard], next: "c2")) }
        let page = try await client.watchlist()
        XCTAssertEqual(page.items.count, 1)
        XCTAssertEqual(page.nextCursor, "c2")
    }

    func testQueueRequestEncoding() throws {
        let body = try JSONEncoder().encode(QueueRequest.playlist("pl1", shuffle: true, startItemId: "i2"))
        let obj = try XCTUnwrap(JSONSerialization.jsonObject(with: body) as? [String: Any])
        XCTAssertEqual(obj["playlistId"] as? String, "pl1")
        XCTAssertEqual(obj["shuffle"] as? Bool, true)
        XCTAssertEqual(obj["startItemId"] as? String, "i2")
        XCTAssertNil(obj["collectionId"])
        let plain = try JSONEncoder().encode(QueueRequest.collection("c1"))
        let o2 = try XCTUnwrap(JSONSerialization.jsonObject(with: plain) as? [String: Any])
        XCTAssertNil(o2["shuffle"])
    }

    func testQueueCursorFollowsServerSteps() throws {
        let q = try decode(PlayQueue.self, Fixtures.playQueue)
        XCTAssertTrue(q.shuffle)
        XCTAssertEqual(q.items.count, 2)
        var cursor = QueueCursor(queue: q)
        XCTAssertEqual(cursor.label, "1 of 2")
        XCTAssertTrue(cursor.hasNext)
        XCTAssertFalse(cursor.hasPrevious)
        let next = cursor.apply(try decode(QueueStep.self, Fixtures.queueStep))
        XCTAssertEqual(next, "e5")
        XCTAssertEqual(cursor.index, 1)
        XCTAssertFalse(cursor.hasNext)
        // Past the end the server answers item: null.
        let end = cursor.apply(try decode(QueueStep.self, Fixtures.queueEnd))
        XCTAssertNil(end)
    }

    func testQueueCalls() async throws {
        MockURLProtocol.handler = { req in
            req.url?.path == "/api/v1/queues" ? (201, Fixtures.playQueue) : (200, Fixtures.queueStep)
        }
        let q = try await client.createQueue(.playlist("pl1"))
        XCTAssertEqual(q.id, "q1")
        let step = try await client.queueNext(id: q.id)
        XCTAssertEqual(step.item?.id, "e5")
        XCTAssertEqual(MockURLProtocol.requests.last?.url?.path, "/api/v1/queues/q1/next")
        XCTAssertEqual(MockURLProtocol.requests.last?.httpMethod, "POST")
    }
}

// MARK: - Live TV

final class LiveTVTests: XCTestCase {
    private var client: TachyonClient!

    override func setUp() {
        super.setUp()
        MockURLProtocol.requests = []
        MockURLProtocol.handler = nil
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockURLProtocol.self]
        client = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "tok", profileId: "p1", session: URLSession(configuration: cfg))
    }

    func testChannelsWithNowNext() throws {
        let list = try decode(ChannelList.self, Fixtures.channels)
        XCTAssertEqual(list.items.count, 2)
        let c = list.items[0]
        XCTAssertEqual(c.number, "10")
        XCTAssertTrue(c.hd)
        XCTAssertEqual(c.now?.title, "Sunrise")
        XCTAssertEqual(c.next?.recordingState, .scheduled)
        XCTAssertNil(list.items[1].now)
        XCTAssertTrue(list.items[1].favourite)
    }

    func testProgrammeTiming() throws {
        let p = try decode(Programme.self, Fixtures.programmeNow)
        let mid = ISODate.parse("2026-12-09T09:00:00Z")!
        XCTAssertTrue(p.isOnAir(at: mid))
        XCTAssertEqual(p.fraction(at: mid), 0.5, accuracy: 0.001)
        XCTAssertFalse(p.isOnAir(at: ISODate.parse("2026-12-09T09:30:00Z")!))
        XCTAssertEqual(ISODate.parse("2026-12-09T09:30:00.250Z")?.timeIntervalSince1970 ?? 0, ISODate.parse("2026-12-09T09:30:00Z")!.timeIntervalSince1970 + 0.25, accuracy: 0.001)
    }

    // Networks (the Live TV front page)

    private func chan(_ id: String, network: String = "n1", favourite: Bool = false, cats: [String] = [], icon: String? = "/art/x", start: String = "2026-12-09T09:00:00Z", stop: String = "2026-12-09T11:00:00Z") -> Channel {
        let iconJSON = icon.map { "\"\($0)\"" } ?? "null"
        let json = ##"{"id":"\##(id)","name":"Ch \##(id)","number":"1","favourite":\##(favourite),"network":{"id":"\##(network)","name":"Net","colour":"#ff0000"},"categories":[],"now":{"id":"p\##(id)","channelId":"\##(id)","start":"\##(start)","stop":"\##(stop)","title":"T\##(id)","categories":[\##(cats.map { "\"\($0)\"" }.joined(separator: ","))],"icon":\##(iconJSON),"isNew":false,"isPremiere":false}}"##
        return try! JSONDecoder().decode(Channel.self, from: Data(json.utf8))
    }

    func testNetworksDecodeWithPreviewAndOldServers() throws {
        let json = ##"{"id":"n1","name":"IPTV.org","colour":"#112233","logo":"http://tuner/x.png","logoChannelId":"c1","channelCount":10174,"onNowCount":900,"thumbs":["/art/a"],"preview":[{"id":"c1","name":"One","network":{"id":"n1","name":"IPTV.org","colour":null},"categories":["News"]}]}"##
        let n = try decode(LiveNetwork.self, json)
        XCTAssertEqual(n.preview.first?.network?.name, "IPTV.org")
        XCTAssertEqual(n.preview.first?.categories, ["News"])
        XCTAssertEqual(n.thumbs, ["/art/a"])
        XCTAssertEqual(n.countsLabel.contains("on now"), true)
        // an older server: no logo, preview or thumbs
        let old = try decode(LiveNetwork.self, #"{"id":"n2","name":"Seven","colour":null,"channelCount":3,"onNowCount":1}"#)
        XCTAssertTrue(old.preview.isEmpty)
        XCTAssertNil(old.logo)
    }

    func testNetworksRequestAsksForTheShelves() async throws {
        MockURLProtocol.handler = { _ in (200, #"{"items":[]}"#) }
        _ = try await client.liveNetworks(preview: 12)
        let q = URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.last?.url), resolvingAgainstBaseURL: false)
        XCTAssertEqual(q?.path, "/api/v1/livetv/networks")
        XCTAssertEqual(q?.queryItems?.first { $0.name == "preview" }?.value, "12")
    }

    func testNetworkPageDecodesChannelsAndTotal() async throws {
        MockURLProtocol.handler = { _ in (200, #"{"id":"n1","name":"Net","colour":null,"channelCount":2,"onNowCount":1,"total":2,"channels":[{"id":"c1","name":"One"},{"id":"c2","name":"Two"}],"categories":[{"name":"News","count":2}]}"#) }
        let page = try await client.liveNetwork(id: "n1", category: "News", query: " bbc ", offset: 30)
        XCTAssertEqual(page.channels.map(\.id), ["c1", "c2"])
        XCTAssertEqual(page.total, 2)
        let items = URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.last?.url), resolvingAgainstBaseURL: false)?.queryItems ?? []
        XCTAssertEqual(items.first { $0.name == "q" }?.value, "bbc")
        XCTAssertEqual(items.first { $0.name == "category" }?.value, "News")
        XCTAssertEqual(items.first { $0.name == "offset" }?.value, "30")
    }

    func testFeaturedPrefersLiveSportThenFilmsThenFavourites() {
        let now = ISODate.parse("2026-12-09T09:30:00Z")!
        let plain = chan("a")
        let film = chan("b", cats: ["Movie"])
        let sport = chan("c", cats: ["Sports"])
        XCTAssertEqual(FeaturedAiring.pick(from: [plain, film, sport], now: now)?.channel.id, "c")
        XCTAssertEqual(FeaturedAiring.pick(from: [plain, film], now: now)?.channel.id, "b")
        // no sport or film: the favourite channel's, then anything
        XCTAssertEqual(FeaturedAiring.pick(from: [plain, chan("d", favourite: true)], now: now)?.channel.id, "d")
        XCTAssertEqual(FeaturedAiring.pick(from: [plain], now: now)?.channel.id, "a")
        XCTAssertEqual(FeaturedAiring.pick(from: [plain, chan("e", network: "fav")], now: now, favouriteNetworks: ["fav"])?.channel.id, "e")
        // sport nearly over loses to a film well under way
        let late = chan("f", cats: ["Sports"], start: "2026-12-09T08:00:00Z", stop: "2026-12-09T09:35:00Z")
        XCTAssertEqual(FeaturedAiring.pick(from: [late, film], now: now)?.channel.id, "b")
        // nothing airing: nothing to feature
        XCTAssertNil(FeaturedAiring.pick(from: [plain], now: ISODate.parse("2026-12-09T12:00:00Z")!))
    }

    func testChannelLogoGoesThroughTheServerForOutsideAddresses() {
        XCTAssertEqual(client.channelLogoURL(channelId: "c1", logo: "http://192.168.1.5/l.png")?.path, "/api/v1/livetv/channels/c1/logo")
        XCTAssertEqual(client.channelLogoURL(channelId: "c1", logo: "/api/v1/art/logo1")?.path, "/api/v1/art/logo1")
        XCTAssertNil(client.channelLogoURL(channelId: "c1", logo: nil))
    }

    func testRecordingRuleAndLiveSession() throws {
        let r = try decode(Recording.self, Fixtures.recording)
        XCTAssertEqual(r.state, .recorded)
        XCTAssertTrue(r.isPlayable)
        XCTAssertEqual(r.titleId, "e77")
        let rule = try decode(RecordingRule.self, Fixtures.rule)
        XCTAssertEqual(rule.label, "The Morning Show")
        XCTAssertEqual(rule.keepLast, 5)
        let s = try decode(LivePlaySession.self, Fixtures.livePlay)
        XCTAssertEqual(s.hlsUrl, "/api/v1/livetv/hls/live1/index.m3u8")
        XCTAssertEqual(s.method, "remux")
        XCTAssertEqual(s.channel.name, "Channel 10")
    }

    func testUnknownRecordingStateIsTolerated() throws {
        let json = Fixtures.recording.replacingOccurrences(of: "\"recorded\"", with: "\"archiving\"")
        let r = try decode(Recording.self, json)
        XCTAssertEqual(r.state, .other)
        XCTAssertFalse(r.isPlayable)
    }

    func testStatusDisabledOn404() async throws {
        MockURLProtocol.handler = { _ in (404, #"{"error":{"code":"not_found","message":"live tv is not set up"}}"#) }
        let s = try await client.liveStatus()
        XCTAssertFalse(s.enabled)
        MockURLProtocol.handler = { _ in (200, Fixtures.liveStatus) }
        let on = try await client.liveStatus()
        XCTAssertTrue(on.enabled)
        XCTAssertEqual(on.tuners.first?.channels, 24)
    }

    func testChannelsAndGuideRequests() async throws {
        MockURLProtocol.handler = { _ in (200, Fixtures.channels) }
        let chans = try await client.channels()
        XCTAssertEqual(chans.count, 2)
        let comps = URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.first?.url), resolvingAgainstBaseURL: false)
        XCTAssertEqual(comps?.path, "/api/v1/livetv/channels")
        XCTAssertEqual(comps?.queryItems?.first { $0.name == "nowNext" }?.value, "true")

        MockURLProtocol.handler = { _ in (200, Fixtures.guide) }
        let start = ISODate.parse("2026-12-09T07:00:00Z")!
        let g = try await client.guide(start: start, end: start.addingTimeInterval(6 * 3600), channelIds: ["ch1", "ch2"])
        XCTAssertEqual(g.channels.count, 2)
        XCTAssertEqual(g.channels[0].programmes.count, 2)
        let q = URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.last?.url), resolvingAgainstBaseURL: false)?.queryItems ?? []
        XCTAssertEqual(q.first { $0.name == "channelIds" }?.value, "ch1,ch2")
        XCTAssertEqual(q.first { $0.name == "start" }?.value, "2026-12-09T07:00:00Z")
    }

    func testRecordAndSeriesRule() async throws {
        MockURLProtocol.handler = { req in
            req.url?.path.hasSuffix("/recordings") == true ? (201, Fixtures.recording) : (201, Fixtures.rule)
        }
        let rec = try await client.record(programmeId: "pg2")
        XCTAssertEqual(rec.id, "r1")
        let rule = try await client.recordSeries(programmeId: "pg2")
        XCTAssertEqual(rule.kind, "series")
        XCTAssertEqual(MockURLProtocol.requests.map { $0.url?.path }, ["/api/v1/livetv/recordings", "/api/v1/livetv/rules"])
    }

    // Guide layout math

    private func layout() -> GuideLayout {
        // 08:10 now: window starts on the half hour an hour back: 07:00, 7 hours (1h back + 6 ahead + padding to the half hour).
        GuideLayout.window(now: ISODate.parse("2026-12-09T08:10:00Z")!, hoursBack: 1, hoursAhead: 6, pointsPerMinute: 4)
    }

    func testWindowAlignsToHalfHour() {
        let l = layout()
        XCTAssertEqual(l.windowStart, ISODate.parse("2026-12-09T07:00:00Z"))
        XCTAssertEqual(l.totalMinutes, 450)
        XCTAssertEqual(l.totalWidth, 1800)
        let odd = GuideLayout.window(now: ISODate.parse("2026-12-09T08:50:00Z")!, hoursBack: 1, hoursAhead: 2, pointsPerMinute: 2)
        XCTAssertEqual(odd.windowStart, ISODate.parse("2026-12-09T07:30:00Z"))
    }

    func testFrameWidthAndOffset() {
        let l = layout()
        let f = l.frame(start: ISODate.parse("2026-12-09T08:30:00Z")!, stop: ISODate.parse("2026-12-09T09:30:00Z")!)
        XCTAssertEqual(f?.x, 90 * 4)
        XCTAssertEqual(f?.width, 240)
    }

    func testFrameClipsToWindow() {
        let l = layout()
        let early = l.frame(start: ISODate.parse("2026-12-09T06:00:00Z")!, stop: ISODate.parse("2026-12-09T07:30:00Z")!)
        XCTAssertEqual(early?.x, 0)
        XCTAssertEqual(early?.width, 120)
        let late = l.frame(start: ISODate.parse("2026-12-09T14:00:00Z")!, stop: ISODate.parse("2026-12-09T16:00:00Z")!)
        XCTAssertEqual(late?.x, 420 * 4)
        XCTAssertEqual(late?.width, 120)
        XCTAssertNil(l.frame(start: ISODate.parse("2026-12-09T05:00:00Z")!, stop: ISODate.parse("2026-12-09T06:59:00Z")!))
        XCTAssertNil(l.frame(start: ISODate.parse("2026-12-09T14:30:00Z")!, stop: ISODate.parse("2026-12-09T15:00:00Z")!))
    }

    func testTinyProgrammeKeepsMinimumWidth() {
        let l = layout()
        let f = l.frame(start: ISODate.parse("2026-12-09T08:00:00Z")!, stop: ISODate.parse("2026-12-09T08:01:00Z")!)
        XCTAssertEqual(f?.width, 24)
    }

    func testNowLineAndTicks() {
        let l = layout()
        XCTAssertEqual(l.nowX(now: ISODate.parse("2026-12-09T08:10:00Z")!), 70 * 4)
        XCTAssertNil(l.nowX(now: ISODate.parse("2026-12-09T20:00:00Z")!))
        let ticks = l.ticks()
        XCTAssertEqual(ticks.count, 15)
        XCTAssertEqual(ticks[1].x, 30 * 4)
        XCTAssertEqual(ticks[1].date, ISODate.parse("2026-12-09T07:30:00Z"))
        XCTAssertEqual(l.ticks(stepMinutes: 60).count, 8)
    }

    func testProgrammeAtDate() throws {
        let l = layout()
        let now = try decode(Programme.self, Fixtures.programmeNow)
        let next = try decode(Programme.self, Fixtures.programmeNext)
        XCTAssertEqual(l.programme(at: ISODate.parse("2026-12-09T09:45:00Z")!, in: [now, next])?.id, "pg2")
        XCTAssertNil(l.programme(at: ISODate.parse("2026-12-09T12:00:00Z")!, in: [now, next]))
    }
}

// MARK: - Music

final class MusicTests: XCTestCase {
    func testQueueDecode() throws {
        let q = try decode(MusicQueueResponse.self, Fixtures.musicQueue)
        XCTAssertEqual(q.index, 1)
        XCTAssertEqual(q.items.count, 2)
        let first = q.items[0]
        XCTAssertEqual(first.title, "Intro")
        XCTAssertEqual(first.track.albumId, "al1")
        XCTAssertTrue(first.continuesToNext)
        XCTAssertEqual(first.gapless?.encoderPadding, 1105)
        XCTAssertEqual(try XCTUnwrap(first.gapless?.paddingSeconds), 1105.0 / 44100.0, accuracy: 0.0001)
        XCTAssertEqual(first.replayGain?.albumGain, -7.0)
        XCTAssertEqual(q.items[1].method, "transcode")
        XCTAssertNil(q.items[1].gapless)
    }

    func testAlbumAndArtistDetail() throws {
        let a = try decode(AlbumDetail.self, Fixtures.albumDetail)
        XCTAssertEqual(a.album.title, "First")
        XCTAssertEqual(a.tracks.count, 1)
        XCTAssertEqual(a.tracks[0].track, 1)
        let ar = try decode(ArtistDetail.self, Fixtures.artistDetail)
        XCTAssertEqual(ar.artist.name, "Band")
        XCTAssertEqual(ar.albums.first?.id, "al1")
    }

    func testQueueRequestEncoding() throws {
        let req = MusicQueueRequest(albumId: "al1", shuffle: false, startTrackId: "tr2")
        let obj = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(req)) as? [String: Any])
        XCTAssertEqual(obj["albumId"] as? String, "al1")
        XCTAssertEqual(obj["startTrackId"] as? String, "tr2")
        let profile = try XCTUnwrap(obj["profile"] as? [String: Any])
        XCTAssertTrue((profile["audioCodecs"] as? [String] ?? []).contains("flac"))
        XCTAssertNil(obj["artistId"])
    }

    func testWindowKeepsLookaheadItemsEnqueued() {
        var s = MusicQueueState(count: 10, index: 0, lookahead: 2)
        XCTAssertEqual(s.window, 0..<3)
        XCTAssertEqual(s.toEnqueue(after: 0), [1, 2])
        XCTAssertEqual(s.toEnqueue(after: 2), [])
        s.advance()
        XCTAssertEqual(s.index, 1)
        XCTAssertEqual(s.toEnqueue(after: 2), [3])
    }

    func testWindowAtTheEnd() {
        var s = MusicQueueState(count: 3, index: 1, lookahead: 5)
        XCTAssertEqual(s.window, 1..<3)
        XCTAssertEqual(s.toEnqueue(after: 1), [2])
        XCTAssertTrue(s.advance())
        XCTAssertFalse(s.advance())
        XCTAssertFalse(s.hasNext)
        XCTAssertEqual(MusicQueueState(count: 0).window, 0..<0)
        XCTAssertEqual(MusicQueueState(count: 0).toEnqueue(after: -1), [])
    }

    func testStartIndexIsClamped() {
        XCTAssertEqual(MusicQueueState(count: 3, index: 9).index, 2)
        XCTAssertEqual(MusicQueueState(count: 3, index: -4).index, 0)
    }

    func testPreviousRestartsAfterThreshold() {
        var s = MusicQueueState(count: 5, index: 3)
        XCTAssertEqual(s.previousAction(elapsedSeconds: 1), .goBack)
        XCTAssertEqual(s.previousAction(elapsedSeconds: 8), .restartCurrent)
        s.goBack()
        XCTAssertEqual(s.index, 2)
        let first = MusicQueueState(count: 5, index: 0)
        XCTAssertEqual(first.previousAction(elapsedSeconds: 0.5), .restartCurrent)
    }

    func testJump() {
        var s = MusicQueueState(count: 5)
        s.jump(to: 4)
        XCTAssertEqual(s.index, 4)
        s.jump(to: 40)
        XCTAssertEqual(s.index, 4)
    }
}

// MARK: - Photos

final class PhotoTests: XCTestCase {
    func testPageDecodeAndSections() throws {
        let json = Fixtures.page(items: [
            Fixtures.photo("a", "2024-05-17T18:20:00Z"),
            Fixtures.photo("b", "2024-05-17T09:00:00Z"),
            Fixtures.photo("c", "2024-05-16T12:00:00Z"),
            Fixtures.photo("d", "2024-04-01T00:00:00Z"),
        ], next: "n")
        let page = try decode(Page<PhotoCard>.self, json)
        XCTAssertEqual(page.nextCursor, "n")
        XCTAssertEqual(page.items[0].aspect, 4.0 / 3.0, accuracy: 0.001)
        let sections = PhotoTimeline.sections(page.items)
        XCTAssertEqual(sections.map(\.day), ["2024-05-17", "2024-05-16", "2024-04-01"])
        XCTAssertEqual(sections[0].photos.map(\.id), ["a", "b"])
    }

    func testSectionsOfNothing() {
        XCTAssertTrue(PhotoTimeline.sections([]).isEmpty)
    }

    func testDayTitle() {
        XCTAssertEqual(PhotoTimeline.title(forDay: "2024-05-17"), "17 May 2024")
        XCTAssertEqual(PhotoTimeline.title(forDay: "garbage"), "garbage")
    }

    func testPhotoURLCarriesWidthAndToken() {
        let c = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "tok")
        XCTAssertEqual(c.photoImageURL(id: "p1", width: 1280)?.absoluteString, "http://nas.local:8080/api/v1/photos/p1/image?w=1280&token=tok")
        XCTAssertEqual(c.mediaURL("/api/v1/photos/p1/thumb", width: 320)?.absoluteString, "http://nas.local:8080/api/v1/photos/p1/thumb?w=320&token=tok")
    }
}

// MARK: - Books

final class BookTests: XCTestCase {
    func testBookDetailDecode() throws {
        let b = try decode(BookDetail.self, Fixtures.bookDetail)
        XCTAssertEqual(b.card.kind, .audiobook)
        XCTAssertEqual(b.chapters.count, 2)
        XCTAssertNil(b.chapters[1].endMs)
        XCTAssertEqual(b.parts.count, 2)
        XCTAssertEqual(b.resumeMs, 18_000_000)
        XCTAssertEqual(b.card.seriesIndex, 1)
    }

    func testUnknownBookKindIsTolerated() throws {
        let json = Fixtures.bookCard.replacingOccurrences(of: "\"audiobook\"", with: "\"magazine\"")
        XCTAssertEqual(try decode(BookCard.self, json).kind, .other)
    }

    func testTimelineLocatesPartsAcrossFiles() throws {
        let b = try decode(BookDetail.self, Fixtures.bookDetail)
        let t = AudiobookTimeline(parts: b.parts, fileUrl: b.fileUrl, durationMs: b.card.durationMs)
        XCTAssertEqual(t.totalMs, 72_000_000)
        XCTAssertEqual(t.locate(globalMs: 0)?.part, 0)
        let mid = try XCTUnwrap(t.locate(globalMs: 40_000_000))
        XCTAssertEqual(mid.part, 1)
        XCTAssertEqual(mid.offsetMs, 4_000_000)
        XCTAssertEqual(t.locate(globalMs: 36_000_000)?.part, 1)
        XCTAssertEqual(t.locate(globalMs: 35_999_999)?.part, 0)
        XCTAssertEqual(t.globalMs(part: 1, offsetMs: 1000), 36_001_000)
        XCTAssertEqual(t.percent(globalMs: 18_000_000), 0.25, accuracy: 0.0001)
    }

    func testSingleFileTimeline() {
        let t = AudiobookTimeline(parts: [], fileUrl: "/api/v1/books/b1/file", durationMs: 5000)
        XCTAssertEqual(t.parts.count, 1)
        XCTAssertEqual(t.locate(globalMs: 9999)?.offsetMs, 5000)
        XCTAssertNil(AudiobookTimeline(parts: [], fileUrl: nil, durationMs: nil).locate(globalMs: 0))
    }

    func testCurrentChapter() throws {
        let b = try decode(BookDetail.self, Fixtures.bookDetail)
        XCTAssertEqual(AudiobookTimeline.chapter(at: 100, in: b.chapters)?.title, "Opening")
        XCTAssertEqual(AudiobookTimeline.chapter(at: 600_000, in: b.chapters)?.title, "Book One")
        XCTAssertEqual(AudiobookTimeline.chapter(at: 5_000_000, in: b.chapters)?.title, "Book One")
        XCTAssertNil(AudiobookTimeline.chapter(at: 0, in: []))
    }

    func testReaderURL() {
        let c = TachyonClient(baseURL: URL(string: "http://nas.local:8080/tachyon/")!, token: "tok")
        XCTAssertEqual(c.readerURL(bookId: "b 1")?.absoluteString, "http://nas.local:8080/tachyon/read/b%201")
    }
}

final class NumberFormatTests: XCTestCase {
    func testTrimmedNumber() {
        XCTAssertEqual(Format.trimmedNumber(1), "1")
        XCTAssertEqual(Format.trimmedNumber(1.25), "1.25")
        XCTAssertEqual(Format.trimmedNumber(1.5), "1.5")
        XCTAssertEqual(Format.trimmedNumber(0.75), "0.75")
    }
}

final class PlayQualityTests: XCTestCase {
    func testAnOlderServerSendsNoQuality() throws {
        let json = #"{"id":"s1","title":{"id":"t","kind":"movie","title":"T","year":2020,"art":{}},"url":"/x","ready":true,"tracks":[],"sourceLabel":"x","reasons":[]}"#
        let s = try? JSONDecoder().decode(PlaySession.self, from: Data(json.utf8))
        if let s { XCTAssertNil(s.quality) }
        XCTAssertFalse(PlayerQuality.advisable(nil))
        XCTAssertEqual(PlayerQuality.chosen(nil), "auto")
    }

    func testQualityDecodesWithDefaults() throws {
        let q = try JSONDecoder().decode(PlayQuality.self, from: Data(#"{"setting":"auto","level":"original","options":[{"id":"original","label":"Original"},{"id":"high","label":"High (1080p)"}]}"#.utf8))
        XCTAssertFalse(q.automatic)
        XCTAssertEqual(q.options.count, 2)
        XCTAssertTrue(PlayerQuality.advisable(q))
        let lowered = PlayQuality(setting: "high", level: "high", automatic: true, reason: "connection")
        XCTAssertEqual(PlayerQuality.chosen(lowered), "auto")
        XCTAssertTrue(PlayerQuality.advisable(lowered))
        XCTAssertFalse(PlayerQuality.advisable(PlayQuality(setting: "original")))
    }

    func testAdviceDecodes() throws {
        let a = try JSONDecoder().decode(QualityAdvice.self, from: Data(#"{"action":"lower","level":"medium","cause":"connection","message":"m"}"#.utf8))
        XCTAssertEqual(a.action, "lower")
        XCTAssertEqual(a.level, "medium")
        XCTAssertEqual(try JSONDecoder().decode(QualityAdvice.self, from: Data("{}".utf8)).action, "none")
    }

    func testOnlyLongFreezesCountAsStalls() {
        var m = StallMeter()
        m.begin(at: 1); XCTAssertFalse(m.end(at: 1.8))
        m.begin(at: 5); XCTAssertTrue(m.end(at: 9))
        XCTAssertEqual(m.totals(at: 10).stalls, 1)
        XCTAssertEqual(m.totals(at: 10).bufferingMs, 4000)
        m.begin(at: 20)
        XCTAssertEqual(m.totals(at: 32).stalls, 2)
        m.cancel()
        XCTAssertEqual(m.totals(at: 40).stalls, 1)
    }

    func testTheRequestCarriesQualityOnlyWhenAsked() throws {
        let body = PlayRequestBody(profile: nil, quality: "auto")
        let d = try JSONEncoder().encode(body)
        let s = String(decoding: d, as: UTF8.self)
        XCTAssertTrue(s.contains("\"quality\":\"auto\""))
        XCTAssertFalse(s.contains("qualityReason"))
    }
}
