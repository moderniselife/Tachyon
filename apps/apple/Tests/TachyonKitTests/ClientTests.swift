import XCTest
import TachyonKit

final class MockURLProtocol: URLProtocol {
    static var handler: ((URLRequest) -> (Int, String))?
    static var requests: [URLRequest] = []

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        MockURLProtocol.requests.append(request)
        let (status, body) = MockURLProtocol.handler?(request) ?? (404, "{}")
        let resp = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: "HTTP/1.1", headerFields: ["Content-Type": "application/json"])!
        client?.urlProtocol(self, didReceive: resp, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Data(body.utf8))
        client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}

final class ClientTests: XCTestCase {
    private var client: TachyonClient!

    override func setUp() {
        super.setUp()
        MockURLProtocol.requests = []
        MockURLProtocol.handler = nil
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockURLProtocol.self]
        client = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "tok", profileId: "p1", session: URLSession(configuration: cfg))
    }

    func testRequestHeadersAndUrl() async throws {
        MockURLProtocol.handler = { _ in (200, Fixtures.libraries) }
        let libs = try await client.libraries()
        XCTAssertEqual(libs.count, 2)
        let req = try XCTUnwrap(MockURLProtocol.requests.first)
        XCTAssertEqual(req.url?.absoluteString, "http://nas.local:8080/api/v1/libraries")
        XCTAssertEqual(req.value(forHTTPHeaderField: "Authorization"), "Bearer tok")
        XCTAssertEqual(req.value(forHTTPHeaderField: "X-Tachyon-Profile"), "p1")
    }

    func testLibraryTitlesQuery() async throws {
        MockURLProtocol.handler = { _ in (200, Fixtures.page(items: [Fixtures.titleCard], next: "c2")) }
        let page = try await client.libraryTitles(id: "lib1", filter: .unwatched, sort: .title, cursor: "c1", limit: 30)
        XCTAssertEqual(page.nextCursor, "c2")
        let comps = URLComponents(url: try XCTUnwrap(MockURLProtocol.requests.first?.url), resolvingAgainstBaseURL: false)
        XCTAssertEqual(comps?.path, "/api/v1/libraries/lib1/titles")
        let q = Dictionary(uniqueKeysWithValues: (comps?.queryItems ?? []).map { ($0.name, $0.value ?? "") })
        XCTAssertEqual(q["filter"], "unwatched")
        XCTAssertEqual(q["sort"], "title")
        XCTAssertEqual(q["cursor"], "c1")
        XCTAssertEqual(q["limit"], "30")
    }

    func testCollectPagesFollowsCursorsUntilNull() async throws {
        MockURLProtocol.handler = { req in
            let cursor = URLComponents(url: req.url!, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "cursor" }?.value
            switch cursor {
            case nil: return (200, Fixtures.page(items: [Fixtures.titleCard], next: "a"))
            case "a": return (200, Fixtures.page(items: [Fixtures.titleCard, Fixtures.seasonCard], next: "b"))
            default: return (200, Fixtures.page(items: [Fixtures.seasonCard], next: nil))
            }
        }
        let all = try await collectPages { cursor in
            try await self.client.libraryTitles(id: "lib1", cursor: cursor)
        }
        XCTAssertEqual(all.count, 4)
        XCTAssertEqual(MockURLProtocol.requests.count, 3)
    }

    func testErrorEnvelope() async {
        MockURLProtocol.handler = { _ in (401, #"{"error":{"code":"unauthorized","message":"bad token"}}"#) }
        do {
            _ = try await client.home()
            XCTFail("expected error")
        } catch let e as ApiError {
            XCTAssertEqual(e.status, 401)
            XCTAssertEqual(e.code, "unauthorized")
            XCTAssertEqual(e.message, "bad token")
            XCTAssertTrue(e.isUnauthorized)
        } catch {
            XCTFail("wrong error \(error)")
        }
    }

    func testTwoStepSignInSendsTheCodeAndSaysWhenItIsNeeded() async throws {
        MockURLProtocol.handler = { req in
            let body = req.httpBodyStream.map { s -> Data in
                s.open(); defer { s.close() }
                var d = Data(); var buf = [UInt8](repeating: 0, count: 4096)
                while s.hasBytesAvailable { let n = s.read(&buf, maxLength: buf.count); if n <= 0 { break }; d.append(buf, count: n) }
                return d
            } ?? req.httpBody ?? Data()
            let json = (try? JSONSerialization.jsonObject(with: body)) as? [String: Any] ?? [:]
            if json["code"] as? String == "123456" {
                return (200, #"{"token":"t","user":{"id":"1","name":"joe","isAdmin":true},"profiles":[]}"#)
            }
            return (401, #"{"error":{"code":"two_factor_required","message":"enter the code from your authenticator app"}}"#)
        }
        do {
            _ = try await client.login(username: "joe", password: "pw for tests 7")
            XCTFail("expected the code to be asked for")
        } catch let e as ApiError {
            XCTAssertTrue(e.needsTwoFactorCode)
        }
        let ok = try? await client.login(username: "joe", password: "pw for tests 7", code: "123456")
        XCTAssertEqual(ok?.token, "t")
    }

    func testNextNullAndNoContent() async throws {
        MockURLProtocol.handler = { _ in (200, "null") }
        let n = try await client.next(id: "t1")
        XCTAssertNil(n)
        MockURLProtocol.handler = { _ in (200, Fixtures.episodeCard) }
        let e = try await client.next(id: "t1")
        XCTAssertEqual(e?.id, "e5")
    }

    func testPlayPostsProfileBody() async throws {
        MockURLProtocol.handler = { _ in (200, Fixtures.playHls) }
        let s = try await client.play(id: "e5", profile: .apple)
        XCTAssertEqual(s.id, "sess2")
        let req = try XCTUnwrap(MockURLProtocol.requests.first)
        XCTAssertEqual(req.httpMethod, "POST")
        XCTAssertEqual(req.url?.path, "/api/v1/titles/e5/play")
    }

    func testSearchUnwrapsItems() async throws {
        MockURLProtocol.handler = { _ in (200, "{\"items\":[\(Fixtures.titleCard)]}") }
        let r = try await client.search("office")
        XCTAssertEqual(r.count, 1)
    }

    func testSearchReadsTheHiddenSectionAndOlderServersHaveNone() async throws {
        MockURLProtocol.handler = { _ in (200, "{\"items\":[],\"hidden\":[\(Fixtures.titleCard)]}") }
        let r = try await client.searchAll("wicked")
        XCTAssertEqual(r.items.count, 0)
        XCTAssertEqual(r.hidden.count, 1)
        MockURLProtocol.handler = { _ in (200, "{\"items\":[\(Fixtures.titleCard)]}") }
        let old = try await client.searchAll("office")
        XCTAssertEqual(old.hidden.count, 0)
    }

    func testMediaURLAddsTokenAndWidth() {
        let u = client.mediaURL("/api/v1/art/abc", width: 300)
        XCTAssertEqual(u?.absoluteString, "http://nas.local:8080/api/v1/art/abc?w=300&token=tok")
        let existing = client.mediaURL("/stream/x/y.mp4?token=zzz")
        XCTAssertEqual(existing?.absoluteString, "http://nas.local:8080/stream/x/y.mp4?token=zzz")
        let foreign = client.mediaURL("https://image.example.com/a.jpg")
        XCTAssertEqual(foreign?.absoluteString, "https://image.example.com/a.jpg")
        XCTAssertNil(client.mediaURL(nil))
    }
}
