import XCTest
@testable import TachyonKit

final class StreamRecoveryTests: XCTestCase {
    private func version(_ id: String, kbps: Int?, size: Int = 0) throws -> Version {
        let k = kbps.map { "\"bitrateKbps\":\($0)," } ?? ""
        let json = "{\(k)\"fileId\":\"\(id)\",\"size\":\(size)}"
        return try JSONDecoder().decode(Version.self, from: Data(json.utf8))
    }

    func testAutoSendsNoLimitOnAnOpenConnection() {
        XCTAssertEqual(StreamQuality.auto.cap(constrained: false), .none)
        XCTAssertEqual(StreamQuality.high.cap(constrained: true), .none)
        XCTAssertEqual(StreamQuality.auto.cap(constrained: true).maxHeight, 1080)
        XCTAssertEqual(StreamQuality.low.cap(constrained: false).maxBitrateKbps, 3000)
    }

    func testProfileOmitsLimitsWhenThereIsNone() throws {
        let data = try JSONEncoder().encode(PlayRequestBody(profile: .apple(cap: .none)))
        let p = try XCTUnwrap((JSONSerialization.jsonObject(with: data) as? [String: Any])?["profile"] as? [String: Any])
        XCTAssertNil(p["maxBitrateKbps"])
        XCTAssertNil(p["maxHeight"])
        let d2 = try JSONEncoder().encode(PlayRequestBody(profile: .apple(cap: StreamCap(maxBitrateKbps: 8000, maxHeight: 1080))))
        let p2 = try XCTUnwrap((JSONSerialization.jsonObject(with: d2) as? [String: Any])?["profile"] as? [String: Any])
        XCTAssertEqual(p2["maxBitrateKbps"] as? Int, 8000)
        XCTAssertEqual(p2["maxHeight"] as? Int, 1080)
    }

    func testRetryPicksTheHeaviestLighterVersionNotTheFailedOne() throws {
        let vs = [try version("remux", kbps: 24000), try version("web", kbps: 9000), try version("small", kbps: 3000)]
        var r = StreamRecovery()
        r.recordFailure(fileId: "remux")
        XCTAssertEqual(r.plan(versions: vs, failedFileId: "remux", userCap: .none).fileId, "web")
        r.recordFailure(fileId: "web")
        XCTAssertEqual(r.plan(versions: vs, failedFileId: "web", userCap: .none).fileId, "small")
    }

    func testOnlyOneAutomaticRetry() {
        var r = StreamRecovery()
        XCTAssertTrue(r.canRetryAutomatically)
        r.recordFailure(fileId: "a")
        XCTAssertTrue(r.canRetryAutomatically)
        r.recordFailure(fileId: "b")
        XCTAssertFalse(r.canRetryAutomatically)
    }

    func testSingleVersionFallsBackToALowerCeiling() throws {
        let vs = [try version("only", kbps: 24000)]
        var r = StreamRecovery()
        r.recordFailure(fileId: "only")
        let p = r.plan(versions: vs, failedFileId: "only", userCap: .none)
        XCTAssertNil(p.fileId)
        XCTAssertEqual(p.cap.maxBitrateKbps, 8000)
    }

    func testSizeIsUsedWhenBitratesAreMissing() throws {
        let vs = [try version("big", kbps: nil, size: 60), try version("mid", kbps: nil, size: 20)]
        var r = StreamRecovery()
        r.recordFailure(fileId: "big")
        XCTAssertEqual(r.plan(versions: vs, failedFileId: "big", userCap: .none).fileId, "mid")
    }

    func testUserCapIsNeverLoosened() {
        var r = StreamRecovery()
        r.recordFailure(fileId: "x")
        let p = r.plan(versions: [], failedFileId: "x", userCap: StreamCap(maxBitrateKbps: 3000, maxHeight: 720))
        XCTAssertEqual(p.cap, StreamCap(maxBitrateKbps: 3000, maxHeight: 720))
    }

    func testFailureTextIsPlainWithTheCodeAfterABlankLine() {
        let t = PlaybackErrorText.streamFailed(domain: "CoreMediaErrorDomain", code: -12927)
        let parts = t.components(separatedBy: "\n\n")
        XCTAssertTrue(parts[0].contains("too heavy"))
        XCTAssertEqual(parts[1], "CoreMediaErrorDomain -12927")
        XCTAssertTrue(PlaybackErrorText.streamFailed(domain: NSURLErrorDomain, code: -1013).contains("sign out"))
    }
}
