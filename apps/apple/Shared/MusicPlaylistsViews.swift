import SwiftUI
import TachyonKit

/// Up to four album covers as a mosaic (one cover when there are fewer than four).
struct PlaylistCover: View {
    let covers: [String]

    var body: some View {
        GeometryReader { geo in
            if covers.count >= 4 {
                let w = geo.size.width / 2
                let h = geo.size.height / 2
                VStack(spacing: 1) {
                    HStack(spacing: 1) {
                        CoverImage(url: covers[0], width: 300).frame(width: w, height: h)
                        CoverImage(url: covers[1], width: 300).frame(width: w, height: h)
                    }
                    HStack(spacing: 1) {
                        CoverImage(url: covers[2], width: 300).frame(width: w, height: h)
                        CoverImage(url: covers[3], width: 300).frame(width: w, height: h)
                    }
                }
            } else {
                CoverImage(url: covers.first, width: 500).frame(width: geo.size.width, height: geo.size.height)
            }
        }
        .aspectRatio(1, contentMode: .fit)
    }
}

// MARK: - The playlists list (Music > Playlists)

struct MusicPlaylistsSection: View {
    @Environment(AppModel.self) private var app
    let tileWidth: CGFloat
    @State private var lists = Loadable<[MusicPlaylistCard]>()
    @State private var name = ""
    @State private var creating = false
    @State private var error: String?

    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: tileWidth), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
            newPlaylistRow
            PlaylistImportSection()
                .padding(.horizontal, Metrics.gutter)
            if let items = lists.value {
                if items.isEmpty {
                    Text("No playlists yet. Make one here, import one above, or add songs from an album with Add to playlist.")
                        .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                        .padding(.horizontal, Metrics.gutter)
                } else {
                    LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(18, tv: 40)) {
                        ForEach(items) { p in
                            NavigationLink(value: Route.musicPlaylist(p.id)) { PlaylistTile(p: p, width: tileWidth) }
                                .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                        }
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, 12)
                }
            } else if let e = lists.error {
                ErrorBanner(message: e) { Task { await load() } }
            } else {
                Spinner()
            }
        }
        .task(id: app.refreshToken) { await load() }
    }

    private var newPlaylistRow: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
            HStack(spacing: Metrics.pick(10, tv: 18)) {
                TextField("New playlist", text: $name)
                    .bodyText(Metrics.pick(16, tv: 26))
                    .foregroundStyle(Palette.text)
                    .padding(.horizontal, Metrics.pick(14, tv: 24))
                    .padding(.vertical, Metrics.pick(12, tv: 18))
                    .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 18), style: .continuous), weight: .thin)
                    .accessibilityLabel("New playlist name")
                    .onSubmit { Task { await create() } }
                Button { Task { await create() } } label: { Label(creating ? "Creating\u{2026}" : "Create", systemImage: "plus") }
                    .buttonStyle(SecondaryButtonStyle())
                    .disabled(creating || name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            if let error { Text(error).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft) }
        }
        .padding(.horizontal, Metrics.gutter)
    }

    private func load() async {
        await lists.run(app: app) { try await $0.musicPlaylists() }
    }

    private func create() async {
        guard let client = app.client, !creating else { return }
        let n = name.trimmingCharacters(in: .whitespaces)
        guard !n.isEmpty else { return }
        creating = true
        error = nil
        do {
            try await client.createMusicPlaylist(name: n)
            name = ""
            await load()
        } catch {
            self.error = error.localizedDescription
        }
        creating = false
    }
}

struct PlaylistTile: View {
    let p: MusicPlaylistCard
    let width: CGFloat

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            PlaylistCover(covers: p.covers)
                .frame(width: width, height: width)
                .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius))
            Text(p.name)
                .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
                .foregroundStyle(Palette.text).lineLimit(1)
                .frame(width: width, alignment: .leading)
            Text(PlaylistLogic.countText(p.trackCount))
                .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                .foregroundStyle(Palette.muted).lineLimit(1)
                .frame(width: width, alignment: .leading)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(p.name), \(PlaylistLogic.countText(p.trackCount))")
    }
}

// MARK: - One playlist

struct MusicPlaylistView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let id: String
    @State private var detail = Loadable<MusicPlaylistDetail>()
    @State private var renaming = false
    @State private var newName = ""
    @State private var confirmDelete = false
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        ScrollView {
            if let d = detail.value {
                VStack(alignment: .leading, spacing: Metrics.pick(16, tv: 28)) {
                    header(d)
                    if let error { Text(error).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft) }
                    if d.items.isEmpty, d.waiting == 0 {
                        Text("This playlist is empty. Add songs from an album with Add to playlist.")
                            .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                    }
                    VStack(spacing: Metrics.pick(2, tv: 8)) {
                        ForEach(Array(d.items.enumerated()), id: \.element.itemId) { i, item in
                            row(d, index: i, item: item)
                        }
                        if d.waiting > 0 { waitingRow(d.waiting) }
                    }
                    if d.importId != nil {
                        PlaylistImportSection(playlistId: id).padding(.top, 8)
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.bottom, 40)
            } else if let e = detail.error {
                ErrorBanner(message: e) { Task { await load() } }
            } else {
                Spinner()
            }
        }
        .ambientPage()
        .task { await pollLoop() }
        .pushedScreen()
        .confirmationDialog("Delete this playlist?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { Task { await delete() } }
            Button("Cancel", role: .cancel) {}
        } message: { Text("The songs stay in your library.") }
    }

    /// Loads, and keeps looking every few seconds while songs are still on their way.
    private func pollLoop() async {
        while !Task.isCancelled {
            await load()
            guard let d = detail.value, PlaylistLogic.needsRefresh(d) else { return }
            try? await Task.sleep(nanoseconds: 5_000_000_000)
        }
    }

    private func load() async {
        await detail.run(app: app) { try await $0.musicPlaylist(id: id) }
    }

    private func header(_ d: MusicPlaylistDetail) -> some View {
        let cover = Metrics.pick(150, pad: 220, tv: 380)
        let hasSongs = !d.items.isEmpty
        return HStack(alignment: .bottom, spacing: Metrics.pick(16, tv: 40)) {
            PlaylistCover(covers: d.card.covers)
                .frame(width: cover, height: cover)
                .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius + 2))
            VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
                if renaming {
                    TextField("Playlist name", text: $newName)
                        .bodyText(Metrics.pick(18, tv: 30))
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, Metrics.pick(14, tv: 24))
                        .padding(.vertical, Metrics.pick(10, tv: 16))
                        .glassSurface(shape: RoundedRectangle(cornerRadius: 12, style: .continuous), weight: .thin)
                        .onSubmit { Task { await rename() } }
                    HStack {
                        Button { Task { await rename() } } label: { Text("Save") }.buttonStyle(PrimaryButtonStyle())
                            .disabled(newName.trimmingCharacters(in: .whitespaces).isEmpty || busy)
                        Button { renaming = false } label: { Text("Cancel") }.buttonStyle(SecondaryButtonStyle())
                    }
                } else {
                    Text(d.card.name)
                        .display(Metrics.pick(24, pad: 34, tv: 56), weight: 700, scaled: true)
                        .foregroundStyle(Palette.text).lineLimit(3)
                        .accessibilityAddTraits(.isHeader)
                    Text("Playlist \u{00B7} \(PlaylistLogic.countText(d.card.trackCount))\(d.card.durationMs > 0 ? " \u{00B7} \(Format.timecode(ms: d.card.durationMs))" : "")")
                        .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                    HStack(spacing: Metrics.pick(10, tv: 18)) {
                        Button { Task { await app.playMusic(MusicQueueRequest(playlistId: id)) } } label: { Label("Play", systemImage: "play.fill") }
                            .buttonStyle(PrimaryButtonStyle()).disabled(!hasSongs)
                        Button { Task { await app.playMusic(MusicQueueRequest(playlistId: id, shuffle: true)) } } label: { Label("Shuffle", systemImage: "shuffle") }
                            .buttonStyle(SecondaryButtonStyle()).disabled(!hasSongs)
                    }
                    HStack(spacing: Metrics.pick(10, tv: 18)) {
                        Button { newName = d.card.name; renaming = true } label: { Text("Rename") }.buttonStyle(SecondaryButtonStyle())
                        Button { confirmDelete = true } label: { Text("Delete") }.buttonStyle(SecondaryButtonStyle())
                    }
                }
            }
        }
        .padding(.top, 8)
    }

    private func row(_ d: MusicPlaylistDetail, index i: Int, item: MusicPlaylistItem) -> some View {
        let t = item.track
        let playing = app.music.current?.id == t.id
        return HStack(spacing: Metrics.pick(4, tv: 12)) {
            Button {
                Task { await app.playMusic(MusicQueueRequest(playlistId: id, startTrackId: t.id)) }
            } label: {
                HStack(spacing: Metrics.pick(12, tv: 24)) {
                    Group {
                        if playing { Image(systemName: "waveform").foregroundStyle(app.accentColor) }
                        else { Text("\(i + 1)").foregroundStyle(Palette.muted) }
                    }
                    .frame(width: Metrics.pick(28, tv: 48))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(t.title).foregroundStyle(playing ? app.accentColor : Palette.text).lineLimit(1)
                        Text([t.artist, t.album].compactMap { $0 }.joined(separator: " \u{00B7} "))
                            .bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted).lineLimit(1)
                    }
                    Spacer(minLength: 8)
                    if let ms = t.durationMs { Text(Format.timecode(ms: ms)).foregroundStyle(Palette.muted).monospacedDigit() }
                }
                .bodyText(Metrics.pick(15, tv: 24), style: .body)
                .padding(.horizontal, Metrics.pick(8, tv: 16))
                .padding(.vertical, Metrics.pick(8, tv: 14))
                .contentShape(Rectangle())
            }
            .buttonStyle(FocusRingStyle(radius: 12))
            .accessibilityLabel("\(t.title), \(t.artist ?? "")")
            .accessibilityHint("Plays from this track")
            Menu {
                Button { Task { await move(d, from: i, to: i - 1) } } label: { Label("Move up", systemImage: "arrow.up") }
                    .disabled(i == 0)
                Button { Task { await move(d, from: i, to: i + 1) } } label: { Label("Move down", systemImage: "arrow.down") }
                    .disabled(i == d.items.count - 1)
                Button(role: .destructive) { Task { await remove(item) } } label: { Label("Remove from playlist", systemImage: "minus.circle") }
            } label: {
                Image(systemName: "ellipsis")
            }
            .buttonStyle(IconButtonStyle())
            .accessibilityLabel("More for \(t.title)")
        }
    }

    /// A clear placeholder for songs an import is still fetching; they become rows by themselves.
    private func waitingRow(_ n: Int) -> some View {
        HStack(spacing: Metrics.pick(12, tv: 24)) {
            Image(systemName: "hourglass").foregroundStyle(Palette.muted).frame(width: Metrics.pick(28, tv: 48))
            Text(PlaylistLogic.waitingText(n)).foregroundStyle(Palette.soft)
            Spacer()
        }
        .bodyText(Metrics.pick(15, tv: 24), style: .body)
        .padding(.horizontal, Metrics.pick(8, tv: 16))
        .padding(.vertical, Metrics.pick(12, tv: 18))
        .glassSurface(shape: RoundedRectangle(cornerRadius: 12, style: .continuous), weight: .thin)
        .accessibilityElement(children: .combine)
        .accessibilityHint("They join the playlist in their place when they arrive")
    }

    private func move(_ d: MusicPlaylistDetail, from: Int, to: Int) async {
        guard let client = app.client else { return }
        let ids = PlaylistLogic.moved(d.items.map(\.itemId), from: from, to: to)
        await act { try await client.reorderMusicPlaylist(id: id, itemIds: ids) }
    }

    private func remove(_ item: MusicPlaylistItem) async {
        guard let client = app.client else { return }
        await act { try await client.removeFromMusicPlaylist(id: id, itemId: item.itemId) }
    }

    private func rename() async {
        guard let client = app.client else { return }
        let n = newName.trimmingCharacters(in: .whitespaces)
        guard !n.isEmpty else { return }
        await act { try await client.renameMusicPlaylist(id: id, name: n) }
        renaming = false
    }

    private func delete() async {
        guard let client = app.client else { return }
        do {
            try await client.deleteMusicPlaylist(id: id)
            dismiss()
        } catch { self.error = error.localizedDescription }
    }

    private func act(_ op: () async throws -> Void) async {
        busy = true
        error = nil
        do { try await op() } catch { self.error = error.localizedDescription }
        await load()
        busy = false
    }
}

// MARK: - Add to playlist

/// "Add to playlist" for one or more tracks: pick a playlist, or make a new one.
struct AddToPlaylistButton: View {
    let trackIds: [String]
    var compact = false
    @State private var open = false

    var body: some View {
        Group {
            if compact {
                Button { open = true } label: { Image(systemName: "plus") }
                    .buttonStyle(IconButtonStyle())
            } else {
                Button { open = true } label: { Label("Add to playlist", systemImage: "text.badge.plus") }
                    .buttonStyle(SecondaryButtonStyle())
            }
        }
        .accessibilityLabel(trackIds.count == 1 ? "Add this song to a playlist" : "Add to playlist")
        .sheet(isPresented: $open) { AddToPlaylistSheet(trackIds: trackIds, close: { open = false }) }
    }
}

struct AddToPlaylistSheet: View {
    @Environment(AppModel.self) private var app
    let trackIds: [String]
    let close: () -> Void
    @State private var lists = Loadable<[MusicPlaylistCard]>()
    @State private var name = ""
    @State private var working = false
    @State private var error: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
                SectionTitle("Add to playlist")
                HStack(spacing: Metrics.pick(10, tv: 18)) {
                    TextField("New playlist", text: $name)
                        .bodyText(Metrics.pick(16, tv: 26))
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, Metrics.pick(14, tv: 24))
                        .padding(.vertical, Metrics.pick(12, tv: 18))
                        .glassSurface(shape: RoundedRectangle(cornerRadius: 12, style: .continuous), weight: .thin)
                    Button { Task { await createNew() } } label: { Label("Create", systemImage: "plus") }
                        .buttonStyle(SecondaryButtonStyle())
                        .disabled(working || name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
                if let error { Text(error).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft) }
                if let items = lists.value {
                    ForEach(items) { p in
                        Button { Task { await add(to: p) } } label: {
                            HStack {
                                Text(p.name).bodyText(Metrics.pick(16, tv: 26), weight: 600).foregroundStyle(Palette.text).lineLimit(1)
                                Spacer()
                                Text(PlaylistLogic.countText(p.trackCount)).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                            }
                            .padding(Metrics.pick(10, tv: 18))
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(FocusRingStyle(radius: 12))
                        .disabled(working)
                    }
                } else if lists.error == nil {
                    Spinner()
                }
                Button { close() } label: { Text("Cancel") }.buttonStyle(SecondaryButtonStyle())
            }
            .padding(Metrics.pick(20, tv: 60))
        }
        .background(Palette.bg.ignoresSafeArea())
        .task { await lists.run(app: app) { try await $0.musicPlaylists() } }
    }

    private func add(to p: MusicPlaylistCard) async {
        guard let client = app.client else { return }
        working = true
        do {
            try await client.addToMusicPlaylist(id: p.id, trackIds: trackIds)
            app.notice = "Added to \(p.name)"
            close()
        } catch { self.error = error.localizedDescription }
        working = false
    }

    private func createNew() async {
        guard let client = app.client else { return }
        let n = name.trimmingCharacters(in: .whitespaces)
        guard !n.isEmpty else { return }
        working = true
        do {
            try await client.createMusicPlaylist(name: n, trackIds: trackIds)
            app.notice = "Added to \(n)"
            close()
        } catch { self.error = error.localizedDescription }
        working = false
    }
}
