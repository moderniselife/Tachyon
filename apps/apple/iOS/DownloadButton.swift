import SwiftUI
import TachyonKit

/// "Download" on a movie or episode: pick a quality (with the size it will take), then the file is made
/// by the server and copied to the device. Once there it offers Play and Remove.
struct DownloadButton: View {
    @Environment(AppModel.self) private var app
    @Environment(OfflineManager.self) private var offline
    let titleId: String
    var durationMs: Int?
    /// Size of the source file, for the "Original" estimate.
    var sourceBytes: Int?
    /// A version other than the server's default.
    var fileId: String?
    /// Icon only (episode rows).
    var compact = false
    @State private var picking = false

    private var item: OfflineItem? { offline.item(forTitle: titleId) }

    var body: some View {
        if let item, item.phase != .failed {
            Menu {
                if item.isPlayable {
                    Button { app.playOffline(item) } label: { Label("Play download", systemImage: "play.fill") }
                }
                Button(role: .destructive) { offline.delete(item) } label: {
                    Label(item.phase == .ready ? "Remove download" : "Cancel download", systemImage: "trash")
                }
            } label: {
                stateLabel(item)
            }
            .modifier(DownloadButtonStyle(compact: compact))
            .accessibilityLabel(accessibility(item))
        } else {
            Button { picking = true } label: {
                if compact {
                    Image(systemName: "arrow.down.circle").font(.system(size: 22)).frame(width: 40, height: 40)
                } else {
                    Label("Download", systemImage: "arrow.down.circle")
                }
            }
            .modifier(DownloadButtonStyle(compact: compact))
            .accessibilityLabel("Download")
            .confirmationDialog("Download", isPresented: $picking, titleVisibility: .visible) {
                ForEach(DownloadQuality.allCases) { q in
                    Button(optionText(q)) {
                        Task { await offline.download(titleId: titleId, quality: q, fileId: fileId) }
                    }
                }
            } message: {
                Text(offline.wifiOnly
                     ? "Downloads over Wi-Fi only. Original keeps the file as it is when this device can play it, otherwise High is used."
                     : "Downloads may use mobile data. Original keeps the file as it is when this device can play it, otherwise High is used.")
            }
        }
    }

    private func optionText(_ q: DownloadQuality) -> String {
        let size = OfflineLogic.sizeText(OfflineLogic.estimateBytes(q, durationMs: durationMs, sourceBytes: sourceBytes))
        return size.isEmpty ? "\(q.label) \u{00B7} \(q.detail)" : "\(q.label) \u{00B7} ~\(size) \u{00B7} \(q.detail)"
    }

    @ViewBuilder
    private func stateLabel(_ item: OfflineItem) -> some View {
        switch item.phase {
        case .ready:
            if compact {
                Image(systemName: "checkmark.circle.fill").font(.system(size: 22)).frame(width: 40, height: 40)
            } else {
                Label("Downloaded", systemImage: "checkmark.circle.fill")
            }
        default:
            let value = offline.fraction(item)
            if compact {
                ProgressView(value: value).progressViewStyle(.circular).frame(width: 40, height: 40)
            } else {
                Label("Downloading \(Int((value * 100).rounded()))%", systemImage: "arrow.down.circle.dotted")
            }
        }
    }

    private func accessibility(_ item: OfflineItem) -> String {
        item.phase == .ready ? "Downloaded" : "Downloading, \(Int((offline.fraction(item) * 100).rounded())) percent"
    }
}

private struct DownloadButtonStyle: ViewModifier {
    let compact: Bool

    func body(content: Content) -> some View {
        if compact {
            content.buttonStyle(.plain).foregroundStyle(Palette.soft)
        } else {
            content.buttonStyle(SecondaryButtonStyle())
        }
    }
}
