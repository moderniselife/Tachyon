import XCTest
import TachyonKit

final class PairingTests: XCTestCase {
    func testATypedCodeIsReadLoosely() {
        XCTAssertEqual(PairLink.parse(" ab2-c3d "), PairLink(code: "AB2C3D", server: nil))
        XCTAssertNil(PairLink.parse("AB0C3D")) // no 0, O, 1, I or L in a code
        XCTAssertNil(PairLink.parse("AB2C3"))
    }

    func testTheQrCodeRoundTrips() {
        let link = PairLink.link(server: "http://192.168.1.20:8790", code: "AB2C3D")
        XCTAssertEqual(link, "tachyon://pair?s=http%3A%2F%2F192.168.1.20%3A8790&c=AB2C3D")
        XCTAssertEqual(PairLink.parse(link), PairLink(code: "AB2C3D", server: "http://192.168.1.20:8790"))
    }

    func testTheWebFormIsReadAndAnythingElseIsNot() {
        XCTAssertEqual(PairLink.parse("https://tachyon.example.com/pair?c=AB2C3D"), PairLink(code: "AB2C3D", server: "https://tachyon.example.com"))
        for bad in ["", "hello", "https://example.com/other?c=AB2C3D", "tachyon://join?c=AB2C3D", "tachyon://pair?c=nope", "javascript:alert(1)"] {
            XCTAssertNil(PairLink.parse(bad), bad)
        }
        // a server that is not http(s) is dropped
        XCTAssertEqual(PairLink.parse("tachyon://pair?s=javascript%3Aalert(1)&c=AB2C3D"), PairLink(code: "AB2C3D", server: nil))
    }

    func testALinkIsForItsServerOnly() {
        XCTAssertTrue(PairLink(code: "AB2C3D", server: nil).isFor("http://a:1"))
        XCTAssertTrue(PairLink(code: "AB2C3D", server: "http://a:1").isFor("http://a:1/"))
        XCTAssertFalse(PairLink(code: "AB2C3D", server: "http://b:1").isFor("http://a:1"))
    }

    func testTheRequestsTheTvAndThePhoneMake() async throws {
        MockURLProtocol.requests = []
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockURLProtocol.self]
        let tv = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, session: URLSession(configuration: cfg))
        let phone = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, token: "phone-token", session: URLSession(configuration: cfg))

        MockURLProtocol.handler = { _ in (200, #"{"code":"AB2C3D","secret":"s3","expiresIn":600}"#) }
        let start = try await tv.pairStart(clientName: "Apple TV")
        XCTAssertEqual(start.code, "AB2C3D")
        var req = try XCTUnwrap(MockURLProtocol.requests.last)
        XCTAssertEqual(req.httpMethod, "POST")
        XCTAssertEqual(req.url?.path, "/api/v1/auth/pair/start")
        XCTAssertNil(req.value(forHTTPHeaderField: "Authorization"))
        XCTAssertEqual(req.value(forHTTPHeaderField: "X-Tachyon-Client"), "Apple TV")

        MockURLProtocol.handler = { _ in (200, #"{"status":"pending"}"#) }
        let poll = try await tv.pairPoll(code: "AB2C3D", secret: "s3")
        XCTAssertEqual(poll.status, "pending")
        req = try XCTUnwrap(MockURLProtocol.requests.last)
        XCTAssertEqual(req.url?.absoluteString, "http://nas.local:8080/api/v1/auth/pair/AB2C3D?secret=s3")

        MockURLProtocol.handler = { _ in (200, #"{"valid":true,"device":"Apple TV"}"#) }
        let info = try await phone.pairInfo(code: "AB2C3D")
        XCTAssertEqual(info.device, "Apple TV")
        XCTAssertEqual(MockURLProtocol.requests.last?.value(forHTTPHeaderField: "Authorization"), "Bearer phone-token")

        MockURLProtocol.handler = { _ in (200, #"{"ok":true,"device":"Apple TV"}"#) }
        let approved = try await phone.pairApprove(code: "AB2C3D")
        XCTAssertTrue(approved.ok)
        req = try XCTUnwrap(MockURLProtocol.requests.last)
        XCTAssertEqual(req.url?.path, "/api/v1/auth/pair")
    }
}
