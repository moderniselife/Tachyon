import Foundation
import os
import TachyonKit
#if canImport(UIKit)
import UIKit
#endif
#if canImport(AppKit)
import AppKit
#endif
#if os(iOS) || os(macOS)
import MetricKit
#endif

/// What the player says about the stream for one diagnostics sample.
struct PlaybackSnapshot {
    var width: Int?
    var height: Int?
    var codec: String?
    var hdr: String
    var mode: String
    var bitrateKbps: Int?
    var subtitlesOn: Bool
    var playing: Bool
}

/// While a video plays, notes a compact line every 15 seconds (memory, thermal state, what is
/// playing and how) in the on-device diagnostics file, and marks the player's big moments with
/// signposts (they show in Instruments) and log lines. No titles, no names, no addresses.
/// No per-frame work: one timer task, and events cost a string append.
@MainActor
final class PlaybackDiagnostics {
    static let shared = PlaybackDiagnostics()

    private let log = DiagnosticsLog.shared
    private let signposter = OSSignposter(subsystem: Bundle.main.bundleIdentifier ?? "Tachyon", category: "player")
    private var task: Task<Void, Never>?
    private var owner: ObjectIdentifier?
    private var provider: (() -> PlaybackSnapshot?)?
    private var pressureSource: DispatchSourceMemoryPressure?
    private var started = false

    /// Set by the player screen.
    var controlsShown = false
    var pipActive = false
    /// Episodes (or films) started since the app opened.
    private(set) var episodeCount = 0
    private nonisolated(unsafe) static var pressure = "normal"

    // MARK: App-wide setup (once, at launch)

    func start() {
        guard !started else { return }
        started = true
        log.logLaunch()
        #if canImport(UIKit) && !os(watchOS)
        let inFront = UIApplication.shared.applicationState != .background
        #else
        let inFront = true
        #endif
        log.markState(inFront ? "active" : "background")
        observeLifecycle()
        watchMemoryPressure()
        #if os(iOS) || os(macOS)
        MetricsReceiver.shared.subscribe()
        #endif
    }

    private func observeLifecycle() {
        let nc = NotificationCenter.default
        #if canImport(UIKit) && !os(watchOS)
        nc.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.log.markState("background")
                self?.event("app-background")
                self?.log.flush()
            }
        }
        nc.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.log.markState("active") }
        }
        nc.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.event("memory-warning mem=\(DeviceStats.footprintMB().map { "\($0)MB" } ?? "?")")
                self?.log.flush()
            }
        }
        #elseif canImport(AppKit)
        nc.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.log.markState("background"); self?.log.flush() }
        }
        nc.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.log.markState("active") }
        }
        #endif
    }

    /// The system's own memory-pressure word, kept for the samples and logged when it changes.
    private func watchMemoryPressure() {
        let src = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical, .normal], queue: .main)
        src.setEventHandler { [weak self] in
            guard let self, let src = self.pressureSource else { return }
            let e = src.data
            let level = e.contains(.critical) ? "critical" : e.contains(.warning) ? "warning" : "normal"
            Self.pressure = level
            MainActor.assumeIsolated {
                self.event("memory-pressure level=\(level) mem=\(DeviceStats.footprintMB().map { "\($0)MB" } ?? "?")")
                self.log.flush()
            }
        }
        src.resume()
        pressureSource = src
    }

    // MARK: Events

    /// A named moment: a signpost and a line in the file (written with the next sample, on
    /// background or on a memory warning).
    func event(_ name: String) {
        signposter.emitEvent("player", "\(name, privacy: .public)")
        log.record("event \(name)")
    }

    func episodeBegan() {
        episodeCount += 1
        event("episode-begin n=\(episodeCount)")
    }

    func controls(_ shown: Bool) {
        guard shown != controlsShown else { return }
        controlsShown = shown
        event(shown ? "controls-show" : "controls-hide")
    }

    func pip(_ name: String) {
        event(name)
    }

    // MARK: Sampling

    /// Starts the 15-second samples for this player (a second player takes over from the first).
    func startSampling(owner o: AnyObject, provider p: @escaping () -> PlaybackSnapshot?) {
        owner = ObjectIdentifier(o)
        provider = p
        guard task == nil else { return }
        record()
        task = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 15_000_000_000)
                if Task.isCancelled { break }
                self?.record()
            }
        }
    }

    func stopSampling(owner o: AnyObject) {
        guard owner == ObjectIdentifier(o) else { return }
        task?.cancel()
        task = nil
        owner = nil
        provider = nil
        controlsShown = false
        pipActive = false
        event("player-stop")
        log.notePlaybackEnded()
        log.flush()
    }

    private func record() {
        guard let snap = provider?() else { return }
        let mb = DeviceStats.footprintMB()
        let s = DiagnosticsSample(
            footprintMB: mb, pressure: Self.pressure,
            thermal: DeviceStats.thermalName(ProcessInfo.processInfo.thermalState),
            lowPower: ProcessInfo.processInfo.isLowPowerModeEnabled,
            width: snap.width, height: snap.height, codec: snap.codec, hdr: snap.hdr, mode: snap.mode,
            bitrateKbps: snap.bitrateKbps, controlsShown: controlsShown, subtitlesOn: snap.subtitlesOn,
            pipActive: pipActive, playing: snap.playing, episodeCount: episodeCount
        )
        log.record(s.line)
        log.noteSample(footprintMB: mb, playing: true)
        log.flush()
    }

    // MARK: Getting it out

    static func exportFile() throws -> URL {
        let info = Bundle.main.infoDictionary
        let app = "\(info?["CFBundleShortVersionString"] as? String ?? "?") (\(info?["CFBundleVersion"] as? String ?? "?"))"
        #if canImport(UIKit) && !os(watchOS)
        let device = UIDevice.current.model
        #else
        let device = "Mac"
        #endif
        return try DiagnosticsLog.shared.exportFile(app: app, system: ProcessInfo.processInfo.operatingSystemVersionString, device: device)
    }
}

#if os(iOS) || os(macOS)
/// The system's own reports (crashes, hangs, memory and CPU exceptions, app exit counts), delivered
/// the next time the app runs. Kept as JSON next to the log and summarised in one line.
final class MetricsReceiver: NSObject, MXMetricManagerSubscriber {
    static let shared = MetricsReceiver()
    private var subscribed = false

    func subscribe() {
        guard !subscribed else { return }
        subscribed = true
        MXMetricManager.shared.add(self)
    }

    func didReceive(_ payloads: [MXMetricPayload]) {
        let log = DiagnosticsLog.shared
        for p in payloads {
            log.saveMetricKit(kind: "metrics", json: p.jsonRepresentation(), keep: 1)
            var parts = ["metrickit metrics"]
            if let peak = p.memoryMetrics?.peakMemoryUsage {
                parts.append("peakMemory=\(Int(peak.converted(to: .megabytes).value))MB")
            }
            if let exits = p.applicationExitMetrics {
                parts.append("fgMemoryLimitExits=\(exits.foregroundExitData.cumulativeMemoryResourceLimitExitCount)")
                parts.append("fgAbnormalExits=\(exits.foregroundExitData.cumulativeAbnormalExitCount)")
                parts.append("bgMemoryPressureExits=\(exits.backgroundExitData.cumulativeMemoryPressureExitCount)")
                parts.append("bgMemoryLimitExits=\(exits.backgroundExitData.cumulativeMemoryResourceLimitExitCount)")
            }
            log.record(parts.joined(separator: " "))
        }
        log.flush()
    }

    func didReceive(_ payloads: [MXDiagnosticPayload]) {
        let log = DiagnosticsLog.shared
        for p in payloads {
            log.saveMetricKit(kind: "diagnostics", json: p.jsonRepresentation(), keep: 3)
            let crashes = p.crashDiagnostics ?? []
            var parts = ["metrickit diagnostics crashes=\(crashes.count) hangs=\(p.hangDiagnostics?.count ?? 0) cpuExceptions=\(p.cpuExceptionDiagnostics?.count ?? 0) diskWriteExceptions=\(p.diskWriteExceptionDiagnostics?.count ?? 0)"]
            for c in crashes.prefix(3) {
                parts.append("crash(type=\(c.exceptionType.map { "\($0)" } ?? "?") signal=\(c.signal.map { "\($0)" } ?? "?") reason=\(c.terminationReason ?? "?"))")
            }
            log.record(parts.joined(separator: " "))
        }
        log.flush()
    }
}
#endif

#if !os(tvOS) && !os(watchOS)
import CoreTransferable
import UniformTypeIdentifiers

/// The diagnostics file for the share sheet; built when the person actually shares.
struct DiagnosticsReport: Transferable {
    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(exportedContentType: .plainText) { _ in
            SentTransferredFile(try await MainActor.run { try PlaybackDiagnostics.exportFile() })
        }
    }
}
#endif
