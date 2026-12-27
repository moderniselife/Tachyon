import Foundation

/// "Stats for nerds" in the player: what is playing, how it is delivered and how it is going. Plain
/// numbers and words, no UI: the same lines, in the same order, as the web, Android and Xbox apps.
/// Nothing here is a web address, a token or a host name.
public struct PlayerStatsFacts: Sendable {
    public var title: String
    public var versionLabel: String?
    public var container: String
    public var videoCodec: String?
    public var videoWidth: Int?
    public var videoHeight: Int?
    public var sourceBitrateKbps: Int?
    public var hdr: String?
    public var audioCodec: String?
    public var audioLanguage: String?
    public var audioChannels: Int?
    public var atmos: Bool
    public var subtitle: String?
    public var method: String
    public var reasons: [String]
    public var sourceLabel: String
    public var sessionId: String

    public init(title: String, versionLabel: String? = nil, container: String = "other", videoCodec: String? = nil, videoWidth: Int? = nil,
                videoHeight: Int? = nil, sourceBitrateKbps: Int? = nil, hdr: String? = nil, audioCodec: String? = nil, audioLanguage: String? = nil,
                audioChannels: Int? = nil, atmos: Bool = false, subtitle: String? = nil, method: String = "direct", reasons: [String] = [],
                sourceLabel: String = "", sessionId: String = "") {
        self.title = title; self.versionLabel = versionLabel; self.container = container; self.videoCodec = videoCodec
        self.videoWidth = videoWidth; self.videoHeight = videoHeight; self.sourceBitrateKbps = sourceBitrateKbps; self.hdr = hdr
        self.audioCodec = audioCodec; self.audioLanguage = audioLanguage; self.audioChannels = audioChannels; self.atmos = atmos
        self.subtitle = subtitle; self.method = method; self.reasons = reasons; self.sourceLabel = sourceLabel; self.sessionId = sessionId
    }

    /// From a play session. `title` is what the player shows ("Show S01 E02"); `subtitle` the subtitle track on screen, if any.
    public init(session s: PlaySession, title: String, subtitle: String?) {
        let version = s.versions.first { $0.fileId == s.fileId }
        let audio = s.tracks.filter { $0.type == .audio && $0.generated == nil }
        let a = audio.first { $0.`default` } ?? audio.first
        self.init(
            title: title, versionLabel: version?.label, container: s.container, videoCodec: s.video?.codec,
            videoWidth: s.video?.width, videoHeight: s.video?.height, sourceBitrateKbps: s.video?.bitrateKbps, hdr: version?.hdr,
            audioCodec: a?.codec, audioLanguage: a?.language, audioChannels: version?.audioChannels, atmos: version?.atmos ?? false,
            subtitle: subtitle, method: s.method ?? "direct", reasons: s.reasons, sourceLabel: s.sourceLabel, sessionId: s.id
        )
    }
}

/// What the player measures live. Each field is nil when this player cannot tell.
public struct PlayerStatsLive: Sendable {
    public var playerName: String
    /// What the stream is being shown as, in pixels.
    public var shownWidth: Int?
    public var shownHeight: Int?
    public var frameRate: Double?
    public var hdr: String?
    /// The bitrate the stream asks for, bits per second.
    public var levelBps: Int?
    /// What the player actually downloaded, bits per second.
    public var throughputBps: Int?
    public var bufferAheadSeconds: Double
    public var droppedFrames: Int?
    public var stalls: Int
    public var lastError: String?
    public var app: String
    public var device: String
    public var screen: String?

    public init(playerName: String, shownWidth: Int? = nil, shownHeight: Int? = nil, frameRate: Double? = nil, hdr: String? = nil,
                levelBps: Int? = nil, throughputBps: Int? = nil, bufferAheadSeconds: Double = 0, droppedFrames: Int? = nil,
                stalls: Int = 0, lastError: String? = nil, app: String = "", device: String = "", screen: String? = nil) {
        self.playerName = playerName; self.shownWidth = shownWidth; self.shownHeight = shownHeight; self.frameRate = frameRate; self.hdr = hdr
        self.levelBps = levelBps; self.throughputBps = throughputBps; self.bufferAheadSeconds = bufferAheadSeconds
        self.droppedFrames = droppedFrames; self.stalls = stalls; self.lastError = lastError; self.app = app; self.device = device; self.screen = screen
    }
}

public struct PlayerStatsSection: Sendable, Hashable {
    public let title: String
    public let rows: [Row]
    public struct Row: Sendable, Hashable {
        public let label: String
        public let value: String
    }
}

public enum PlayerStats {
    private static let dash = "\u{2013}"

    /// "12.4 Mbps", "850 kbps", or a dash when unknown.
    public static func rate(_ bps: Int?) -> String {
        guard let bps, bps > 0 else { return dash }
        if bps >= 1_000_000 { return String(format: "%.1f Mbps", Double(bps) / 1_000_000) }
        return "\(bps / 1000) kbps"
    }

    /// 1 is mono, 2 stereo, 6 is 5.1, 8 is 7.1.
    public static func channels(_ n: Int) -> String {
        if n == 1 { return "mono" }
        if n == 2 { return "stereo" }
        if n >= 3 { return "\(n - 1).1" }
        return "\(n) ch"
    }

    /// The first characters of a session id: enough to quote in a report, not enough to use.
    public static func shortSession(_ id: String) -> String {
        String(id.filter { $0.isLetter || $0.isNumber }.prefix(8))
    }

    public static func seconds(_ s: Double) -> String { String(format: "%.1f s", s) }

    /// Seconds of video loaded ahead of the playhead, from the loaded ranges (start and end in seconds).
    public static func bufferAhead(ranges: [(start: Double, end: Double)], at t: Double) -> Double {
        for r in ranges where t >= r.start - 0.25 && t <= r.end { return max(0, r.end - t) }
        return 0
    }

    /// A bitrate the player reports (AVFoundation says -1 or 0 when it does not know yet) as bits per second, or nil.
    public static func bitsPerSecond(_ reported: Double?) -> Int? {
        guard let reported, reported.isFinite, reported > 0 else { return nil }
        return Int(reported)
    }

    /// An error as a short phrase with no address in it: the status and the kind, never the player's own text.
    public static func errorPhrase(status: Int?, domainIsNetwork: Bool) -> String {
        if let status, status > 0 { return "The server answered with an error (\(status))" }
        return domainIsNetwork ? "The connection dropped" : "The player reported an error"
    }

    private static func codec(_ c: String) -> String {
        switch c.lowercased() {
        case "hevc", "h265": return "HEVC"
        case "h264", "avc": return "H.264"
        default: return c.uppercased()
        }
    }

    public static func sections(_ f: PlayerStatsFacts, _ live: PlayerStatsLive) -> [PlayerStatsSection] {
        typealias Row = PlayerStatsSection.Row
        let w = live.shownWidth ?? f.videoWidth, h = live.shownHeight ?? f.videoHeight
        let res: String? = (w != nil && h != nil) ? "\(w!)\u{00D7}\(h!)" : nil
        let video = [f.videoCodec.flatMap { $0.isEmpty ? nil : codec($0) }, res].compactMap { $0 }.joined(separator: " \u{00B7} ")
        var audioParts: [String] = []
        if let c = f.audioCodec, !c.isEmpty { audioParts.append(codec(c)) }
        if let l = f.audioLanguage, !l.isEmpty, l.lowercased() != "und" { audioParts.append(l.uppercased()) }
        if let n = f.audioChannels { audioParts.append(channels(n)) }
        if f.atmos { audioParts.append("Atmos") }

        var what: [Row] = [Row(label: "Title", value: f.title)]
        if let v = f.versionLabel { what.append(Row(label: "Version", value: v)) }
        what.append(Row(label: "Container", value: f.container == "other" || f.container.isEmpty ? dash : f.container.uppercased()))
        what.append(Row(label: "Video", value: video.isEmpty ? dash : video))
        if let hdr = f.hdr.flatMap({ $0.isEmpty ? nil : $0.uppercased() }) ?? live.hdr { what.append(Row(label: "HDR", value: hdr)) }
        if let fps = live.frameRate, fps > 0 {
            what.append(Row(label: "Frame rate", value: String(format: fps.truncatingRemainder(dividingBy: 1) < 0.05 ? "%.0f fps" : "%.1f fps", fps)))
        }
        if let k = f.sourceBitrateKbps, k > 0 { what.append(Row(label: "Source bitrate", value: rate(k * 1000))) }
        what.append(Row(label: "Audio", value: audioParts.isEmpty ? dash : audioParts.joined(separator: " \u{00B7} ")))
        what.append(Row(label: "Subtitles", value: f.subtitle.flatMap { $0.isEmpty ? nil : $0 } ?? "Off"))

        let mode: String
        switch f.method {
        case "remux": mode = "Direct stream"
        case "transcode": mode = "Transcode"
        default: mode = "Direct play" + (f.container != "other" && !f.container.isEmpty ? " \u{00B7} \(f.container.uppercased())" : "")
        }
        var how: [Row] = [Row(label: "Mode", value: mode)]
        for (i, r) in f.reasons.enumerated() { how.append(Row(label: i == 0 ? "Why" : "", value: r)) }
        how.append(Row(label: "Source", value: f.sourceLabel.isEmpty ? dash : f.sourceLabel))
        how.append(Row(label: "Session", value: shortSession(f.sessionId)))

        let need = live.levelBps ?? f.sourceBitrateKbps.flatMap { $0 > 0 ? $0 * 1000 : nil }
        let going: [Row] = [
            Row(label: "Network speed", value: rate(live.throughputBps)),
            Row(label: "Stream needs", value: rate(need)),
            Row(label: "Buffer ahead", value: seconds(live.bufferAheadSeconds)),
            Row(label: "Dropped frames", value: live.droppedFrames.map(String.init) ?? dash),
            Row(label: "Stalls", value: String(live.stalls)),
            Row(label: "Last error", value: live.lastError.flatMap { $0.isEmpty ? nil : $0 } ?? "None"),
        ]
        var device: [Row] = [Row(label: "App", value: live.app), Row(label: "Player", value: live.playerName)]
        if !live.device.isEmpty { device.append(Row(label: "Device", value: live.device)) }
        if let s = live.screen { device.append(Row(label: "Screen", value: s)) }
        return [
            PlayerStatsSection(title: "What is playing", rows: what),
            PlayerStatsSection(title: "How it is delivered", rows: how),
            PlayerStatsSection(title: "How it is going", rows: going),
            PlayerStatsSection(title: "Device", rows: device),
        ]
    }

    /// The panel as plain text.
    public static func text(_ sections: [PlayerStatsSection]) -> String {
        sections.map { sec in
            ([sec.title] + sec.rows.map { $0.label.isEmpty ? "  \($0.value)" : "\($0.label): \($0.value)" }).joined(separator: "\n")
        }.joined(separator: "\n\n")
    }
}

/// Where the player's row of option buttons stops fitting. Pure numbers (points) so it can be tested without a screen.
public enum PlayerBarLayout {
    /// The title capsule (two buttons and a title, about 230) plus the option buttons (up to ten at 44) plus the gutters.
    public static let collapseBelow = 720.0

    /// Whether the option buttons fold behind a "more" button. A width of 0 is "not measured yet": show them all.
    public static func collapses(width: Double) -> Bool { width > 0 && width < collapseBelow }
}
