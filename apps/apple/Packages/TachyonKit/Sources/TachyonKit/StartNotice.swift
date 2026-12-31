import Foundation

/// What to tell someone who is looking at a spinner while a video, channel or stream starts.
/// One decision for every player: the screens only show what `message` returns, and never block or
/// cancel anything. It goes away by itself when playback starts or an error takes over.
public enum StartNotice {
    /// Seconds of waiting before the first and the second notice.
    public static let firstAfter: Double = 5
    public static let secondAfter: Double = 20

    public static let first = "Still starting. This can take up to a minute on a slow connection."
    public static let firstHeavy = "This is a 4K HDR file, so it can take longer to start. It can take up to a minute on a slow connection."
    public static let second = "Still working. Large 4K or HDR files take longer, and a slow connection makes it worse. You can keep waiting or go back."

    /// The notice for `elapsed` seconds of waiting, or nil while it is too early.
    /// `heavy`: the file is known to be 4K or HDR / Dolby Vision.
    /// `resumed`: the new session after a server restart, explained from the first second.
    public static func message(elapsed: Double, heavy: Bool, resumed: Bool = false) -> String? {
        if resumed { return ResumeAfterRestart.notice }
        if elapsed >= secondAfter { return second }
        if elapsed >= firstAfter { return heavy ? firstHeavy : first }
        return nil
    }

    /// 4K (2160 lines or about 3800 wide) or any HDR / Dolby Vision. `hdr` is the server's label
    /// ("HDR10", "Dolby Vision", ...); empty, "sdr" and "none" mean standard range.
    public static func isHeavy(width: Int?, height: Int?, hdr: String?) -> Bool {
        if (height ?? 0) >= 2000 || (width ?? 0) >= 3600 { return true }
        let h = (hdr ?? "").trimmingCharacters(in: .whitespaces).lowercased()
        return !(h.isEmpty || h == "sdr" || h == "none")
    }

    /// Same, from a play session: its video size, and the HDR label of the version being played.
    public static func isHeavy(session s: PlaySession) -> Bool {
        let v = s.versions.first { $0.fileId == s.fileId } ?? (s.versions.count == 1 ? s.versions.first : nil)
        return isHeavy(width: s.video?.width, height: s.video?.height ?? v?.resolution, hdr: v?.hdr)
    }
}

/// Where the start of a play is (`GET /sessions/{id}/start`). The labels come from the server, so
/// every app says the same words. No percentage: none of these steps can be measured.
public struct StartStage: Decodable, Equatable, Sendable {
    public let stage: Int
    public let steps: Int
    public let label: String
    public let ready: Bool

    public init(stage: Int, steps: Int, label: String, ready: Bool = false) {
        self.stage = stage; self.steps = steps; self.label = label; self.ready = ready
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        stage = try c.decodeIfPresent(Int.self, forKey: .stage) ?? 0
        steps = try c.decodeIfPresent(Int.self, forKey: .steps) ?? 0
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        ready = try c.decodeIfPresent(Bool.self, forKey: .ready) ?? false
    }

    private enum CodingKeys: String, CodingKey { case stage, steps, label, ready }

    /// "Step 2 of 3 · Fetching the first part", or nil when the server gave nothing usable.
    public var line: String? {
        guard stage >= 1, stage <= steps, !label.trimmingCharacters(in: .whitespaces).isEmpty else { return nil }
        return "Step \(stage) of \(steps) \u{00B7} \(label)"
    }
}

extension TachyonClient {
    /// Which step the start of a session is at. An older server answers 404: callers keep the plain spinner.
    public func startStage(sessionId: String) async throws -> StartStage {
        try await get("/sessions/\(Self.segment(sessionId))/start")
    }
}
