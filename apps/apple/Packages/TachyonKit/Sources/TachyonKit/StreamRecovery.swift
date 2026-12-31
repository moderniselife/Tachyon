import Foundation
import Network

/// A ceiling sent in the play profile (`maxBitrateKbps`, `maxHeight`). `nil` means no limit.
public struct StreamCap: Equatable, Hashable, Sendable {
    public var maxBitrateKbps: Int?
    public var maxHeight: Int?
    public init(maxBitrateKbps: Int? = nil, maxHeight: Int? = nil) {
        self.maxBitrateKbps = maxBitrateKbps
        self.maxHeight = maxHeight
    }
    public static let none = StreamCap()

    /// The stricter of two ceilings, field by field (a `nil` never loosens the other).
    public func tightest(with other: StreamCap) -> StreamCap {
        func low(_ a: Int?, _ b: Int?) -> Int? {
            switch (a, b) {
            case let (a?, b?): return min(a, b)
            case let (a?, nil): return a
            case let (nil, b?): return b
            default: return nil
            }
        }
        return StreamCap(maxBitrateKbps: low(maxBitrateKbps, other.maxBitrateKbps), maxHeight: low(maxHeight, other.maxHeight))
    }
}

/// Settings › Streaming quality. Auto sends no limit unless the connection is clearly metered.
public enum StreamQuality: String, CaseIterable, Identifiable, Sendable {
    case auto, high, medium, low
    public var id: String { rawValue }
    public static let key = "streamingQuality"

    public var title: String {
        switch self {
        case .auto: return "Auto"
        case .high: return "High"
        case .medium: return "Medium"
        case .low: return "Low"
        }
    }

    public var detail: String {
        switch self {
        case .auto: return "Best quality; lighter on cellular and Low Data Mode"
        case .high: return "Original quality, no limit"
        case .medium: return "Up to 1080p, about 8 Mbps"
        case .low: return "Up to 720p, about 3 Mbps"
        }
    }

    public static var saved: StreamQuality {
        StreamQuality(rawValue: UserDefaults.standard.string(forKey: key) ?? "") ?? .auto
    }

    public func cap(constrained: Bool) -> StreamCap {
        switch self {
        case .auto: return constrained ? StreamCap(maxBitrateKbps: 6000, maxHeight: 1080) : .none
        case .high: return .none
        case .medium: return StreamCap(maxBitrateKbps: 8000, maxHeight: 1080)
        case .low: return StreamCap(maxBitrateKbps: 3000, maxHeight: 720)
        }
    }

    /// The cap for a play started now: the saved setting and what the network path looks like.
    public static func currentCap() -> StreamCap { saved.cap(constrained: NetworkWatch.shared.isConstrained) }
}

/// Whether the current network path is cellular, Low Data Mode or otherwise metered.
public final class NetworkWatch: @unchecked Sendable {
    public static let shared = NetworkWatch()
    private let monitor = NWPathMonitor()
    private let lock = NSLock()
    private var constrained = false
    private init() {
        monitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            self.lock.lock(); self.constrained = path.isConstrained || path.isExpensive; self.lock.unlock()
        }
        monitor.start(queue: DispatchQueue(label: "tachyon.networkwatch"))
    }
    public var isConstrained: Bool { lock.lock(); defer { lock.unlock() }; return constrained }
}

public extension PlayProfile {
    /// The Apple profile with a ceiling; the fields are left out when there is none.
    static func apple(cap: StreamCap) -> PlayProfile {
        PlayProfile(maxHeight: cap.maxHeight, maxBitrateKbps: cap.maxBitrateKbps, maxAudioChannels: AppSettings.preferredAudioChannels())
    }
}

/// What to do after a stream fails to open: try a lighter version (once automatically, and again on
/// "Try again"), and never the version that just failed.
public struct StreamRecovery: Sendable {
    public struct Plan: Equatable, Sendable {
        /// A version to play, or nil to let the server choose under `cap`.
        public var fileId: String?
        public var cap: StreamCap
    }

    /// Failures of this title so far.
    public private(set) var failures = 0
    public private(set) var failedFiles: [String] = []
    /// At most this many automatic retries per title.
    public static let maxAutomatic = 2

    public init() {}

    public mutating func reset() { self = StreamRecovery() }

    public var canRetryAutomatically: Bool { failures < Self.maxAutomatic }

    public mutating func recordFailure(fileId: String?) {
        failures += 1
        if let fileId, !failedFiles.contains(fileId) { failedFiles.append(fileId) }
    }

    /// Lighter first: the heaviest version that is still lighter than the failed one; else any version
    /// not tried yet (lightest first); else the server's own choice under a lower ceiling.
    public func plan(versions: [Version], failedFileId: String?, userCap: StreamCap) -> Plan {
        let step: StreamCap
        switch failures {
        case ...1: step = .none
        case 2: step = StreamCap(maxBitrateKbps: 8000, maxHeight: 1080)
        default: step = StreamCap(maxBitrateKbps: 3000, maxHeight: 720)
        }
        let cap = userCap.tightest(with: step)
        let untried = versions.filter { !failedFiles.contains($0.fileId) }
        let useBitrate = !versions.isEmpty && versions.allSatisfy { ($0.bitrateKbps ?? 0) > 0 }
        func weight(_ v: Version) -> Int { useBitrate ? (v.bitrateKbps ?? 0) : v.size }
        if let failed = versions.first(where: { $0.fileId == failedFileId }) {
            let lighter = untried.filter { weight($0) < weight(failed) }
            if let pick = lighter.max(by: { weight($0) < weight($1) }) { return Plan(fileId: pick.fileId, cap: cap) }
        }
        if let pick = untried.min(by: { weight($0) < weight($1) }) { return Plan(fileId: pick.fileId, cap: cap) }
        // nothing else to try: no named version, and a lower ceiling than last time
        let lower = StreamCap(maxBitrateKbps: failures >= 3 ? 3000 : 8000, maxHeight: failures >= 3 ? 720 : 1080)
        return Plan(fileId: nil, cap: userCap.tightest(with: lower))
    }
}
