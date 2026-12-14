import SwiftUI
import TachyonKit

/// What is on this device: finished downloads, ones being made or copied, and failures.
/// This is also the only screen with no server.
struct DownloadsView: View {
    @Environment(AppModel.self) private var app
    @Environment(OfflineManager.self) private var offline
    @State private var pendingDelete: OfflineItem?
    @State private var tab = 0

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                Text("Downloads")
                    .display(Metrics.pick(28, pad: 34, tv: 56), weight: 600, scaled: true)
                    .foregroundStyle(Palette.text)
                    .accessibilityAddTraits(.isHeader)
                if !app.offlineOnly, app.requestsStatus?.enabled == true {
                    TextTabs(options: [(0, "On this device"), (1, "Requests")], selection: $tab)
                }
                if app.offlineOnly { offlineBanner }
                if tab == 1 {
                    RequestedList()
                } else if offline.items.isEmpty {
                    empty
                } else {
                    storageBar
                    Text(summary).bodyText(13, style: .footnote).foregroundStyle(Palette.muted)
                    LazyVStack(spacing: 0) {
                        ForEach(offline.items) { item in row(item) }
                    }
                }
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 12)
        }
        .ambientPage()
        .refreshable {
            await offline.refresh()
            await offline.syncProgress()
        }
        .confirmationDialog(
            "Remove this download?",
            isPresented: Binding(get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }),
            titleVisibility: .visible,
            presenting: pendingDelete
        ) { item in
            Button("Remove", role: .destructive) { offline.delete(item) }
        } message: { item in
            Text("\(item.title) is deleted from this device.")
        }
        .alert("Downloads", isPresented: Binding(get: { offline.message != nil }, set: { if !$0 { offline.clearMessage() } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(offline.message ?? "")
        }
    }

    private var summary: String {
        let ready = offline.items.filter { $0.phase == .ready }.count
        let size = OfflineLogic.sizeText(offline.totalBytes)
        return ["\(ready) on this device", size].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
    }

    private var offlineBanner: some View {
        HStack(spacing: 12) {
            Image(systemName: "wifi.slash").foregroundStyle(Palette.muted)
            Text("You are offline. Your downloads still play.")
                .bodyText(14, style: .subheadline)
                .foregroundStyle(Palette.soft)
            Spacer(minLength: 8)
            Button("Try again") { Task { await app.leaveOfflineMode() } }
                .buttonStyle(SecondaryButtonStyle())
        }
        .padding(12)
        .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
        .accessibilityElement(children: .combine)
    }

    private var empty: some View {
        VStack(spacing: 10) {
            Image(systemName: "arrow.down.circle").font(.system(size: 34)).foregroundStyle(Palette.muted)
            Text("Nothing downloaded yet").bodyText(17, weight: 600, style: .headline).foregroundStyle(Palette.text)
            Text("Open a movie or an episode and tap Download to watch it without a connection.")
                .bodyText(14, style: .subheadline)
                .foregroundStyle(Palette.muted)
                .multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 48)
    }

    private func row(_ item: OfflineItem) -> some View {
        HStack(spacing: 8) {
            Button {
                if item.isPlayable { app.playOffline(item) }
            } label: {
                HStack(spacing: 12) {
                    Image(systemName: icon(item))
                        .font(.system(size: 22))
                        .foregroundStyle(item.phase == .failed ? Color(hex: "#F87171") : app.accentColor)
                        .frame(width: 36)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(item.title)
                            .bodyText(16, weight: 600, style: .headline)
                            .foregroundStyle(Palette.text)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                        if let sub = item.subtitle, !sub.isEmpty {
                            Text(sub).bodyText(13, style: .footnote).foregroundStyle(Palette.soft).lineLimit(1)
                        }
                        Text(statusLine(item))
                            .bodyText(12, style: .caption1)
                            .foregroundStyle(item.phase == .failed ? Color(hex: "#F87171") : Palette.muted)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                        if item.phase == .preparing || item.phase == .downloading {
                            ProgressBar(value: offline.fraction(item))
                                .frame(height: 4)
                                .clipShape(Capsule())
                        }
                    }
                    Spacer(minLength: 4)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(!item.isPlayable)
            .accessibilityLabel("\(item.title). \(statusLine(item))")
            .accessibilityHint(item.isPlayable ? "Plays this download" : "")

            Menu {
                if item.phase == .failed {
                    Button { Task { await offline.retry(item) } } label: { Label("Try again", systemImage: "arrow.clockwise") }
                }
                Button(role: .destructive) { pendingDelete = item } label: {
                    Label(item.phase == .ready ? "Remove download" : "Cancel download", systemImage: "trash")
                }
            } label: {
                Image(systemName: "ellipsis")
                    .foregroundStyle(Palette.soft)
                    .frame(width: 44, height: 44)
            }
            .accessibilityLabel("More for \(item.title)")
        }
        .padding(.vertical, 8)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.hairline).frame(height: 0.5) }
    }

    /// How much of the device Tachyon's downloads take, next to what's left (docs/design.md).
    private var storageBar: some View {
        let free = (try? URL(fileURLWithPath: NSHomeDirectory()).resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]).volumeAvailableCapacityForImportantUsage) ?? 0
        let total = (try? URL(fileURLWithPath: NSHomeDirectory()).resourceValues(forKeys: [.volumeTotalCapacityKey]).volumeTotalCapacity).map(Int64.init) ?? 0
        let ours = offline.totalBytes
        let other = max(0, total - free - ours)
        let frac = { (b: Int64) -> CGFloat in total > 0 ? CGFloat(Double(b) / Double(total)) : 0 }
        return VStack(alignment: .leading, spacing: 8) {
            GeometryReader { g in
                HStack(spacing: 0) {
                    Rectangle().fill(app.accentColor).frame(width: g.size.width * frac(ours))
                    Rectangle().fill(Color.white.opacity(0.28)).frame(width: g.size.width * frac(other))
                    Spacer(minLength: 0)
                }
            }
            .frame(height: 6)
            .background(Color.white.opacity(0.1))
            .clipShape(Capsule())
            HStack {
                Text("\(OfflineLogic.sizeText(ours)) Tachyon").bodyText(12.5, weight: 500, style: .caption1).foregroundStyle(Palette.ink)
                Spacer()
                Text("\(OfflineLogic.sizeText(free)) free").bodyText(12.5, style: .caption1).foregroundStyle(Palette.ink2)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Storage: \(OfflineLogic.sizeText(ours)) used by Tachyon, \(OfflineLogic.sizeText(free)) free")
    }

    private func statusLine(_ item: OfflineItem) -> String {
        var line = offline.status(item)
        if item.phase == .ready {
            if item.watched, item.positionMs == 0 {
                line += " \u{00B7} Watched"
            } else if let left = Format.left(positionMs: item.positionMs, durationMs: item.durationMs) {
                line += " \u{00B7} \(left)"
            }
        }
        return line
    }

    private func icon(_ item: OfflineItem) -> String {
        switch item.phase {
        case .ready: return "play.circle.fill"
        case .failed: return "exclamationmark.triangle"
        case .preparing: return "gearshape.2"
        case .downloading: return "arrow.down.circle"
        }
    }
}

/// Settings: the Wi-Fi only switch and how much space downloads use.
struct DownloadSettingsRows: View {
    @Environment(OfflineManager.self) private var offline

    var body: some View {
        Toggle(isOn: Binding(get: { offline.wifiOnly }, set: { offline.setWifiOnly($0) })) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Download on Wi-Fi only")
                Text("Keeps downloads off mobile data.").foregroundStyle(Palette.muted)
            }
        }
        .bodyText(14, style: .subheadline)
        if offline.hasItems {
            HStack {
                Text("On this device").foregroundStyle(Palette.muted)
                Spacer(minLength: 12)
                Text(OfflineLogic.sizeText(offline.totalBytes)).foregroundStyle(Palette.text)
            }
            .bodyText(14, style: .subheadline)
            .accessibilityElement(children: .combine)
        }
    }
}
