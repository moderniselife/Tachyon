import SwiftUI
import TachyonKit

/// "Find subtitles...": search the subtitle providers for the title in one language and download a result into the player.
struct FindSubtitlesView: View {
    let controller: PlaybackController
    let onClose: () -> Void
    @Environment(\.accent) private var accent

    @State private var language = ""
    @State private var hits: [SubtitleHit] = []
    @State private var searching = true
    @State private var error: String?
    @State private var pending: Int?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 24)) {
                HStack {
                    Text("Find subtitles")
                        .display(Metrics.pick(22, tv: 44), weight: 700)
                        .foregroundStyle(Palette.text)
                        .accessibilityAddTraits(.isHeader)
                    Spacer()
                    Button("Close") { onClose() }
                        .buttonStyle(SecondaryButtonStyle())
                }

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Metrics.pick(8, tv: 16)) {
                        ForEach(SubtitleLogic.options(including: language), id: \.code) { l in
                            Button { language = l.code } label: { Chip(label: l.name, selected: l.code == language) }
                                .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                                .accessibilityAddTraits(l.code == language ? [.isButton, .isSelected] : [.isButton])
                        }
                    }
                    .padding(.vertical, 6)
                }

                if let error {
                    Text(error).bodyText(Metrics.pick(13, tv: 22), style: .footnote).foregroundStyle(Color.red)
                }
                if searching {
                    Spinner()
                } else if hits.isEmpty && error == nil {
                    Text("No \(SubtitleLogic.languageName(language)) subtitles found for this title.")
                        .bodyText(Metrics.pick(14, tv: 24)).foregroundStyle(Palette.muted)
                } else {
                    ForEach(hits) { hit in row(hit) }
                }
            }
            .padding(Metrics.pick(16, tv: 60))
        }
        .background(Palette.bg.ignoresSafeArea())
        .onAppear { if language.isEmpty { language = controller.defaultSubtitleLanguage() } }
        .task(id: language) { await search() }
    }

    private func row(_ hit: SubtitleHit) -> some View {
        Button {
            guard pending == nil else { return }
            error = nil
            pending = hit.osFileId
            Task {
                if let message = await controller.downloadSubtitle(hit) {
                    error = message
                    pending = nil
                } else {
                    onClose()
                }
            }
        } label: {
            HStack(alignment: .top, spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(SubtitleLogic.title(hit))
                        .bodyText(Metrics.pick(15, tv: 26), weight: 600, style: .headline)
                        .foregroundStyle(Palette.text)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                    Text(SubtitleLogic.meta(hit))
                        .bodyText(Metrics.pick(12, tv: 20), style: .caption1)
                        .foregroundStyle(Palette.muted)
                    let badges = SubtitleLogic.badges(hit)
                    if !badges.isEmpty {
                        Text(badges.joined(separator: " \u{00B7} "))
                            .bodyText(Metrics.pick(11, tv: 18), weight: 600, style: .caption2)
                            .foregroundStyle(accent)
                    }
                }
                Spacer(minLength: 8)
                if pending == hit.osFileId {
                    ProgressView().tint(Palette.muted)
                } else {
                    Image(systemName: "arrow.down.circle").foregroundStyle(Palette.soft)
                }
            }
            .padding(Metrics.pick(12, tv: 20))
            .frame(maxWidth: .infinity, alignment: .leading)
            .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 18), style: .continuous), weight: .thick)
        }
        .buttonStyle(FocusRingStyle(radius: Metrics.pick(12, tv: 18)))
        .disabled(pending != nil)
        .accessibilityLabel("\(SubtitleLogic.title(hit)), \(SubtitleLogic.meta(hit)), \(SubtitleLogic.badges(hit).joined(separator: ", "))")
        .accessibilityHint("Download this subtitle")
    }

    private func search() async {
        guard !language.isEmpty else { return }
        searching = true
        error = nil
        do {
            let r = try await controller.searchSubtitles(language: language)
            if Task.isCancelled { return }
            hits = r
        } catch {
            if Task.isCancelled { return }
            hits = []
            self.error = SubtitleLogic.errorMessage(error)
        }
        searching = false
    }
}
