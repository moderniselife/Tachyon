import XCTest
import TachyonKit

final class EmailSignInTests: XCTestCase {
    private let token = "a1b2c3d4e5f6a7b8c9d0a1b2c3d4e5f6a1b2c3d4e5f6a7b8c9d0a1b2c3d4e5f6"

    func testASignInLinkNamesTheServerAndTheToken() {
        let l = EmailSignInLink.parse("tachyon://signin?s=https%3A%2F%2Ftv.example.org&t=\(token)")
        XCTAssertEqual(l, EmailSignInLink(server: "https://tv.example.org", token: token))
    }

    func testThingsThatAreNotASignInLinkAreRefused() {
        for bad in ["", "tachyon://pair?s=https%3A%2F%2Fx.org&c=AB2C3D", "tachyon://signin?s=ftp%3A%2F%2Fx.org&t=\(token)",
                    "tachyon://signin?s=https%3A%2F%2Fx.org&t=short", "tachyon://signin?s=https%3A%2F%2Fx.org&t=\(token)%26x"] {
            XCTAssertNil(EmailSignInLink.parse(bad), bad)
        }
    }

    func testTheRequestsTheAppMakes() async throws {
        MockURLProtocol.requests = []
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockURLProtocol.self]
        let c = TachyonClient(baseURL: URL(string: "http://nas.local:8080")!, session: URLSession(configuration: cfg))

        MockURLProtocol.handler = { _ in (200, #"{"enabled":true}"#) }
        let on = await c.emailEnabled()
        XCTAssertTrue(on)
        XCTAssertEqual(MockURLProtocol.requests.last?.url?.path, "/api/v1/auth/email")

        MockURLProtocol.handler = { _ in (200, #"{"ok":true,"message":"If that email has an account, a link is on its way."}"#) }
        try await c.emailLink(email: " a@b.co ", pairCode: "AB2C3D")
        var req = try XCTUnwrap(MockURLProtocol.requests.last)
        XCTAssertEqual(req.url?.path, "/api/v1/auth/email/link")
        XCTAssertNil(req.value(forHTTPHeaderField: "Authorization"))

        MockURLProtocol.handler = { _ in (401, #"{"error":{"code":"two_factor_required","message":"enter the code"}}"#) }
        do {
            _ = try await c.emailRedeem(token: "t")
            XCTFail("should ask for a code")
        } catch let e as ApiError {
            XCTAssertEqual(e.code, "two_factor_required")
        }
        req = try XCTUnwrap(MockURLProtocol.requests.last)
        XCTAssertEqual(req.url?.path, "/api/v1/auth/email/redeem")
    }

    func testTheRelayPageForATVKeepsTheCodeAfterTheHash() {
        XCTAssertEqual(relayTvLink(relayUrl: "https://relay.example.org/", code: "ab2-c3d"), "https://relay.example.org/tv#c=AB2C3D")
    }

    func testMyEmailReadsOlderAnswers() throws {
        let m = try JSONDecoder().decode(MyEmail.self, from: Data(#"{"email":"a@b.org"}"#.utf8))
        XCTAssertEqual(m.email, "a@b.org")
        XCTAssertFalse(m.confirmed)
    }
}
