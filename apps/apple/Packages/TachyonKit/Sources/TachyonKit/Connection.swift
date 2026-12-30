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
    /// How long each step may take. A slow link must not make the test slow: it stops reading at
    /// the budget and works with what arrived (the same numbers in every app).
    public static let pings = 3
    public static let pingBudget = 2.0
    public static let downloadBudget = 3.0
    public static let maxReads = 3
    /// A device this fast needs no more reading: nothing plays faster than this.
    public static let enoughMbps = 60.0
    /// The server reads from the source for at most 6 seconds.
    public static let titleTestBudget = 12.0

    /// Whether to take another download after `reads` of them in `elapsed` seconds, the last at `mbps`.
    public static func moreReads(reads: Int, elapsed: Double, mbps: Double) -> Bool {
        reads < maxReads && elapsed < downloadBudget && mbps < enoughMbps
    }

    /// How much to download next: what a link of `mbps` moves in most of the `secondsLeft`, from
    /// 256 KB (the first probe, before the speed is known) up to 8 MB.
    public static func nextReadBytes(mbps: Double, secondsLeft: Double) -> Int {
        guard mbps > 0 else { return 512 * 1024 }
        let fits = mbps * 1_000_000 / 8 * max(secondsLeft, 0) * 0.7
        return Int(min(8 * 1024 * 1024, max(256 * 1024, fits)))
    }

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

    private func lastPlayedTitle(wanted: Bool) async throws -> SampleTitle? {
        wanted ? try await connectionSampleTitle() : nil
    }

    /// Runs `work` and gives up on it after `seconds`: nil when it did not finish in time.
    private func within<T: Sendable>(_ seconds: Double, _ work: @escaping @Sendable () async throws -> T) async throws -> T? {
        try await withThrowingTaskGroup(of: T?.self) { group in
            group.addTask { try await work() }
            group.addTask {
                try await Task.sleep(nanoseconds: UInt64(max(seconds, 0.1) * 1_000_000_000))
                return nil
            }
            let first = try await group.next() ?? nil
            group.cancelAll()
            return first
        }
    }

    /// One download of `bytes` that ends at `budget` seconds: `finished` false when it did not
    /// arrive in time (then the link is slower than `bytes` over `budget`).
    private func connectionDownload(bytes: Int, budget: Double) async throws -> (bytes: Int, seconds: Double, finished: Bool) {
        let r = try await within(budget) { try await self.connectionDownload(bytes: bytes) }
        guard let r else { return (bytes, budget, false) }
        return (r.bytes, r.seconds, true)
    }

    /// The whole test: this device to the server (delay, then download speed), then, for a title,
    /// the server to where that title is stored. `useLastPlayed` picks the title played last. Each
    /// step has a time budget, the title played last is looked up while the device is measured, and
    /// the device's own verdict is fetched while the server reads from the source.
    func runConnectionTest(titleId: String?, useLastPlayed: Bool = false, progress: @Sendable (String) -> Void = { _ in }) async throws -> ConnectionResult {
        async let lastPlayed = lastPlayedTitle(wanted: titleId == nil && useLastPlayed)
        progress("Measuring the delay\u{2026}")
        var pings: [Double] = []
        let pingStart = Date()
        while pings.count < ConnectionLogic.pings, pings.isEmpty || Date().timeIntervalSince(pingStart) < ConnectionLogic.pingBudget {
            let t = Date()
            try await connectionPing()
            pings.append(Date().timeIntervalSince(t) * 1000)
        }
        let ping = ConnectionLogic.median(pings)
        progress("Measuring the download speed\u{2026}")
        let began = Date()
        var reads: [(bytes: Int, seconds: Double)] = []
        var mbps = 0.0
        var size = ConnectionLogic.nextReadBytes(mbps: 0, secondsLeft: 0)
        while true {
            let elapsed = Date().timeIntervalSince(began)
            let left = max(0.3, ConnectionLogic.downloadBudget - elapsed)
            let r = try await connectionDownload(bytes: size, budget: left)
            if !r.finished {
                // not even this much arrived in time: slower than it over the budget
                if reads.isEmpty { reads.append((bytes: r.bytes, seconds: r.seconds)) }
                break
            }
            reads.append((bytes: r.bytes, seconds: r.seconds))
            mbps = ConnectionLogic.mbps(reads: reads, pingMs: ping)
            let now = Date().timeIntervalSince(began)
            guard ConnectionLogic.moreReads(reads: reads.count, elapsed: now, mbps: mbps) else { break }
            size = ConnectionLogic.nextReadBytes(mbps: mbps, secondsLeft: ConnectionLogic.downloadBudget - now)
        }
        try Task.checkCancellation()
        mbps = ConnectionLogic.mbps(reads: reads, pingMs: ping)
        let pingMs = Int(ping.rounded())
        async let deviceVerdict = connectionVerdict(mbps: mbps, pingMs: pingMs)
        var id = titleId
        var name: String?
        if let last = try await lastPlayed {
            id = last.titleId
            name = last.name
        }
        var title: TitleConnectionTest?
        if let id {
            progress("Testing the server\u{2019}s link to where this is stored\u{2026}")
            let speed = mbps
            guard let t = try await within(ConnectionLogic.titleTestBudget, { try await self.titleConnectionTest(id: id, clientMbps: speed, pingMs: pingMs) }) else {
                throw ApiError(status: 0, code: "connection_test", message: "The server took too long to read this from where it is stored.")
            }
            title = t
        }
        return ConnectionResult(deviceMbps: mbps, pingMs: ping, device: try await deviceVerdict, title: title, titleName: name)
    }
}
