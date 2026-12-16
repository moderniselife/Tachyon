import SwiftUI
import TachyonKit

// An artist's or album's page for music the server doesn't have (Discover and Search open these):
// their most played songs, albums and singles, and Request for each album or single song.

/// In the library, already asked for (its status), or a Request button.
private struct MusicRequestState: View {
    @Environment(AppModel.self) private var app
    let inLibrary: Bool
    let requested: String?
    let label: String
    let what: String
    let busy: Bool
    var primary = false
    let onRequest: () -> Void

    var body: some View {
        if inLibrary {
            Text("In your library").bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(Palette.ready)
        } else if let r = requested {
            Text(MusicLogic.statusLabel(r)).bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(app.accentColor)
        } else if primary {
            Button(busy ? "Requesting\u{2026}" : label, action: onRequest)
                .buttonStyle(PrimaryButtonStyle())
                .disabled(busy)
                .accessibilityLabel("\(label): \(what)")
        } else {
            Button(busy ? "Requesting\u{2026}" : label, action: onRequest)
                .buttonStyle(SecondaryButtonStyle())
                .disabled(busy)
                .accessibilityLabel("\(label): \(what)")
        }
    }
}

private struct MusicArt: View {
    let url: String?
    let size: CGFloat
    var round = false

    var body: some View {
        ZStack {
            Palette.surface2
            if let s = url, let u = URL(string: s) { MusicCover(url: u) }
        }
        .frame(width: size, height: size)
        .clipShape(round ? AnyShape(Circle()) : AnyShape(RoundedRectangle(cornerRadius: Metrics.pick(8, tv: 12), style: .continuous)))
        .accessibilityHidden(true)
    }
}

/// One song: number, (cover,) title, album and length, then its state or Request.
private struct SongLine: View {
    @Environment(AppModel.self) private var app
    let song: MusicSong
    let n: Int
    let withAlbum: Bool
    @State private var asked: String?
    @State private var busy = false

    var body: some View {
        HStack(spacing: Metrics.pick(12, tv: 20)) {
            Text("\(n)")
                .bodyText(Metrics.pick(14, tv: 22), style: .subheadline)
                .monospacedDigit()
                .foregroundStyle(Palette.ink3)
                .frame(width: Metrics.pick(24, tv: 40), alignment: .trailing)
            if withAlbum { MusicArt(url: song.cover, size: Metrics.pick(44, tv: 72)) }
            VStack(alignment: .leading, spacing: 2) {
                Text(song.title).bodyText(Metrics.pick(15, tv: 24), weight: 600).foregroundStyle(Palette.text).lineLimit(1)
                let meta = song.meta(withAlbum: withAlbum)
                if !meta.isEmpty {
                    Text(meta).bodyText(Metrics.pick(12.5, tv: 19), style: .footnote).foregroundStyle(Palette.muted).lineLimit(1)
                }
            }
            Spacer(minLength: 8)
            MusicRequestState(inLibrary: song.inLibrary, requested: asked ?? song.requested, label: "Request", what: song.title, busy: busy) {
                Task {
                    guard let client = app.client else { return }
                    busy = true
                    defer { busy = false }
                    do { asked = try await client.requestMusic(kind: "track", mbid: song.id).status } catch { app.handle(error) }
                }
            }
        }
        .padding(.vertical, Metrics.pick(8, tv: 12))
        .overlay(alignment: .bottom) { Rectangle().fill(Color.white.opacity(0.08)).frame(height: 0.5) }
        .accessibilityElement(children: .contain)
    }
}

/// An album as a square card that opens its page.
private struct AlbumToRequestCard: View {
    let album: MusicAlbum

    private var tag: String? {
        if album.inLibrary { return "In your library" }
        return album.requested.map(MusicLogic.statusLabel)
    }

    var body: some View {
        NavigationLink(value: Route.musicAlbum(album.mbid)) {
            VStack(alignment: .leading, spacing: 6) {
                MusicArt(url: album.cover, size: Metrics.pick(140, pad: 170, tv: 220))
                    .overlay(alignment: .bottomLeading) { if let tag { CardTag(text: tag) } }
                Text(album.title).bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.text).lineLimit(1)
                Text([album.year.map(String.init), album.type == "Album" ? nil : album.type].compactMap { $0 }.joined(separator: " \u{00B7} "))
                    .bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.muted).lineLimit(1)
            }
            .frame(width: Metrics.pick(140, pad: 170, tv: 220), alignment: .leading)
        }
        .buttonStyle(FocusRingStyle(radius: 10))
        .accessibilityLabel([album.title, album.year.map(String.init), tag].compactMap { $0 }.joined(separator: ", "))
    }
}

private struct AlbumsToRequestRow: View {
    let title: String
    let albums: [MusicAlbum]

    var body: some View {
        if !albums.isEmpty {
            VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
                SectionTitle(title).padding(.horizontal, Metrics.gutter)
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                        ForEach(albums) { AlbumToRequestCard(album: $0) }
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, Metrics.pick(4, tv: 14))
                }
                .scrollClipDisabled()
            }
        }
    }
}

/// The page header: picture, name, a line about it, and its main action.
private struct MusicHeader<Action: View>: View {
    let image: String?
    let round: Bool
    let title: String
    let meta: String
    @ViewBuilder let action: () -> Action

    var body: some View {
        let stack = Metrics.isPhone
        let layout = stack ? AnyLayout(VStackLayout(alignment: .leading, spacing: 16)) : AnyLayout(HStackLayout(alignment: .bottom, spacing: 24))
        layout {
            MusicArt(url: image, size: Metrics.pick(140, pad: 180, tv: 240), round: round)
            VStack(alignment: .leading, spacing: 8) {
                Text(title)
                    .display(Metrics.pick(30, pad: 40, tv: 56), weight: 700, scaled: true)
                    .foregroundStyle(Palette.ink)
                    .accessibilityAddTraits(.isHeader)
                if !meta.isEmpty {
                    Text(meta).bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.muted)
                }
                action().padding(.top, 4)
            }
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, Metrics.pick(16, tv: 40))
    }
}

struct MusicArtistRequestView: View {
    @Environment(AppModel.self) private var app
    let mbid: String
    @State private var page = Loadable<MusicArtistPage>()
    @State private var asked: String?
    @State private var busy = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(24, tv: 40)) {
                if let p = page.value {
                    MusicHeader(image: p.artist.image, round: true, title: p.artist.name,
                                meta: (["Artist"] + [p.artist.disambiguation, p.artist.country].compactMap { $0 }).joined(separator: " \u{00B7} ")) {
                        VStack(alignment: .leading, spacing: 6) {
                            MusicRequestState(inLibrary: false, requested: asked ?? p.requested, label: "Request every album", what: p.artist.name, busy: busy, primary: true) {
                                Task {
                                    guard let client = app.client else { return }
                                    busy = true
                                    defer { busy = false }
                                    do { asked = try await client.requestMusic(kind: "artist", mbid: mbid, watch: true).status } catch { app.handle(error) }
                                }
                            }
                            if asked == nil && p.requested == nil {
                                Text("And new ones as they come out").bodyText(Metrics.pick(12.5, tv: 19)).foregroundStyle(Palette.muted)
                            }
                        }
                    }
                    if !p.songs.isEmpty {
                        VStack(alignment: .leading, spacing: Metrics.pick(4, tv: 10)) {
                            SectionTitle("Popular songs")
                            ForEach(Array(p.songs.enumerated()), id: \.element.id) { i, s in SongLine(song: s, n: i + 1, withAlbum: true) }
                        }
                        .padding(.horizontal, Metrics.gutter)
                    }
                    AlbumsToRequestRow(title: "Albums", albums: p.albums)
                    AlbumsToRequestRow(title: "Singles and EPs", albums: p.singles)
                    AlbumsToRequestRow(title: "Live, compilations and soundtracks", albums: p.otherAlbums)
                    if p.songs.isEmpty && p.albums.isEmpty && p.singles.isEmpty && p.otherAlbums.isEmpty {
                        Text("MusicBrainz lists nothing by them yet.").bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.muted)
                            .padding(.horizontal, Metrics.gutter)
                    }
                } else if let e = page.error {
                    ErrorBanner(message: e) { Task { await load() } }.padding(.top, 120)
                } else {
                    Spinner().frame(maxWidth: .infinity).padding(.top, 160)
                }
            }
            .padding(.bottom, 80)
        }
        .ambientPage()
        .navigationTitle(page.value?.artist.name ?? "")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .task { await load() }
    }

    private func load() async {
        await page.run(app: app) { try await $0.musicArtistPage(mbid) }
    }
}

struct MusicAlbumRequestView: View {
    @Environment(AppModel.self) private var app
    let mbid: String
    @State private var page = Loadable<MusicAlbumPage>()
    @State private var asked: String?
    @State private var busy = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(24, tv: 40)) {
                if let p = page.value {
                    let meta = [p.album.artist.isEmpty ? nil : p.album.artist, p.album.year.map(String.init), p.album.type.isEmpty ? nil : p.album.type,
                                p.songs.isEmpty ? nil : "\(p.songs.count) songs"].compactMap { $0 }.joined(separator: " \u{00B7} ")
                    MusicHeader(image: p.album.cover, round: false, title: p.album.title, meta: meta) {
                        MusicRequestState(inLibrary: p.album.inLibrary, requested: asked ?? p.album.requested, label: "Request album", what: p.album.title, busy: busy, primary: true) {
                            Task {
                                guard let client = app.client else { return }
                                busy = true
                                defer { busy = false }
                                do { asked = try await client.requestMusic(kind: "album", mbid: mbid).status } catch { app.handle(error) }
                            }
                        }
                    }
                    if !p.songs.isEmpty {
                        VStack(alignment: .leading, spacing: Metrics.pick(4, tv: 10)) {
                            SectionTitle("Songs")
                            ForEach(Array(p.songs.enumerated()), id: \.offset) { i, s in SongLine(song: s, n: s.position ?? i + 1, withAlbum: false) }
                        }
                        .padding(.horizontal, Metrics.gutter)
                    }
                } else if let e = page.error {
                    ErrorBanner(message: e) { Task { await load() } }.padding(.top, 120)
                } else {
                    Spinner().frame(maxWidth: .infinity).padding(.top, 160)
                }
            }
            .padding(.bottom, 80)
        }
        .ambientPage()
        .navigationTitle(page.value?.album.title ?? "")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .task { await load() }
    }

    private func load() async {
        await page.run(app: app) { try await $0.musicAlbumPage(mbid) }
    }
}
