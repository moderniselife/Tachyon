import Foundation

/// What the connection test's numbers mean, in the server's words (the same in every app).
public struct ConnectionVerdict: Decodable, Sendable, Equatable {
    public let code: String
    public let text: String
    public let needMbps: Double?

    public init(code: String = "", text: String = "", needMbps: Double? = nil) {
        self.code = code
        self.text = text
        self.needMbps = needMbps
    }

    private enum CodingKeys: String, CodingKey { case code, text, needMbps }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        code = try c.decodeIfPresent(String.self, forKey: .code) ?? ""
        text = try c.decodeIfPresent(String.self, forKey: .text) ?? ""
        needMbps = try c.decodeIfPresent(Double.self, forKey: .needMbps)
    }
}

/// `GET /connection/verdict`: what a device's speed means on its own.
struct DeviceVerdictReply: Decodable {
    let verdict: ConnectionVerdict
}

/// The title this profile played last, for a test started from Settings (both nil when none).
public struct SampleTitle: Decodable, Sendable, Equatable {
    public let titleId: String?
    public let name: String?

    public init(titleId: String? = nil, name: String? = nil) {
        self.titleId = titleId
        self.name = name
    }

    private enum CodingKeys: String, CodingKey { case titleId, name }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        titleId = try c.decodeIfPresent(String.self, forKey: .titleId)
        name = try c.decodeIfPresent(String.self, forKey: .name)
    }
}

/// `GET /titles/{id}/connection-test`: the server read a short sample from where the file lives.
public struct TitleConnectionTest: Decodable, Sendable, Equatable {
    public let titleId: String
    public let fileId: String
    /// `local`, `remote` or `friend`.
    public let sourceKind: String
    /// Where the file lives, in words.
    public let sourceLabel: String
    public let bitrateMbps: Double?
    public let sourceMbps: Double?
    public let firstByteMs: Int?
    public let sampleBytes: Int?
    public let sourceTested: Bool
    public let clientMbps: Double?
    public let pingMs: Double?
    public let verdict: ConnectionVerdict

    public init(
        titleId: String = "", fileId: String = "", sourceKind: String = "", sourceLabel: String = "",
        bitrateMbps: Double? = nil, sourceMbps: Double? = nil, firstByteMs: Int? = nil, sampleBytes: Int? = nil,
        sourceTested: Bool = false, clientMbps: Double? = nil, pingMs: Double? = nil, verdict: ConnectionVerdict = ConnectionVerdict()
    ) {
        self.titleId = titleId
        self.fileId = fileId
        self.sourceKind = sourceKind
        self.sourceLabel = sourceLabel
        self.bitrateMbps = bitrateMbps
        self.sourceMbps = sourceMbps
        self.firstByteMs = firstByteMs
        self.sampleBytes = sampleBytes
        self.sourceTested = sourceTested
        self.clientMbps = clientMbps
        self.pingMs = pingMs
        self.verdict = verdict
    }

    private enum CodingKeys: String, CodingKey {
        case titleId, fileId, sourceKind, sourceLabel, bitrateMbps, sourceMbps, firstByteMs, sampleBytes, sourceTested, clientMbps, pingMs, verdict
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        titleId = try c.decodeIfPresent(String.self, forKey: .titleId) ?? ""
        fileId = try c.decodeIfPresent(String.self, forKey: .fileId) ?? ""
        sourceKind = try c.decodeIfPresent(String.self, forKey: .sourceKind) ?? ""
        sourceLabel = try c.decodeIfPresent(String.self, forKey: .sourceLabel) ?? ""
        bitrateMbps = try c.decodeIfPresent(Double.self, forKey: .bitrateMbps)
        sourceMbps = try c.decodeIfPresent(Double.self, forKey: .sourceMbps)
        firstByteMs = try c.decodeIfPresent(Int.self, forKey: .firstByteMs)
        sampleBytes = try c.decodeIfPresent(Int.self, forKey: .sampleBytes)
        sourceTested = try c.decodeIfPresent(Bool.self, forKey: .sourceTested) ?? false
        clientMbps = try c.decodeIfPresent(Double.self, forKey: .clientMbps)
        pingMs = try c.decodeIfPresent(Double.self, forKey: .pingMs)
        verdict = try c.decodeIfPresent(ConnectionVerdict.self, forKey: .verdict) ?? ConnectionVerdict()
    }
}

public struct ConnectionResult: Sendable, Equatable {
    public let deviceMbps: Double
    public let pingMs: Double
    public let device: ConnectionVerdict
    public let title: TitleConnectionTest?
    /// The title the test used when Settings picked the last played one.
    public let titleName: String?

    public init(deviceMbps: Double, pingMs: Double, device: ConnectionVerdict, title: TitleConnectionTest?, titleName: String?) {
        self.deviceMbps = deviceMbps
        self.pingMs = pingMs
        self.device = device
        self.title = title
        self.titleName = titleName
    }

    /// The sentence to show: the title's verdict when one was made, else the device's.
    public var verdict: ConnectionVerdict { title?.verdict ?? device }
}

/// The arithmetic and wording of the connection test.
public enum ConnectionLogic {
    public static func median(_ xs: [Double]) -> Double {
        xs.isEmpty ? 0 : xs.sorted()[xs.count / 2]
    }

    /// Mbit/s of `bytes` that took `seconds`, less one round trip of waiting for the first byte
    /// (never more than half the time); 0 when nothing measurable arrived.
    public static func mbps(bytes: Int, seconds: Double, pingMs: Double = 0) -> Double {
        guard bytes > 0, seconds > 0 else { return 0 }
        let waited = min(pingMs / 1000, seconds / 2)
        return Double(bytes) * 8 / (seconds - waited) / 1e6
    }

    /// Mbit/s over several downloads.
    public static func mbps(reads: [(bytes: Int, seconds: Double)], pingMs: Double) -> Double {
        mbps(bytes: reads.reduce(0) { $0 + $1.bytes }, seconds: reads.reduce(0) { $0 + $1.seconds }, pingMs: pingMs * Double(reads.count))
    }

    private static func one(_ v: Double) -> String { String(format: "%.1f", v) }

    /// "42.0 Mbit/s (5.3 MB/s)".
    public static func speedText(_ mbps: Double) -> String {
        let m = mbps >= 100 ? String(Int(mbps.rounded())) : one(mbps)
        return "\(m) Mbit/s (\(one(mbps / 8)) MB/s)"
    }

    /// The result as label and value lines.
    public static func lines(_ r: ConnectionResult) -> [(label: String, value: String)] {
        var out: [(label: String, value: String)] = [
            ("Your device to Tachyon", "\(speedText(r.deviceMbps)), delay \(Int(r.pingMs.rounded())) ms"),
        ]
        if let t = r.title {
            if t.sourceTested, let s = t.sourceMbps {
                out.append(("Tachyon to where this is stored", speedText(s) + (t.firstByteMs.map { ", first data after \($0) ms" } ?? "")))
            }
            out.append(("Stored on", t.sourceLabel + (t.sourceTested ? "" : " (not tested from here)")))
            if let need = t.verdict.needMbps { out.append(("This needs about", "\(one(need)) Mbit/s")) }
        }
        if let n = r.titleName { out.append(("Tested with", n)) }
        return out
    }

    /// What to tell someone when a test could not finish.
    public static func errorText(_ message: String?) -> String {
        guard let m = message, !m.isEmpty else { return "The test did not finish. Check that you are online and try again." }
        return "\(m) Check that you are online and try again."
    }
}

public extension TachyonClient {
    func connectionPing() async throws { _ = try await send("GET", "/connection/ping") }

    func connectionVerdict(mbps: Double, pingMs: Int) async throws -> ConnectionVerdict {
        let r: DeviceVerdictReply = try await get("/connection/verdict", query: ["mbps": String(format: "%.2f", mbps), "pingMs": String(pingMs)])
        return r.verdict
    }

    func connectionSampleTitle() async throws -> SampleTitle { try await get("/connection/sample-title") }

    func titleConnectionTest(id: String, clientMbps: Double, pingMs: Int) async throws -> TitleConnectionTest {
        try await get("/titles/\(Self.segment(id))/connection-test", query: ["clientMbps": String(format: "%.2f", clientMbps), "pingMs": String(pingMs)])
    }

    /// The whole test: this device to the server (delay, then download speed), then, for a title,
    /// the server to where that title is stored. `useLastPlayed` picks the title played last.
    func runConnectionTest(titleId: String?, useLastPlayed: Bool = false, progress: @Sendable (String) -> Void = { _ in }) async throws -> ConnectionResult {
        progress("Measuring the delay\u{2026}")
        var pings: [Double] = []
        for _ in 0..<5 {
            let t = Date()
            try await connectionPing()
            pings.append(Date().timeIntervalSince(t) * 1000)
        }
        let ping = ConnectionLogic.median(pings)
        progress("Measuring the download speed\u{2026}")
        let began = Date()
        var reads: [(bytes: Int, seconds: Double)] = []
        while reads.count < 4, Date().timeIntervalSince(began) < 5 {
            reads.append(try await connectionDownload(bytes: 8 * 1024 * 1024))
        }
        try Task.checkCancellation()
        let mbps = ConnectionLogic.mbps(reads: reads, pingMs: ping)
        let device = try await connectionVerdict(mbps: mbps, pingMs: Int(ping.rounded()))
        var id = titleId
        var name: String?
        if id == nil, useLastPlayed {
            let last = try await connectionSampleTitle()
            id = last.titleId
            name = last.name
        }
        var title: TitleConnectionTest?
        if let id {
            progress("Testing the server\u{2019}s link to where this is stored\u{2026}")
            title = try await titleConnectionTest(id: id, clientMbps: mbps, pingMs: Int(ping.rounded()))
        }
        return ConnectionResult(deviceMbps: mbps, pingMs: ping, device: device, title: title, titleName: name)
    }
}
