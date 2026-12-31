import XCTest
@testable import TachyonKit

final class ServerStateTests: XCTestCase {
    func testAnAnswerIsUpExceptTheProxyOnes() {
        XCTAssertEqual(ServerState.classify(status: 200), .up)
        XCTAssertEqual(ServerState.classify(status: 401), .up)
        XCTAssertEqual(ServerState.classify(status: 500), .up)
        for code in [502, 503, 504] { XCTAssertEqual(ServerState.classify(status: code), .down) }
    }

    func testRefusedIsDownButATimeoutIsSlow() {
        XCTAssertEqual(ServerState.classify(error: URLError(.cannotConnectToHost)), .down)
        XCTAssertEqual(ServerState.classify(error: URLError(.networkConnectionLost)), .down)
        XCTAssertEqual(ServerState.classify(error: URLError(.timedOut)), .slow)
    }

    func testSlowWordsSayItIsNotARestart() {
        XCTAssertTrue(ServerState.slowText(live: false, what: "this", at: "12:00").contains("isn't restarting"))
        XCTAssertTrue(ServerState.slowText(live: true, what: "BBC One", at: "").contains("BBC One"))
    }
}
