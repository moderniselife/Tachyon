import Foundation
#if canImport(Darwin)
import Darwin
#endif

// MARK: - On-device diagnostics
//
// A small log the app keeps on the device so that when iOS closes it (or restarts the whole phone
// UI) while a video plays, there is something to read afterwards: memory, thermal state, what was
// playing and how, every ~15 s during playback. It holds no titles, no names, no server addresses
// and no tokens. The file is capped; the oldest lines go first.

/// Numbers about this process and device, read cheaply (no per-frame work).
public enum DeviceStats {
    /// The app's physical footprint in bytes: the number iOS compares against its memory limit.
    public static func footprintBytes() -> UInt64? {
        #if canImport(Darwin)
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let kr = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        return kr == KERN_SUCCESS ? UInt64(info.phys_footprint) : nil
        #else
        return nil
        #endif
    }

    public static func footprintMB() -> Int? {
        footprintBytes().map { Int($0 / 1_048_576) }
    }

    public static func thermalName(_ s: ProcessInfo.ThermalState) -> String {
        switch s {
        case .nominal: "nominal"
        case .fair: "fair"
        case .serious: "serious"
        case .critical: "critical"
        @unknown default: "unknown"
        }
    }
}

/// What one playback sample says about the stream (filled in by the player).
public struct DiagnosticsSample: Sendable, Equatable {
    public var footprintMB: Int?
    public var pressure: String
    public var thermal: String
    public var lowPower: Bool
    public var width: Int?
    public var height: Int?
    public var codec: String?
    public var hdr: String
    public var mode: String
    public var bitrateKbps: Int?
    public var controlsShown: Bool
    public var subtitlesOn: Bool
    public var pipActive: Bool
    public var playing: Bool
    public var episodeCount: Int

    public init(footprintMB: Int?, pressure: String, thermal: String, lowPower: Bool, width: Int?, height: Int?,
                codec: String?, hdr: String, mode: String, bitrateKbps: Int?, controlsShown: Bool,
                subtitlesOn: Bool, pipActive: Bool, playing: Bool, episodeCount: Int) {
        self.footprintMB = footprintMB; self.pressure = pressure; self.thermal = thermal; self.lowPower = lowPower
        self.width = width; self.height = height; self.codec = codec; self.hdr = hdr; self.mode = mode
        self.bitrateKbps = bitrateKbps; self.controlsShown = controlsShown; self.subtitlesOn = subtitlesOn
        self.pipActive = pipActive; self.playing = playing; self.episodeCount = episodeCount
    }

    /// One compact line, e.g. `sample mem=812MB pressure=normal thermal=nominal ...`.
    public var line: String {
        func yn(_ b: Bool) -> String { b ? "on" : "off" }
        let res = (width ?? 0) > 0 && (height ?? 0) > 0 ? "\(width!)x\(height!)" : "?"
        return "sample mem=\(footprintMB.map { "\($0)MB" } ?? "?") pressure=\(pressure) thermal=\(thermal) lowpower=\(yn(lowPower))"
            + " video=\(res) codec=\(codec ?? "?") hdr=\(hdr) mode=\(mode.isEmpty ? "?" : mode.replacingOccurrences(of: " ", with: "_"))"
            + " bitrate=\(bitrateKbps.map { "\($0)kbps" } ?? "?") controls=\(yn(controlsShown)) subs=\(yn(subtitlesOn))"
            + " pip=\(yn(pipActive)) playing=\(yn(playing)) episodes=\(episodeCount)"
    }
}

public final class DiagnosticsLog: @unchecked Sendable {
    public static let shared = DiagnosticsLog(directory: DiagnosticsLog.defaultDirectory)

    public static var defaultDirectory: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("Diagnostics", isDirectory: true)
    }

    public let directory: URL
    public let capBytes: Int
    private let defaults: UserDefaults
    private let lock = NSLock()
    private var pending: [String] = []
    private let stamp = ISO8601DateFormatter()

    public var fileURL: URL { directory.appendingPathComponent("diagnostics.log") }

    public init(directory: URL, capBytes: Int = 200_000, defaults: UserDefaults = .standard) {
        self.directory = directory
        self.capBytes = capBytes
        self.defaults = defaults
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }

    // MARK: Writing

    /// Adds a time-stamped line. Kept in memory until `flush()` (every sample, on going to the
    /// background and on a memory warning), so recording an event costs nothing.
    public func record(_ line: String, at date: Date = Date()) {
        lock.lock(); defer { lock.unlock() }
        pending.append("\(stamp.string(from: date)) \(line)")
        if pending.count > 400 { pending.removeFirst(pending.count - 400) }
    }

    /// Writes the waiting lines and trims the file to its cap (oldest lines first).
    public func flush() {
        lock.lock(); defer { lock.unlock() }
        guard !pending.isEmpty else { return }
        let text = pending.joined(separator: "\n") + "\n"
        pending.removeAll()
        let url = fileURL
        if let h = try? FileHandle(forWritingTo: url) {
            defer { try? h.close() }
            _ = try? h.seekToEnd()
            try? h.write(contentsOf: Data(text.utf8))
        } else {
            try? Data(text.utf8).write(to: url, options: .atomic)
        }
        trimLocked()
    }

    private func trimLocked() {
        let url = fileURL
        let size = (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int) ?? 0
        guard size > capBytes, let data = try? Data(contentsOf: url) else { return }
        // keep the newest three quarters of the cap, starting at a line boundary
        var tail = data.suffix(capBytes * 3 / 4)
        if let nl = tail.firstIndex(of: 10) { tail = tail[tail.index(after: nl)...] }
        try? Data(tail).write(to: url, options: .atomic)
    }

    // MARK: Reading

    /// Everything written plus what is still waiting, as text.
    public func text() -> String {
        lock.lock(); defer { lock.unlock() }
        let written = (try? String(contentsOf: fileURL, encoding: .utf8)) ?? ""
        return written + pending.map { $0 + "\n" }.joined()
    }

    public func lines() -> [String] {
        text().split(separator: "\n", omittingEmptySubsequences: true).map(String.init)
    }

    // MARK: Unclean exits

    private enum Key {
        static let state = "diag.state"
        static let mb = "diag.lastMB"
        static let at = "diag.lastAt"
        static let playing = "diag.playing"
    }

    /// "active" while the app is in front, "background" once it has left it.
    public func markState(_ state: String) {
        defaults.set(state, forKey: Key.state)
    }

    public func noteSample(footprintMB: Int?, playing: Bool, at date: Date = Date()) {
        if let footprintMB { defaults.set(footprintMB, forKey: Key.mb) }
        defaults.set(date.timeIntervalSince1970, forKey: Key.at)
        defaults.set(playing, forKey: Key.playing)
    }

    public func notePlaybackEnded() {
        defaults.set(false, forKey: Key.playing)
    }

    /// The line to log at launch about how the last run ended; nil on the very first run.
    public static func launchLine(previousState: String?, wasPlaying: Bool, lastMB: Int?, lastSampleAgo: TimeInterval?) -> String {
        let mb = lastMB.map { "\($0) MB" } ?? "unknown"
        let ago = lastSampleAgo.map { " (\(Int($0 / 60)) min before this launch)" } ?? ""
        switch previousState {
        case nil:
            return "launch first run with diagnostics"
        case "active":
            return "launch previous run ended without a clean exit: it was in the foreground\(wasPlaying ? " and playing" : ""); memory at last sample \(mb)\(ago)"
        default:
            return "launch previous run ended in the background (closed by the system or the user); memory at last sample \(mb)\(ago)"
        }
    }

    /// Logs how the last run ended; call once per launch before marking the new state.
    public func logLaunch(now: Date = Date()) {
        let at = defaults.object(forKey: Key.at) as? Double
        let line = Self.launchLine(
            previousState: defaults.string(forKey: Key.state),
            wasPlaying: defaults.bool(forKey: Key.playing),
            lastMB: defaults.object(forKey: Key.mb) as? Int,
            lastSampleAgo: at.map { now.timeIntervalSince1970 - $0 }
        )
        record(line, at: now)
        flush()
    }

    // MARK: MetricKit payloads (the system's own reports, kept as JSON)

    /// Keeps the newest `keep` payloads of a kind (`metrics`, `diagnostics`), each at most 400 KB.
    public func saveMetricKit(kind: String, json: Data, keep: Int, at date: Date = Date()) {
        lock.lock(); defer { lock.unlock() }
        guard json.count <= 400_000 else { return }
        let name = "metrickit-\(kind)-\(Int(date.timeIntervalSince1970)).json"
        try? json.write(to: directory.appendingPathComponent(name), options: .atomic)
        let old = metricKitFilesLocked(kind: kind)
        for f in old.dropLast(keep) { try? FileManager.default.removeItem(at: f) }
    }

    private func metricKitFilesLocked(kind: String) -> [URL] {
        let all = (try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)) ?? []
        return all.filter { $0.lastPathComponent.hasPrefix("metrickit-\(kind)-") }
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
    }

    public func metricKitFiles() -> [URL] {
        lock.lock(); defer { lock.unlock() }
        return metricKitFilesLocked(kind: "metrics") + metricKitFilesLocked(kind: "diagnostics")
    }

    // MARK: Getting it out

    /// A short block for a problem report: the last launch verdict, MetricKit summary and the newest
    /// lines, trimmed to `limit` characters.
    public func reportSummary(limit: Int) -> String {
        guard limit > 80 else { return "" }
        let all = lines()
        var head: [String] = []
        if let l = all.last(where: { $0.contains(" launch ") }) { head.append(l) }
        if let m = all.last(where: { $0.contains(" metrickit ") }) { head.append(m) }
        var out = head
        var used = head.reduce(0) { $0 + $1.count + 1 }
        var tail: [String] = []
        for l in all.reversed() where !head.contains(l) {
            if used + l.count + 1 > limit { break }
            tail.append(l); used += l.count + 1
        }
        out += tail.reversed()
        return out.joined(separator: "\n")
    }

    /// `message` with the diagnostics block added, never longer than `limit` characters in all.
    public func attaching(to message: String?, limit: Int = 2000) -> String? {
        let base = (message ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let header = "\n\n--- device diagnostics ---\n"
        let room = limit - base.count - header.count
        let block = String(reportSummary(limit: room).prefix(max(room, 0)))
        if block.isEmpty { return message }
        return base + header + block
    }

    /// Writes one text file: device, the log, then the saved MetricKit payloads. For the share sheet.
    public func exportFile(app: String, system: String, device: String) throws -> URL {
        flush()
        var s = "Tachyon diagnostics\napp: \(app)\nsystem: \(system)\ndevice: \(device)\nexported: \(stamp.string(from: Date()))\n\n== log ==\n"
        s += text()
        for f in metricKitFiles() {
            s += "\n== \(f.lastPathComponent) ==\n"
            s += (try? String(contentsOf: f, encoding: .utf8)) ?? "(unreadable)"
            s += "\n"
        }
        let out = FileManager.default.temporaryDirectory.appendingPathComponent("Tachyon-diagnostics.txt")
        try Data(s.utf8).write(to: out, options: .atomic)
        return out
    }
}
