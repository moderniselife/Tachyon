import SwiftUI
import TachyonKit
#if !os(tvOS)
import UniformTypeIdentifiers
#endif

/// Settings: bring in what this profile watched on Netflix (or any CSV with a Title column), so
/// suggestions know its taste. Apple TV has no files to pick, so it says where to do it instead.
struct HistoryImportRows: View {
    @Environment(AppModel.self) private var app
    @State private var status: HistoryImports?
    @State private var picking = false
    @State private var sending = false
    @State private var problem: String?
    /// A "Download all" file waiting for its profile: (source, text).
    @State private var pending: [String] = []
    @State private var profiles: [String] = []
    /// Replace what the service already imported instead of adding to it.
    @State private var replace = false

    private var busy: Bool { sending || status?.running == true }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            note("Tachyon learns your taste from what you've watched elsewhere: it suggests more like it, and stops suggesting what you've seen. Anything that's also on this server is marked watched.")
            #if os(tvOS)
            note("To bring in your Netflix history, open Tachyon on your iPhone, iPad, Mac or a computer's browser and go to Settings.")
            #else
            note("Netflix: in a browser, open Account, pick your profile, choose Viewing activity, then Download all at the bottom of the list. Pick that file here.")
            if status?.sources.contains(where: { $0.source != "trakt" && $0.titles > 0 }) == true {
                Picker("If this service was imported before", selection: $replace) {
                    Text("Add to what's already imported").tag(false)
                    Text("Replace what's already imported").tag(true)
                }
                .disabled(busy)
            }
            Button(busy ? "Importing…" : "Choose a file") { picking = true }
                .buttonStyle(SecondaryButtonStyle())
                .disabled(busy)
            #endif
            if !profiles.isEmpty, pending.count == 2 {
                note("This file has every profile on the Netflix account. Which one is yours?")
                ForEach(profiles, id: \.self) { name in
                    Button(name) { Task { await send(source: pending[0], text: pending[1], profileName: name) } }
                        .buttonStyle(SecondaryButtonStyle())
                        .disabled(busy)
                }
            }
            if let s = status {
                if s.running {
                    note("Matching titles: \(s.done ?? 0) of \(s.total ?? 0). You can leave this page.")
                } else if let last = s.last {
                    note(HistoryImportText.describe(last))
                }
            }
            if let e = problem ?? status?.error {
                Text(e)
                    .bodyText(Metrics.pick(13, tv: 22))
                    .foregroundStyle(Palette.soft)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            ForEach(status?.sources ?? [], id: \.source) { src in
                HStack(spacing: 12) {
                    Text("\(HistoryImportText.sourceName(src.source)): \(src.titles) \(src.titles == 1 ? "title" : "titles")")
                        .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
                        .foregroundStyle(Palette.text)
                    Spacer(minLength: 12)
                    if src.source != "trakt" {
                        Button("Remove") {
                            Task {
                                try? await app.client?.forgetHistoryImport(src.source)
                                await load()
                            }
                        }
                        .buttonStyle(SecondaryButtonStyle())
                        .disabled(busy)
                        .accessibilityLabel("Remove the \(HistoryImportText.sourceName(src.source)) history")
                    }
                }
            }
            note("Disney+, Prime Video and most other services don't offer a download. A Trakt browser extension can record what you watch there; link Trakt in Tachyon's Settings on the web.")
        }
        #if !os(tvOS)
        .fileImporter(isPresented: $picking, allowedContentTypes: [.commaSeparatedText, .plainText, .text]) { result in
            guard case .success(let url) = result else { return }
            Task { await read(url) }
        }
        #endif
        .task { await poll() }
    }

    private func note(_ s: String) -> some View {
        Text(s)
            .bodyText(Metrics.pick(13, tv: 22))
            .foregroundStyle(Palette.muted)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func load() async {
        status = try? await app.client?.historyImports()
    }

    /// Checks every 1.5 seconds while titles are being matched; once otherwise.
    private func poll() async {
        await load()
        while !Task.isCancelled, status?.running == true || sending {
            try? await Task.sleep(nanoseconds: 1_500_000_000)
            await load()
        }
    }

    #if !os(tvOS)
    private func read(_ url: URL) async {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url) else {
            problem = "Could not open that file."
            return
        }
        guard data.count <= 16 * 1024 * 1024 else {
            problem = "That file is over 16 MB. Use the viewing activity download for one profile."
            return
        }
        let text = String(decoding: data, as: UTF8.self)
        await send(source: HistoryImportText.source(fileName: url.lastPathComponent, text: text), text: text, profileName: nil)
    }
    #endif

    private func send(source: String, text: String, profileName: String?) async {
        guard let client = app.client else { return }
        problem = nil
        sending = true
        do {
            try await client.importHistory(source: source, text: text, profileName: profileName, replace: replace)
            pending = []
            profiles = []
        } catch let e as ApiError where e.code == "choose_profile" {
            pending = [source, text]
            profiles = Array(e.choices.prefix(12))
        } catch let e as ApiError {
            problem = e.message
        } catch {
            problem = "Could not send that file. Try again."
        }
        sending = false
        await poll()
    }
}
