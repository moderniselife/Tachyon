import SwiftUI
import TachyonKit

/// Square cover loaded from a plain art URL (track and queue items carry the album cover as a string).
struct CoverImage: View {
    @Environment(AppModel.self) private var app
    let url: String?
    var width: Int = 480
    @State private var loaded = false

    var body: some View {
        ZStack {
            Palette.surface2
            Image(systemName: "music.note")
                .font(.system(size: 28))
                .foregroundStyle(Palette.muted)
                .opacity(loaded ? 0 : 1)
            CachedImage(url: app.client?.mediaURL(url, width: width), loaded: $loaded)
        }
        .clipped()
        .accessibilityHidden(true)
    }
}

private enum MusicTab: Hashable { case forYou, albums, artists, playlists }

struct MusicView: View {
    @Environment(AppModel.self) private var app
    @State private var tab: MusicTab = .forYou
    @State private var albums = Pager<AlbumCard>()
    @State private var artists = Pager<ArtistCard>()

    private var tileWidth: CGFloat { Metrics.pick(140, pad: 170, tv: 260) }
    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: tileWidth), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                ScreenTitle("Music")
                ChipBar(options: [(MusicTab.forYou, "For you"), (MusicTab.albums, "Albums"), (MusicTab.artists, "Artists"), (MusicTab.playlists, "Playlists")], selection: $tab)
                switch tab {
                case .forYou: MusicPicksSection(tileWidth: tileWidth)
                case .albums: albumGrid
                case .artists: artistGrid
                case .playlists: MusicPlaylistsSection(tileWidth: tileWidth)
                }
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .loadTask(id: app.refreshToken) {
            albums.reset()
            artists.reset()
            await loadAlbums()
            await loadArtists()
        }
        #if os(iOS)
        .refreshable {
            albums.reset()
            artists.reset()
            await loadAlbums()
            await loadArtists()
        }
        #endif
    }

    private func loadAlbums() async {
        await albums.loadMore(app: app) { try await $0.albums(cursor: $1) }
    }

    private func loadArtists() async {
        await artists.loadMore(app: app) { try await $0.artists(cursor: $1) }
    }

    @ViewBuilder
    private var albumGrid: some View {
        if albums.items.isEmpty, albums.isLoading {
            Spinner()
        } else if albums.items.isEmpty, let e = albums.error {
            ErrorBanner(message: e) { Task { await loadAlbums() } }
        } else if albums.items.isEmpty {
            ErrorBanner(message: "No albums yet. The server is still reading tags.")
        } else {
            LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(18, tv: 40)) {
                ForEach(albums.items) { album in
                    NavigationLink(value: Route.album(album.id)) { AlbumTile(album: album, width: tileWidth) }
                        .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                        .onAppear { albums.appeared(album, app: app) { try await $0.albums(cursor: $1) } }
                }
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 12)
            if albums.isLoading { Spinner() }
        }
    }

    @ViewBuilder
    private var artistGrid: some View {
        if artists.items.isEmpty, artists.isLoading {
            Spinner()
        } else if artists.items.isEmpty, let e = artists.error {
            ErrorBanner(message: e) { Task { await loadArtists() } }
        } else if artists.items.isEmpty {
            ErrorBanner(message: "No artists yet.")
        } else {
            LazyVStack(spacing: Metrics.pick(6, tv: 12)) {
                ForEach(artists.items) { artist in
                    NavigationLink(value: Route.artist(artist.id)) { ArtistRow(artist: artist) }
                        .buttonStyle(FocusRingStyle(radius: 16))
                        .onAppear { artists.appeared(artist, app: app) { try await $0.artists(cursor: $1) } }
                }
            }
            .padding(.horizontal, Metrics.gutter)
            if artists.isLoading { Spinner() }
        }
    }
}

struct AlbumTile: View {
    let album: AlbumCard
    var width: CGFloat
    /// Set on search results: "Play" at the bottom-left of the cover.
    var pill: SearchPill?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ArtView(art: album.art, title: album.title, shape: .poster, titleSize: Metrics.pick(14, tv: 22), pixelWidth: 480)
                .frame(width: width, height: width)
                .searchPill(pill)
                .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius))
            Text(album.title)
                .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
                .foregroundStyle(Palette.text)
                .lineLimit(1)
                .frame(width: width, alignment: .leading)
            Text(album.artist)
                .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                .foregroundStyle(Palette.muted)
                .lineLimit(1)
                .frame(width: width, alignment: .leading)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(album.title) by \(album.artist)\(pill == nil ? "" : ", in the library")")
    }
}

struct ArtistRow: View {
    let artist: ArtistCard

    var body: some View {
        HStack(spacing: Metrics.pick(12, tv: 24)) {
            ArtView(art: artist.art, title: "", shape: .poster, pixelWidth: 240)
                .frame(width: Metrics.pick(56, pad: 64, tv: 110), height: Metrics.pick(56, pad: 64, tv: 110))
                .clipShape(Circle())
            VStack(alignment: .leading, spacing: 2) {
                Text(artist.name)
                    .bodyText(Metrics.pick(16, tv: 26), weight: 600, style: .headline)
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                Text(artist.meta)
                    .bodyText(Metrics.pick(13, tv: 20), style: .footnote)
                    .foregroundStyle(Palette.muted)
                    .lineLimit(1)
            }
            Spacer(minLength: 4)
        }
        .padding(Metrics.pick(6, tv: 14))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(artist.name), \(artist.meta)")
    }
}

// MARK: - Album and artist pages

struct AlbumView: View {
    @Environment(AppModel.self) private var app
    let id: String
    @State private var detail = Loadable<AlbumDetail>()

    var body: some View {
        ScrollView {
            if let d = detail.value {
                VStack(alignment: .leading, spacing: Metrics.pick(16, tv: 28)) {
                    header(d.album, tracks: d.tracks)
                    VStack(spacing: Metrics.pick(2, tv: 8)) {
                        ForEach(d.tracks) { t in
                            HStack(spacing: Metrics.pick(4, tv: 12)) {
                                Button {
                                    Task { await app.playMusic(MusicQueueRequest(albumId: id, startTrackId: t.id)) }
                                } label: { trackRow(t) }
                                .buttonStyle(FocusRingStyle(radius: 12))
                                AddToPlaylistButton(trackIds: [t.id], compact: true)
                            }
                        }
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
        .task { await load() }
        .pushedScreen()
    }

    private func load() async {
        await detail.run(app: app) { try await $0.album(id: id) }
    }

    private func header(_ a: AlbumCard, tracks: [TrackDto]) -> some View {
        let cover = Metrics.pick(150, pad: 220, tv: 380)
        return HStack(alignment: .bottom, spacing: Metrics.pick(16, tv: 40)) {
            ArtView(art: a.art, title: a.title, shape: .poster, titleSize: 18, pixelWidth: 700)
                .frame(width: cover, height: cover)
                .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius + 2))
            VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
                Text(a.title)
                    .display(Metrics.pick(24, pad: 34, tv: 56), weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                    .lineLimit(3)
                    .accessibilityAddTraits(.isHeader)
                if let artistId = a.artistId {
                    NavigationLink(value: Route.artist(artistId)) {
                        Text(a.artist).bodyText(Metrics.pick(16, tv: 26), weight: 500).foregroundStyle(app.accentColor)
                    }
                    .buttonStyle(.plain)
                } else {
                    Text(a.artist).bodyText(Metrics.pick(16, tv: 26)).foregroundStyle(Palette.soft)
                }
                Text(a.meta).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                HStack(spacing: Metrics.pick(10, tv: 18)) {
                    Button {
                        Task { await app.playMusic(MusicQueueRequest(albumId: id)) }
                    } label: { Label("Play", systemImage: "play.fill") }
                        .buttonStyle(PrimaryButtonStyle())
                    Button {
                        Task { await app.playMusic(MusicQueueRequest(albumId: id, shuffle: true)) }
                    } label: { Label("Shuffle", systemImage: "shuffle") }
                        .buttonStyle(SecondaryButtonStyle())
                    #if !os(tvOS)
                    if let url = app.client?.shareLink(.album, id: id) {
                        ShareLink(item: url, subject: Text(a.title), message: Text("\(a.title) on Tachyon")) {
                            Label("Share", systemImage: "square.and.arrow.up")
                        }
                        .buttonStyle(SecondaryButtonStyle())
                    }
                    #endif
                }
                AddToPlaylistButton(trackIds: tracks.map(\.id))
            }
        }
        .padding(.top, 8)
    }

    private func trackRow(_ t: TrackDto) -> some View {
        let playing = app.music.current?.id == t.id
        return HStack(spacing: Metrics.pick(12, tv: 24)) {
            Group {
                if playing {
                    Image(systemName: "waveform").foregroundStyle(app.accentColor)
                } else {
                    Text(t.track.map(String.init) ?? "").foregroundStyle(Palette.muted)
                }
            }
            .frame(width: Metrics.pick(28, tv: 48))
            Text(t.title)
                .foregroundStyle(playing ? app.accentColor : Palette.text)
                .lineLimit(1)
            Spacer(minLength: 8)
            if let ms = t.durationMs {
                Text(Format.timecode(ms: ms)).foregroundStyle(Palette.muted).monospacedDigit()
            }
        }
        .bodyText(Metrics.pick(15, tv: 24), style: .body)
        .padding(.horizontal, Metrics.pick(8, tv: 16))
        .padding(.vertical, Metrics.pick(10, tv: 16))
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(t.track.map { "Track \($0), " } ?? "")\(t.title)")
        .accessibilityHint("Plays this track")
    }
}

struct ArtistView: View {
    @Environment(AppModel.self) private var app
    let id: String
    @State private var detail = Loadable<ArtistDetail>()

    private var tileWidth: CGFloat { Metrics.pick(140, pad: 170, tv: 260) }
    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: tileWidth), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    var body: some View {
        ScrollView {
            if let d = detail.value {
                VStack(alignment: .leading, spacing: Metrics.pick(16, tv: 28)) {
                    ScreenTitle(d.artist.name, subtitle: d.artist.meta).padding(.horizontal, -Metrics.gutter)
                    HStack(spacing: Metrics.pick(10, tv: 18)) {
                        Button {
                            Task { await app.playMusic(MusicQueueRequest(artistId: id)) }
                        } label: { Label("Play", systemImage: "play.fill") }
                            .buttonStyle(PrimaryButtonStyle())
                        Button {
                            Task { await app.playMusic(MusicQueueRequest(artistId: id, shuffle: true)) }
                        } label: { Label("Shuffle", systemImage: "shuffle") }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                    LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(18, tv: 40)) {
                        ForEach(d.albums) { album in
                            NavigationLink(value: Route.album(album.id)) { AlbumTile(album: album, width: tileWidth) }
                                .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                        }
                    }
                    .padding(.vertical, 12)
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
        .task { await load() }
        .pushedScreen()
    }

    private func load() async {
        await detail.run(app: app) { try await $0.artist(id: id) }
    }
}

// MARK: - Mini player and Now Playing

struct MiniPlayerBar: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        if let c = app.music.current {
            HStack(spacing: Metrics.pick(10, tv: 20)) {
                Button { app.showNowPlaying = true } label: {
                    HStack(spacing: Metrics.pick(10, tv: 20)) {
                        CoverImage(url: c.track.art, width: 160)
                            .frame(width: Metrics.pick(40, pad: 48, tv: 72), height: Metrics.pick(40, pad: 48, tv: 72))
                            .clipShape(RoundedRectangle(cornerRadius: 6))
                        VStack(alignment: .leading, spacing: 1) {
                            Text(c.title).bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline).foregroundStyle(Palette.text).lineLimit(1)
                            Text(c.artist).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted).lineLimit(1)
                        }
                        Spacer(minLength: 4)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(FocusRingStyle(radius: 10))
                .accessibilityLabel("Now playing: \(c.title) by \(c.artist)")
                .accessibilityHint("Opens the player")
                Button { app.music.toggle() } label: {
                    Image(systemName: app.music.isPlaying ? "pause.fill" : "play.fill")
                        .font(.system(size: Metrics.pick(20, tv: 30)))
                        .foregroundStyle(Palette.text)
                        .frame(width: Metrics.pick(44, tv: 72), height: Metrics.pick(44, tv: 72))
                }
                .buttonStyle(FocusRingStyle(radius: 22))
                .accessibilityLabel(app.music.isPlaying ? "Pause" : "Play")
                Button { app.music.next() } label: {
                    Image(systemName: "forward.fill")
                        .font(.system(size: Metrics.pick(18, tv: 28)))
                        .foregroundStyle(app.music.state.hasNext ? Palette.text : Palette.muted)
                        .frame(width: Metrics.pick(44, tv: 72), height: Metrics.pick(44, tv: 72))
                }
                .buttonStyle(FocusRingStyle(radius: 22))
                .disabled(!app.music.state.hasNext)
                .accessibilityLabel("Next track")
            }
            .padding(.horizontal, Metrics.pick(12, tv: 40))
            .padding(.vertical, Metrics.pick(6, tv: 14))
            .background(Palette.surface2)
            .overlay(alignment: .top) { Rectangle().fill(Palette.hairline).frame(height: 1) }
        }
    }
}

struct NowPlayingView: View {
    @Environment(AppModel.self) private var app
    @State private var scrubbing = false
    @State private var scrubValue = 0.0

    var body: some View {
        let music = app.music
        ZStack {
            Palette.bg.ignoresSafeArea()
            if let c = music.current {
                #if os(tvOS)
                HStack(alignment: .top, spacing: 80) {
                    CoverImage(url: c.track.art, width: 900)
                        .frame(width: 560, height: 560)
                        .clipShape(RoundedRectangle(cornerRadius: 20))
                    VStack(alignment: .leading, spacing: 24) {
                        details(c)
                        controls(music)
                        progress(music)
                        queueList(music)
                    }
                }
                .padding(Metrics.gutter)
                #else
                ScrollView {
                    VStack(spacing: 20) {
                        closeBar
                        CoverImage(url: c.track.art, width: 1200)
                            .aspectRatio(1, contentMode: .fit)
                            .frame(maxWidth: 420)
                            .clipShape(RoundedRectangle(cornerRadius: 16))
                        details(c)
                        progress(music)
                        controls(music)
                        queueList(music)
                    }
                    .padding(.horizontal, 24)
                    .padding(.bottom, 32)
                }
                #endif
            } else {
                VStack(spacing: 16) {
                    closeBar
                    Spacer()
                    Text("Nothing is playing.").bodyText(Metrics.pick(16, tv: 26)).foregroundStyle(Palette.muted)
                    Spacer()
                }
            }
        }
        .onChange(of: music.current == nil) { _, empty in
            if empty { app.showNowPlaying = false }
        }
    }

    private var closeBar: some View {
        HStack {
            Button { app.showNowPlaying = false } label: {
                Image(systemName: "chevron.down")
                    .font(.system(size: Metrics.pick(20, tv: 30), weight: .semibold))
                    .foregroundStyle(Palette.text)
                    .frame(width: 44, height: 44)
            }
            .buttonStyle(FocusRingStyle(radius: 22))
            .accessibilityLabel("Close player")
            Spacer()
        }
    }

    private func details(_ c: QueueItem) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(c.title)
                .display(Metrics.pick(24, tv: 48), weight: 700, scaled: true)
                .foregroundStyle(Palette.text)
                .lineLimit(2)
            Text(c.artist).bodyText(Metrics.pick(17, tv: 28), weight: 500).foregroundStyle(app.accentColor).lineLimit(1)
            Text(c.album).bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.muted).lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func progress(_ music: MusicController) -> some View {
        let duration = max(music.durationSeconds, 1)
        VStack(spacing: 4) {
            #if !os(tvOS)
            Slider(
                value: Binding(get: { scrubbing ? scrubValue : min(music.currentSeconds, duration) }, set: { scrubValue = $0 }),
                in: 0...duration,
                onEditingChanged: { editing in
                    scrubbing = editing
                    if !editing { music.seek(to: scrubValue) }
                }
            )
            .tint(app.accentColor)
            .accessibilityLabel("Track position")
            #else
            ProgressBar(value: music.currentSeconds / duration, height: 8)
                .clipShape(Capsule())
            #endif
            HStack {
                Text(Format.timecode(ms: Int((scrubbing ? scrubValue : music.currentSeconds) * 1000)))
                Spacer()
                Text(Format.remaining(positionMs: Int(music.currentSeconds * 1000), durationMs: Int(duration * 1000)))
            }
            .bodyText(Metrics.pick(12, tv: 20), style: .caption1)
            .foregroundStyle(Palette.muted)
            .monospacedDigit()
            .accessibilityHidden(true)
        }
    }

    private func controls(_ music: MusicController) -> some View {
        HStack(spacing: Metrics.pick(36, tv: 60)) {
            Button { music.previous() } label: {
                Image(systemName: "backward.fill").font(.system(size: Metrics.pick(26, tv: 40))).foregroundStyle(Palette.text)
                    .frame(width: Metrics.pick(56, tv: 90), height: Metrics.pick(56, tv: 90))
            }
            .buttonStyle(FocusRingStyle(radius: 30))
            .accessibilityLabel("Previous track")
            Button { music.toggle() } label: {
                Image(systemName: music.isPlaying ? "pause.fill" : "play.fill")
                    .font(.system(size: Metrics.pick(30, tv: 46)))
                    .foregroundStyle(Palette.bg)
                    .frame(width: Metrics.pick(72, tv: 110), height: Metrics.pick(72, tv: 110))
                    .background(Palette.text, in: Circle())
            }
            .buttonStyle(FocusRingStyle(radius: 40))
            .accessibilityLabel(music.isPlaying ? "Pause" : "Play")
            Button { music.next() } label: {
                Image(systemName: "forward.fill").font(.system(size: Metrics.pick(26, tv: 40)))
                    .foregroundStyle(music.state.hasNext ? Palette.text : Palette.muted)
                    .frame(width: Metrics.pick(56, tv: 90), height: Metrics.pick(56, tv: 90))
            }
            .buttonStyle(FocusRingStyle(radius: 30))
            .disabled(!music.state.hasNext)
            .accessibilityLabel("Next track")
        }
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder
    private func queueList(_ music: MusicController) -> some View {
        let upcoming = Array(music.queue.enumerated()).filter { $0.offset > music.state.index }.prefix(30)
        if !upcoming.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                SectionTitle("Up next")
                ForEach(Array(upcoming), id: \.element.id) { entry in
                    Button { music.jump(to: entry.offset) } label: {
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(entry.element.title).bodyText(Metrics.pick(15, tv: 24), weight: 500).foregroundStyle(Palette.text).lineLimit(1)
                                Text(entry.element.artist).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted).lineLimit(1)
                            }
                            Spacer()
                            if let ms = entry.element.durationMs {
                                Text(Format.timecode(ms: ms)).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted).monospacedDigit()
                            }
                        }
                        .padding(.vertical, 6)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(FocusRingStyle(radius: 10))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
