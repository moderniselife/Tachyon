import SwiftUI
import AVFoundation
import TachyonKit
#if canImport(UIKit)
import UIKit
#endif
#if canImport(AppKit)
import AppKit
#endif

/// Reads the numbers "Stats for nerds" shows from an AVPlayer. AVFoundation keeps them for us: the access log (what the
/// player downloaded and how it went), the error log, the loaded ranges and the video track.
@MainActor
enum PlayerStatsReader {
    static func live(_ player: AVPlayer) -> PlayerStatsLive {
        var live = PlayerStatsLive(playerName: "AVPlayer (system decoders)", app: appText, device: deviceText, screen: screenText)
        guard let item = player.currentItem else { return live }
        let events = item.accessLog()?.events ?? []
        if let last = events.last {
            live.throughputBps = PlayerStats.bitsPerSecond(last.observedBitrate)
            live.levelBps = PlayerStats.bitsPerSecond(last.indicatedBitrate)
        }
        live.stalls = events.reduce(0) { $0 + max(0, $1.numberOfStalls) }
        live.droppedFrames = events.reduce(0) { $0 + max(0, $1.numberOfDroppedVideoFrames) }
        if let e = item.errorLog()?.events.last {
            live.lastError = PlayerStats.errorPhrase(status: e.errorStatusCode, domainIsNetwork: e.errorDomain == NSURLErrorDomain)
        } else if item.error != nil || player.error != nil {
            live.lastError = PlayerStats.errorPhrase(status: nil, domainIsNetwork: false)
        }
        let size = item.presentationSize
        if size.width > 0 { live.shownWidth = Int(size.width); live.shownHeight = Int(size.height) }
        if let track = item.tracks.compactMap({ $0.assetTrack }).first(where: { $0.mediaType == .video }) {
            if track.nominalFrameRate > 0 { live.frameRate = Double(track.nominalFrameRate) }
            if track.hasMediaCharacteristic(.containsHDRVideo) { live.hdr = "HDR" }
        }
        let now = item.currentTime().seconds
        let ranges = item.loadedTimeRanges.map { $0.timeRangeValue }.map { (start: $0.start.seconds, end: $0.end.seconds) }
        if now.isFinite { live.bufferAheadSeconds = PlayerStats.bufferAhead(ranges: ranges, at: now) }
        return live
    }

    private static var appText: String {
        let info = Bundle.main.infoDictionary
        let v = "\(info?["CFBundleShortVersionString"] as? String ?? "?") (\(info?["CFBundleVersion"] as? String ?? "?"))"
        #if os(tvOS)
        return "Apple TV \(v)"
        #elseif os(macOS)
        return "Mac \(v)"
        #else
        return (UIDevice.current.userInterfaceIdiom == .pad ? "iPad " : "iPhone ") + v
        #endif
    }

    /// The model identifier (iPhone16,2), not the name the owner gave the device.
    private static var deviceText: String {
        #if os(macOS)
        var size = 0
        sysctlbyname("hw.model", nil, &size, nil, 0)
        var buf = [CChar](repeating: 0, count: max(size, 1))
        sysctlbyname("hw.model", &buf, &size, nil, 0)
        return String(cString: buf)
        #else
        var info = utsname()
        uname(&info)
        let machine = withUnsafePointer(to: &info.machine) { $0.withMemoryRebound(to: CChar.self, capacity: 1) { String(cString: $0) } }
        return "\(machine) \u{00B7} \(ProcessInfo.processInfo.operatingSystemVersionString)"
        #endif
    }

    private static var screenText: String? {
        #if os(macOS)
        guard let s = NSScreen.main else { return nil }
        return "\(Int(s.frame.width * s.backingScaleFactor))\u{00D7}\(Int(s.frame.height * s.backingScaleFactor))"
        #else
        let b = UIScreen.main.nativeBounds
        return "\(Int(max(b.width, b.height)))\u{00D7}\(Int(min(b.width, b.height)))"
        #endif
    }
}

/// "Stats for nerds": hidden until asked for, refreshed every second. It never takes focus or touches: on the Apple TV
/// the remote keeps driving the system player under it.
struct PlayerStatsPanel: View {
    let controller: PlaybackController
    /// Shown on the iPhone, iPad and Mac, where there are buttons to press; nil on the Apple TV.
    var onClose: (() -> Void)?

    #if os(tvOS)
    private let size: CGFloat = 24
    #else
    private let size: CGFloat = 12
    #endif

    private var subtitleName: String? {
        if let i = controller.selectedExternal, controller.externalSubtitles.indices.contains(i) { return controller.externalSubtitles[i].displayName }
        if let s = controller.selectedSubtitle { return controller.subtitleOptions.first { $0.id == s }?.name }
        return nil
    }

    private func current() -> [PlayerStatsSection] {
        guard let session = controller.session else { return [] }
        let title = [controller.title, controller.subtitle].filter { !$0.isEmpty }.joined(separator: " ")
        let facts = PlayerStatsFacts(session: session, title: title, subtitle: subtitleName)
        return PlayerStats.sections(facts, PlayerStatsReader.live(controller.player))
    }

    /// The sections: one column, or on the Apple TV two side by side so they fit a 1080p screen.
    @ViewBuilder private func columns(_ sections: [PlayerStatsSection]) -> some View {
        #if os(tvOS)
        HStack(alignment: .top, spacing: 40) {
            VStack(alignment: .leading, spacing: 8) { ForEach(Array(sections.prefix(2)), id: \.title) { section($0) } }
            VStack(alignment: .leading, spacing: 8) { ForEach(Array(sections.dropFirst(2)), id: \.title) { section($0) } }
        }
        #else
        VStack(alignment: .leading, spacing: 8) { ForEach(sections, id: \.title) { section($0) } }
        #endif
    }

    private func section(_ sec: PlayerStatsSection) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(sec.title).font(.system(size: size, weight: .semibold)).foregroundStyle(Palette.accentDefault)
            ForEach(Array(sec.rows.enumerated()), id: \.offset) { _, row in
                HStack(alignment: .top, spacing: 10) {
                    Text(row.label).foregroundStyle(Palette.ink2).frame(width: size * 8.5, alignment: .leading)
                    Text(row.value).foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }
                .font(.system(size: size).monospacedDigit())
            }
        }
    }

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { _ in
            let sections = current()
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Stats for nerds").font(.system(size: size + 2, weight: .semibold))
                    Spacer(minLength: 12)
                    #if !os(tvOS)
                    Button("Copy") { copy(PlayerStats.text(sections)) }.buttonStyle(.bordered)
                    if let onClose { Button("Close", action: onClose).buttonStyle(.bordered) }
                    #endif
                }
                // The title and buttons stay put; the numbers scroll when they are taller than the room the panel is given.
                ViewThatFits(in: .vertical) {
                    columns(sections)
                    ScrollView(.vertical, showsIndicators: true) { columns(sections) }
                }
            }
            .padding(size * 1.2)
            .background(.black.opacity(0.78), in: RoundedRectangle(cornerRadius: size * 1.6))
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Stats for nerds")
        }
    }

    #if !os(tvOS)
    private func copy(_ text: String) {
        #if os(macOS)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #else
        UIPasteboard.general.string = text
        #endif
    }
    #endif
}
