import SwiftUI
import TachyonKit

/// "Import a playlist" on the music side of Requests: paste a YouTube or YouTube Music link and the
/// server builds the playlist, requests what the library lacks (within each person's daily limit)
/// and adds songs as they arrive. On Apple TV the link is typed with the system keyboard.
struct PlaylistImportSection: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    /// Set inside a playlist's own page: show only that playlist's import (no link form).
    var playlistId: String?

    @State private var data: PlaylistImports?
    @State private var url = ""
    @State private var mode = "off"
    @State private var starting = false
    @State private var error: String?
    @State private var opened: Set<String> = []

    var body: some View {
        Group {
            if let data, !data.enabled || !data.youtube {
                EmptyView()
            } else {
                content
            }
        }
        .task { await pollLoop() }
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            if playlistId == nil {
                SectionTitle("Import a playlist")
                Text("Paste the link of a YouTube or YouTube Music playlist. Songs you have go in straight away; the rest are requested and join the playlist when they arrive. Find the playlist in Music, under Playlists.")
                    .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                TextField("Playlist link", text: $url)
                    .bodyText(Metrics.pick(16, tv: 26))
                    .foregroundStyle(Palette.text)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .keyboardType(.URL)
                    .submitLabel(.go)
                    #endif
                    .padding(.horizontal, Metrics.pick(14, tv: 24))
                    .padding(.vertical, Metrics.pick(12, tv: 18))
                    .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 18), style: .continuous), weight: .thin)
                    .accessibilityLabel("Playlist link")
                syncChoices(selected: mode) { mode = $0 }
                Button { Task { await start() } } label: { Text(starting ? "Importing\u{2026}" : "Import") }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(starting || !ImportLogic.looksLikePlaylistLink(url))
            } else {
                SectionTitle("Imported from YouTube")
            }
            if let error { Text(error).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft) }
            if let data {
                if playlistId == nil { Text("Today: \(data.limit.used) of \(data.limit.daily) songs requested.")
                    .bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted) }
                ForEach(data.imports.filter { playlistId == nil || $0.playlistId == playlistId }) { card($0) }
            }
        }
    }

    private func syncChoices(selected: String, pick: @escaping (String) -> Void) -> some View {
        HStack(spacing: 8) {
            ForEach(ImportLogic.syncChoices, id: \.mode) { c in
                Button { pick(c.mode) } label: { Chip(label: c.label, selected: selected == c.mode) }
                    .buttonStyle(FocusRingStyle(radius: 30))
                    .accessibilityAddTraits(selected == c.mode ? .isSelected : [])
            }
        }
    }

    private func card(_ i: PlaylistImport) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(6, tv: 12)) {
            Text(i.title ?? "Imported playlist").bodyText(Metrics.pick(16, tv: 26), weight: 600, style: .headline).foregroundStyle(Palette.text)
            if playlistId == nil, !i.playlistId.isEmpty {
                NavigationLink(value: Route.musicPlaylist(i.playlistId)) { Text("Open playlist") }
                    .buttonStyle(SecondaryButtonStyle())
            }
            Text(ImportLogic.status(i)).bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(accent)
            if i.progress.total > 0 {
                ProgressView(value: i.progress.fraction).tint(accent)
                    .accessibilityLabel("Songs ready")
                    .accessibilityValue(i.progressText)
                Text(i.progressText).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft)
            }
            if let m = i.limitMessage { Text(m).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft) }
            if i.truncated {
                Text("Only the first \(i.maxTracks) songs were taken.").bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
            }
            Text("Keep in sync").bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.ink2)
            syncChoices(selected: i.syncMode) { m in Task { await setSync(i, m) } }
            if let hint = ImportLogic.syncChoices.first(where: { $0.mode == i.syncMode })?.hint {
                Text(hint).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
            }
            if !i.unmatched.isEmpty {
                Button {
                    if opened.contains(i.id) { opened.remove(i.id) } else { opened.insert(i.id) }
                } label: { Text("\(opened.contains(i.id) ? "Hide" : "Show") \(i.unmatched.count) not found") }
                    .buttonStyle(SecondaryButtonStyle())
                if opened.contains(i.id) {
                    ForEach(i.unmatched) { u in
                        VStack(alignment: .leading, spacing: 2) {
                            Text([u.artist, u.title].compactMap { $0 }.joined(separator: " - "))
                                .bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(Palette.text)
                            if let r = u.reason { Text(r).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted) }
                        }
                    }
                }
            }
            Button { Task { await stop(i) } } label: { Text("Stop importing") }
                .buttonStyle(SecondaryButtonStyle())
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Metrics.pick(12, tv: 20))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 20), style: .continuous), weight: .thick)
        .accessibilityElement(children: .contain)
    }

    // MARK: Actions

    /// Loads once, then looks again every few seconds while something is being imported.
    private func pollLoop() async {
        while !Task.isCancelled {
            await load()
            let busy = data?.anyBusy ?? false
            try? await Task.sleep(nanoseconds: busy ? 5_000_000_000 : 30_000_000_000)
        }
    }

    private func load() async {
        guard let client = app.client else { return }
        if let d = try? await client.playlistImports() { data = d }
    }

    private func start() async {
        guard let client = app.client, !starting else { return }
        starting = true
        error = nil
        do {
            _ = try await client.importPlaylist(url: url.trimmingCharacters(in: .whitespacesAndNewlines), syncMode: mode)
            url = ""
            await load()
        } catch {
            self.error = error.localizedDescription
        }
        starting = false
    }

    private func setSync(_ i: PlaylistImport, _ m: String) async {
        guard let client = app.client, i.syncMode != m else { return }
        do { try await client.setImportSync(id: i.id, syncMode: m) } catch { self.error = error.localizedDescription }
        await load()
    }

    private func stop(_ i: PlaylistImport) async {
        guard let client = app.client else { return }
        do { try await client.stopImport(id: i.id) } catch { self.error = error.localizedDescription }
        await load()
    }
}
