import Foundation

/// The picture quality a play session has (absent from older servers and for files sent as they are).
public struct PlayQuality: Decodable, Hashable, Sendable {
    /// What was asked for: "auto", "original", "high", "medium" or "low".
    public let setting: String
    /// What plays.
    public let level: String
    /// The server lowered it by advice (this player followed it).
    public let automatic: Bool
    public let reason: String?
    /// A plain sentence to show when `automatic`.
    public let message: String?
    public let options: [QualityOption]

    private enum Keys: String, CodingKey { case setting, level, automatic, reason, message, options }

    public init(setting: String = "original", level: String = "original", automatic: Bool = false, reason: String? = nil, message: String? = nil, options: [QualityOption] = []) {
        self.setting = setting
        self.level = level
        self.automatic = automatic
        self.reason = reason
        self.message = message
        self.options = options
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        setting = try c.decodeIfPresent(String.self, forKey: .setting) ?? "original"
        level = try c.decodeIfPresent(String.self, forKey: .level) ?? "original"
        automatic = try c.decodeIfPresent(Bool.self, forKey: .automatic) ?? false
        reason = try c.decodeIfPresent(String.self, forKey: .reason)
        message = try c.decodeIfPresent(String.self, forKey: .message)
        options = (try? c.decodeIfPresent([QualityOption].self, forKey: .options)) ?? []
    }
}

public struct QualityOption: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let label: String
}

/// The answer to `POST /sessions/{id}/quality`.
public struct QualityAdvice: Decodable, Sendable, Equatable {
    public let action: String
    public let level: String?
    public let cause: String?
    public let message: String?

    private enum Keys: String, CodingKey { case action, level, cause, message }

    public init(action: String = "none", level: String? = nil, cause: String? = nil, message: String? = nil) {
        self.action = action
        self.level = level
        self.cause = cause
        self.message = message
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        action = try c.decodeIfPresent(String.self, forKey: .action) ?? "none"
        level = try c.decodeIfPresent(String.self, forKey: .level)
        cause = try c.decodeIfPresent(String.self, forKey: .cause)
        message = try c.decodeIfPresent(String.self, forKey: .message)
    }
}

/// The player's quality choice on this device, and the stalls the server needs to judge the whole path
/// (same rules as web/src/lib/quality.ts).
public enum PlayerQuality {
    public static let key = "playerQuality"
    public static let settings = ["auto", "original", "high", "medium", "low"]

    /// What the person picked in the player: nil follows Settings > Streaming quality (Auto by default).
    public static var saved: String? {
        UserDefaults.standard.string(forKey: key).flatMap { settings.contains($0) && $0 != "auto" ? $0 : nil }
    }

    public static func save(_ id: String) {
        if id == "auto" || !settings.contains(id) { UserDefaults.standard.removeObject(forKey: key) } else { UserDefaults.standard.set(id, forKey: key) }
    }

    /// What is chosen for a session: Auto when the server lowered it by itself, else what was asked for.
    public static func chosen(_ q: PlayQuality?) -> String {
        guard let q else { return "auto" }
        if q.automatic { return "auto" }
        return settings.contains(q.setting) ? q.setting : "auto"
    }

    /// Whether the server may advise on this session: Auto, or one it already lowered.
    public static func advisable(_ q: PlayQuality?) -> Bool {
        guard let q else { return false }
        return q.setting == "auto" || q.automatic
    }

    /// A freeze shorter than this is a hiccup, not a stall.
    public static let stallMin: TimeInterval = 1.5
}

/// Running totals of the stalls in one play session (the server wants totals, not events).
public struct StallMeter: Sendable {
    public private(set) var stalls = 0
    public private(set) var bufferingMs = 0
    private var since: TimeInterval?

    public init() {}

    public mutating func begin(at now: TimeInterval) { if since == nil { since = now } }

    /// Playback paused, a seek, or a restart: a freeze in progress is not a stall.
    public mutating func cancel() { since = nil }

    /// The picture moves again. True when that was a stall (long enough to count).
    @discardableResult
    public mutating func end(at now: TimeInterval) -> Bool {
        guard let s = since else { return false }
        since = nil
        let d = now - s
        guard d >= PlayerQuality.stallMin else { return false }
        stalls += 1
        bufferingMs += Int(d * 1000)
        return true
    }

    /// Totals including a stall still going on, once it is long enough.
    public func totals(at now: TimeInterval) -> (stalls: Int, bufferingMs: Int) {
        guard let s = since else { return (stalls, bufferingMs) }
        let d = now - s
        return d >= PlayerQuality.stallMin ? (stalls + 1, bufferingMs + Int(d * 1000)) : (stalls, bufferingMs)
    }
}

struct QualityReportBody: Encodable {
    let stalls: Int
    let bufferingMs: Int
    let bandwidthKbps: Int?
    let bufferAheadMs: Int?
}

extension TachyonClient {
    /// The stalls so far (running totals), the player's own line estimate and its buffer; the answer says whether to
    /// keep the quality, step down or offer the way back.
    public func sessionQuality(sessionId: String, stalls: Int, bufferingMs: Int, bandwidthKbps: Int?, bufferAheadMs: Int?) async throws -> QualityAdvice {
        try await post("/sessions/\(Self.segment(sessionId))/quality", body: QualityReportBody(stalls: stalls, bufferingMs: bufferingMs, bandwidthKbps: bandwidthKbps, bufferAheadMs: bufferAheadMs))
    }
}
