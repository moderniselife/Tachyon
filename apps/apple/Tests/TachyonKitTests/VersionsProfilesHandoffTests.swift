import XCTest
@testable import TachyonKit

// JSON shaped exactly like docs/api.md ("Versions, editions and picking", "Profiles: PINs and rating limits").
private enum Fx {
    static let art = ##"{"poster":null,"backdrop":null,"thumb":null,"bg":"#111111","ink":"#ffffff"}"##

    static let versions = #"""
    [{"fileId":"101","label":"4K HDR10 · Remux · Atmos","edition":null,"source":"remux","storage":"seedbox-a","size":58200000000,"score":1021,"resolution":2160,"hdr":"hdr10","videoCodec":"hevc","audioChannels":8,"atmos":true,"bitrateKbps":62000,"preferred":true},
     {"fileId":"102","label":"1080p · Blu-ray · 5.1","edition":null,"source":"bluray","storage":"nas-local","size":14500000000,"score":690,"resolution":1080,"hdr":null,"videoCodec":"h264","audioChannels":6,"atmos":false,"bitrateKbps":18000,"preferred":false},
     {"fileId":"103","label":"Director's Cut · 1080p · Blu-ray · 5.1","edition":"Director's Cut","source":"bluray","storage":"nas-local","size":16100000000,"score":688,"resolution":1080,"hdr":null,"videoCodec":"h264","audioChannels":6,"atmos":false,"bitrateKbps":20000,"preferred":false},
     {"fileId":"104","label":"Extended · 720p · WEB-DL · stereo","edition":"Extended","source":"webdl","storage":"seedbox-a","size":3900000000,"score":420,"resolution":720,"hdr":null,"videoCodec":"h264","audioChannels":2,"atmos":false,"bitrateKbps":6000,"preferred":false},
     {"fileId":"105","label":"Director's Cut · 720p · WEB-DL · stereo","edition":"Director's Cut","source":"webdl","storage":"seedbox-a","size":3400000,"score":410,"resolution":720,"hdr":null,"videoCodec":"h264","audioChannels":2,"atmos":false,"bitrateKbps":5000,"preferred":false}]
    """#

    static let detail = #"""
    {"id":"m1","kind":"movie","title":"Blade Runner","year":1982,"badge":null,"art":\#(art),"meta":"","progress":0.4,"playable":true,
     "overview":"x","genres":["Sci-Fi"],"runtimeMs":7020000,"tags":[],"next":null,"seasons":[],"versions":\#(versions)}
    """#

    static let detailNoVersions = #"""
    {"id":"m2","kind":"movie","title":"Alien","year":1979,"badge":null,"art":\#(art),"meta":"","progress":null,"playable":true,
     "overview":"x","genres":[],"runtimeMs":null,"tags":[],"next":null,"seasons":[]}
    """#

    static let play = #"""
    {"id":"sess9","title":{"id":"m1","kind":"movie","title":"Blade Runner","year":1982,"badge":null,"art":\#(art),"meta":"","progress":0.4,"playable":true},
     "url":"/stream/local/film.mp4","mime":"video/mp4","container":"mp4","startMs":90000,"durationMs":7020000,"ready":true,"tracks":[],"video":null,
     "sourceLabel":"Local","next":null,"method":"direct","fileId":"103","versions":\#(versions)}
    """#

    static let login = #"""
    {"token":"tok","user":{"id":"u1","name":"joe","admin":true},"profiles":[{"id":"p1","name":"Joe","hasPin":true,"maxRating":null},{"id":"p2","name":"Kid","hasPin":false,"maxRating":"PG"}]}
    """#
}

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

private func bodyObject(_ req: URLRequest) throws -> [String: Any?] {
    let data = try XCTUnwrap(req.httpBody ?? req.httpBodyStream.map { stream -> Data in
        stream.open(); defer { stream.close() }
        var data = Data(); var buf = [UInt8](repeating: 0, count: 1024)
        while stream.hasBytesAvailable { let n = stream.read(&buf, maxLength: buf.count); if n <= 0 { break }; data.append(buf, count: n) }
        return data
    })
    let obj = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    return obj.mapValues { $0 is NSNull ? nil : $0 }
}

// MARK: - Version picker

final class VersionPickerTests: XCTestCase {
    private var versions: [Version] = []

    override func setUpWithError() throws {
        versions = try decode(TitleDetail.self, Fx.detail).versions
    }

    func testDetailDecodesVersions() throws {
        XCTAssertEqual(versions.count, 5)
        let v = versions[0]
        XCTAssertEqual(v.fileId, "101")
        XCTAssertEqual(v.size, 58_200_000_000)
        XCTAssertEqual(v.resolution, 2160)
        XCTAssertEqual(v.hdr, "hdr10")
        XCTAssertTrue(v.atmos)
        XCTAssertTrue(v.preferred)
        XCTAssertNil(v.edition)
        XCTAssertEqual(versions[2].edition, "Director's Cut")
    }

    func testTitleWithoutVersionsDecodesEmpty() throws {
        XCTAssertTrue(try decode(TitleDetail.self, Fx.detailNoVersions).versions.isEmpty)
    }

    func testPlaySessionCarriesFileIdAndVersions() throws {
        let s = try decode(PlaySession.self, Fx.play)
        XCTAssertEqual(s.fileId, "103")
        XCTAssertEqual(s.versions.count, 5)
        let plain = try decode(PlaySession.self, #"{"id":"s","title":{"id":"m","kind":"movie","title":"X","year":null,"badge":null,"art":\#(Fx.art),"meta":"","progress":null,"playable":true},"url":"/a.mp4","startMs":0,"ready":true,"tracks":[],"sourceLabel":"","next":null}"#)
        XCTAssertNil(plain.fileId)
        XCTAssertTrue(plain.versions.isEmpty)
    }

    func testGroupsByEditionInOrderOfFirstAppearance() {
        let g = VersionPicker.groups(versions)
        XCTAssertEqual(g.map(\.edition), [nil, "Director's Cut", "Extended"])
        XCTAssertEqual(g.map(\.name), ["Standard", "Director's Cut", "Extended"])
        XCTAssertEqual(g[0].versions.map(\.fileId), ["101", "102"])
        XCTAssertEqual(g[1].versions.map(\.fileId), ["103", "105"]) // best first, as served
        XCTAssertEqual(g[2].versions.map(\.fileId), ["104"])
        XCTAssertTrue(VersionPicker.groups([]).isEmpty)
    }

    func testRowTextHasLabelAndDecimalSize() {
        XCTAssertEqual(VersionPicker.text(versions[0]), "4K HDR10 \u{00B7} Remux \u{00B7} Atmos \u{00B7} 58.2 GB")
        XCTAssertEqual(VersionPicker.text(versions[4]), "Director's Cut \u{00B7} 720p \u{00B7} WEB-DL \u{00B7} stereo \u{00B7} 3.4 MB")
        XCTAssertEqual(VersionPicker.formatBytes(0), "0 B")
        XCTAssertEqual(VersionPicker.formatBytes(999), "999 B")
        XCTAssertEqual(VersionPicker.formatBytes(1500), "1.50 KB")
    }

    func testDefaultIsThePreferredElseFirst() throws {
        XCTAssertEqual(VersionPicker.defaultVersion(versions)?.fileId, "101")
        let json = Fx.versions.replacingOccurrences(of: #""preferred":true"#, with: #""preferred":false"#)
        XCTAssertEqual(VersionPicker.defaultVersion(try decode([Version].self, json))?.fileId, "101")
        let second = Fx.versions.replacingOccurrences(of: #""fileId":"102""#, with: #""fileId":"102","x":0"#)
            .replacingOccurrences(of: #""bitrateKbps":18000,"preferred":false"#, with: #""bitrateKbps":18000,"preferred":true"#)
            .replacingOccurrences(of: #""atmos":true,"bitrateKbps":62000,"preferred":true"#, with: #""atmos":true,"bitrateKbps":62000,"preferred":false"#)
        XCTAssertEqual(VersionPicker.defaultVersion(try decode([Version].self, second))?.fileId, "102")
        XCTAssertNil(VersionPicker.defaultVersion([]))
    }

    func testResolveFallsBackWhenPickIsGone() {
        XCTAssertEqual(VersionPicker.resolve(versions, picked: "103")?.fileId, "103")
        XCTAssertEqual(VersionPicker.resolve(versions, picked: "999")?.fileId, "101")
        XCTAssertEqual(VersionPicker.resolve(versions, picked: nil)?.fileId, "101")
    }

    func testPlayRequestSendsFileIdAndStartMs() async throws {
        MockURLProtocol.requests = []
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockURLProtocol.self]
        let client = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "tok", profileId: "p1", session: URLSession(configuration: cfg))
        MockURLProtocol.handler = { _ in (200, Fx.play) }
        let s = try await client.play(id: "m1", profile: .apple, fileId: "103", startMs: 90_000)
        XCTAssertEqual(s.fileId, "103")
        let req = try XCTUnwrap(MockURLProtocol.requests.first)
        XCTAssertEqual(req.httpMethod, "POST")
        XCTAssertEqual(req.url?.path, "/api/v1/titles/m1/play")
        let obj = try bodyObject(req)
        XCTAssertEqual(obj["fileId"] as? String, "103")
        XCTAssertEqual(obj["startMs"] as? Int, 90_000)

        MockURLProtocol.requests = []
        _ = try await client.play(id: "m1", profile: .apple)
        let plain = try bodyObject(try XCTUnwrap(MockURLProtocol.requests.first))
        XCTAssertNil(plain["fileId"] ?? nil)
        XCTAssertFalse(plain.keys.contains("fileId"))
    }
}

// MARK: - PIN and rating management

final class ProfileAdminTests: XCTestCase {
    private var client: TachyonClient!

    override func setUp() {
        super.setUp()
        MockURLProtocol.requests = []
        MockURLProtocol.handler = nil
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockURLProtocol.self]
        client = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "tok", profileId: "p1", session: URLSession(configuration: cfg))
    }

    private func type(_ flow: inout PinChange, _ digits: String) {
        for ch in digits { flow.append(ch) }
    }

    func testSetPinNeedsNewThenConfirm() {
        var f = PinChange(action: .set, hasPin: false, skipCurrent: false)
        XCTAssertEqual(f.step, .new) // no current PIN to ask for
        type(&f, "123")
        XCTAssertNil(f.submit()) // too short
        XCTAssertEqual(f.step, .new)
        type(&f, "4")
        XCTAssertNil(f.submit())
        XCTAssertEqual(f.step, .confirm)
        XCTAssertEqual(f.entry.count, 0)
        type(&f, "1234")
        XCTAssertEqual(f.submit(), PinChange.Request(pin: "1234", currentPin: nil))
        XCTAssertEqual(f.success(profile: "Kid"), "PIN set for Kid")
    }

    func testMismatchStartsOver() {
        var f = PinChange(action: .set, hasPin: false, skipCurrent: false)
        type(&f, "1234"); _ = f.submit()
        type(&f, "1235")
        XCTAssertNil(f.submit())
        XCTAssertEqual(f.step, .new)
        XCTAssertEqual(f.error, "The PINs did not match, try again")
    }

    func testChangeNeedsCurrentPinFirst() {
        var f = PinChange(action: .change, hasPin: true, skipCurrent: false)
        XCTAssertEqual(f.step, .current)
        type(&f, "1111"); XCTAssertNil(f.submit())
        XCTAssertEqual(f.step, .new)
        type(&f, "2222"); XCTAssertNil(f.submit())
        type(&f, "2222")
        XCTAssertEqual(f.submit(), PinChange.Request(pin: "2222", currentPin: "1111"))
        XCTAssertEqual(f.success(profile: "Joe"), "PIN changed for Joe")
    }

    func testRemoveSendsNilPinWithCurrentPin() {
        var f = PinChange(action: .remove, hasPin: true, skipCurrent: false)
        XCTAssertNil(f.immediateRequest)
        type(&f, "1111")
        XCTAssertEqual(f.submit(), PinChange.Request(pin: nil, currentPin: "1111"))
        XCTAssertEqual(f.success(profile: "Joe"), "PIN removed for Joe")
    }

    func testUnrestrictedAdminSkipsCurrentPin() {
        let remove = PinChange(action: .remove, hasPin: true, skipCurrent: true)
        XCTAssertEqual(remove.immediateRequest, PinChange.Request(pin: nil, currentPin: nil))
        let change = PinChange(action: .change, hasPin: true, skipCurrent: true)
        XCTAssertEqual(change.step, .new)
        XCTAssertNil(change.immediateRequest)
    }

    func testForbiddenShowsServerMessageAndRestartsTheKeypad() {
        let forbidden = ApiError(status: 403, code: "forbidden", message: "a limited profile can't change PINs")
        var f = PinChange(action: .change, hasPin: true, skipCurrent: false)
        type(&f, "0000"); _ = f.submit(); type(&f, "5555"); _ = f.submit(); type(&f, "5555")
        XCTAssertNotNil(f.submit())
        f.fail(forbidden)
        XCTAssertEqual(f.error, "a limited profile can't change PINs")
        XCTAssertEqual(f.step, .current)
        XCTAssertEqual(f.entry.count, 0)
        // Right PIN this time.
        type(&f, "1111"); _ = f.submit(); type(&f, "5555"); _ = f.submit(); type(&f, "5555")
        XCTAssertEqual(f.submit(), PinChange.Request(pin: "5555", currentPin: "1111"))
    }

    func testAdminSkippingCurrentPinFallsBackToAskingForIt() {
        var f = PinChange(action: .remove, hasPin: true, skipCurrent: true)
        f.fail(ApiError(status: 403, code: "forbidden", message: "current PIN required"))
        XCTAssertEqual(f.step, .current)
        XCTAssertEqual(f.error, "current PIN required")
        type(&f, "1111")
        XCTAssertEqual(f.submit(), PinChange.Request(pin: nil, currentPin: "1111"))
    }

    func testOtherErrorsUseTheirDescription() {
        XCTAssertEqual(ProfileAdmin.message(for: ApiError(status: 500, code: "x", message: "boom")), "boom")
        XCTAssertEqual(ProfileAdmin.message(for: ApiError(status: 403, code: "forbidden", message: "nope")), "nope")
    }

    func testRatingText() {
        XCTAssertEqual(ProfileAdmin.ratingSuccess(profile: "Kid", rating: "PG-13"), "Kid is limited to PG-13")
        XCTAssertEqual(ProfileAdmin.ratingSuccess(profile: "Kid", rating: nil), "No rating limit for Kid")
        XCTAssertEqual(ProfileAdmin.ratingText(nil), "No limit")
    }

    func testPutPinBodyCarriesExplicitNull() async throws {
        MockURLProtocol.handler = { _ in (204, "") }
        try await client.setPin(profileId: "p1", pin: "4321", currentPin: "1234")
        var req = try XCTUnwrap(MockURLProtocol.requests.last)
        XCTAssertEqual(req.httpMethod, "PUT")
        XCTAssertEqual(req.url?.path, "/api/v1/profiles/p1/pin")
        var obj = try bodyObject(req)
        XCTAssertEqual(obj["pin"] as? String, "4321")
        XCTAssertEqual(obj["currentPin"] as? String, "1234")

        try await client.setPin(profileId: "p1", pin: nil, currentPin: "4321")
        req = try XCTUnwrap(MockURLProtocol.requests.last)
        obj = try bodyObject(req)
        XCTAssertTrue(obj.keys.contains("pin")) // an explicit null clears the PIN
        XCTAssertNil(obj["pin"] ?? nil)
        XCTAssertEqual(obj["currentPin"] as? String, "4321")
    }

    func testPutRatingBody() async throws {
        MockURLProtocol.handler = { _ in (204, "") }
        try await client.setRating(profileId: "p2", maxRating: "PG")
        var req = try XCTUnwrap(MockURLProtocol.requests.last)
        XCTAssertEqual(req.httpMethod, "PUT")
        XCTAssertEqual(req.url?.path, "/api/v1/profiles/p2/rating")
        XCTAssertEqual(try bodyObject(req)["maxRating"] as? String, "PG")
        try await client.setRating(profileId: "p2", maxRating: nil)
        req = try XCTUnwrap(MockURLProtocol.requests.last)
        XCTAssertTrue(try bodyObject(req).keys.contains("maxRating"))
    }

    func testForbiddenResponseKeepsServerMessage() async throws {
        MockURLProtocol.handler = { _ in (403, #"{"error":{"code":"forbidden","message":"a limited profile can't change its PIN"}}"#) }
        do {
            try await client.setPin(profileId: "p2", pin: "1234", currentPin: nil)
            XCTFail("expected 403")
        } catch {
            XCTAssertEqual((error as? ApiError)?.status, 403)
            XCTAssertEqual(ProfileAdmin.message(for: error), "a limited profile can't change its PIN")
        }
    }

    func testProfilesDecodeFlags() throws {
        let l = try decode(LoginResponse.self, Fx.login)
        XCTAssertTrue(l.profiles[0].needsPin)
        XCTAssertEqual(l.profiles[1].maxRating, "PG")
    }
}

// MARK: - Web reader handoff

final class HandoffTests: XCTestCase {
    func testFragmentCarriesSessionNotQueryOrPath() throws {
        let url = try XCTUnwrap(Handoff.readerURL(base: URL(string: "http://tachyon.lan:8790/")!, bookId: "42", token: "abcdef0123456789.tok", profileId: "7"))
        XCTAssertEqual(url.absoluteString, "http://tachyon.lan:8790/read/42#handoff=abcdef0123456789.tok&profile=7")
        XCTAssertNil(url.query)
        XCTAssertEqual(url.path, "/read/42")
        XCTAssertFalse(url.absoluteString.components(separatedBy: "#")[0].contains("abcdef")) // never reaches server logs
    }

    func testEscapingAndMissingParts() throws {
        let url = try XCTUnwrap(Handoff.readerURL(base: URL(string: "https://t.example/tachyon")!, bookId: "a b", token: "ab+cd/ef=gh~ijklmnop", profileId: nil))
        XCTAssertEqual(url.absoluteString, "https://t.example/tachyon/read/a%20b#handoff=ab%2Bcd%2Fef%3Dgh~ijklmnop")
        XCTAssertNil(try XCTUnwrap(Handoff.readerURL(base: URL(string: "https://t.example")!, bookId: "9", token: nil, profileId: "1")).fragment)
        XCTAssertNil(Handoff.fragment(token: "  ", profileId: "1"))
    }

    func testClientBuildsSessionURLFromItsToken() {
        let c = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "tok-0123456789abcdef", profileId: "3")
        XCTAssertEqual(c.readerSessionURL(bookId: "b1")?.absoluteString, "http://nas.local:8080/read/b1#handoff=tok-0123456789abcdef&profile=3")
        // The plain reader URL stays free of credentials.
        XCTAssertEqual(c.readerURL(bookId: "b1")?.absoluteString, "http://nas.local:8080/read/b1")
    }
}
