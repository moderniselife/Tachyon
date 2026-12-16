import SwiftUI
import TachyonKit

/// "For you" in Music: rows of album picks, and artists like yours to request.
struct MusicPicksSection: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    let tileWidth: CGFloat
    @State private var picks: MusicPicks?
    @State private var failed: String?
    @State private var asked: [String: String] = [:]

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 36)) {
            if let failed {
                ErrorBanner(message: failed) { Task { await load() } }
            } else if let picks {
                if picks.rows.isEmpty {
                    Text("Play some music and picks for you will show up here.")
                        .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                        .padding(.horizontal, Metrics.gutter)
                }
                ForEach(picks.rows) { row in
                    VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
                        SectionTitle(row.title).padding(.horizontal, Metrics.gutter)
                        ScrollView(.horizontal, showsIndicators: false) {
                            LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                                ForEach(row.items) { album in
                                    NavigationLink(value: Route.album(album.id)) { AlbumTile(album: album, width: tileWidth) }
                                        .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                                }
                            }
                            .padding(.horizontal, Metrics.gutter)
                            .padding(.vertical, 12)
                        }
                        .scrollClipDisabled()
                    }
                }
                if !picks.suggestedArtists.isEmpty {
                    SectionTitle("Artists you might like").padding(.horizontal, Metrics.gutter)
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                            ForEach(picks.suggestedArtists) { s in
                                VStack(alignment: .leading, spacing: 8) {
                                    Text(s.name).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline)
                                        .foregroundStyle(Palette.text).lineLimit(2)
                                    if let st = asked[s.mbid] {
                                        Text(MusicLogic.statusLabel(st)).bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(accent)
                                    } else {
                                        Button { Task { await request(s.mbid) } } label: { Text("Request their albums") }
                                            .buttonStyle(SecondaryButtonStyle())
                                    }
                                }
                                .frame(width: Metrics.pick(200, tv: 320), alignment: .leading)
                                .padding(Metrics.pick(12, tv: 20))
                                .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
                            }
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, 12)
                    }
                    .scrollClipDisabled()
                }
            } else {
                Spinner()
            }
        }
        .task(id: app.refreshToken) { await load() }
    }

    private func load() async {
        guard let client = app.client else { return }
        do {
            picks = try await client.musicPicks()
            failed = nil
        } catch {
            failed = error.localizedDescription
        }
    }

    private func request(_ mbid: String) async {
        guard let client = app.client else { return }
        if let r = try? await client.requestMusic(kind: "artist", mbid: mbid, watch: true) {
            asked[mbid] = r.status
        }
    }
}

/// Book picks: more by your authors, next in your series, and books by them to request.
struct BookPicksSection: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    let tile: CGFloat
    /// Apple TV shows audiobooks only (no reader there).
    var audiobooksOnly = false
    /// "audiobook" or "ebook" to show one form only (Discover's switches); nil shows both.
    var kind: String?
    @State private var picks: BookPicks?
    @State private var asked: [String: String] = [:]

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 36)) {
            if let picks {
                ForEach(picks.rows.filter { $0.id != "books-added" }) { row in
                    let items = audiobooksOnly ? row.items.filter { $0.kind == .audiobook } : row.items
                    if !items.isEmpty {
                        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
                            SectionTitle(row.title).padding(.horizontal, Metrics.gutter)
                            ScrollView(.horizontal, showsIndicators: false) {
                                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                                    ForEach(items) { b in
                                        NavigationLink(value: Route.book(b.id)) { BookTile(book: b, width: tile) }
                                            .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                                    }
                                }
                                .padding(.horizontal, Metrics.gutter)
                                .padding(.vertical, 12)
                            }
                            .scrollClipDisabled()
                        }
                    }
                }
                if !picks.suggestedBooks.isEmpty {
                    SectionTitle("More by authors you read").padding(.horizontal, Metrics.gutter)
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                            ForEach(picks.suggestedBooks) { b in suggestion(b) }
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, 12)
                    }
                    .scrollClipDisabled()
                }
            }
        }
        .task(id: "\(app.refreshToken)|\(kind ?? "")") {
            picks = try? await app.client?.bookPicks(kind: kind)
        }
    }

    private var requestKinds: [String] {
        if let kind { return [kind] }
        return audiobooksOnly ? ["audiobook"] : ["audiobook", "ebook"]
    }

    private func suggestion(_ b: BookHit) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(b.title).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(2)
            Text(b.meta).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
            HStack(spacing: 8) {
                ForEach(requestKinds, id: \.self) { kind in
                    if let st = asked["\(b.work)-\(kind)"] {
                        Text("\(BookLogic.kindLabel(kind)): \(MusicLogic.statusLabel(st))")
                            .bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .caption1).foregroundStyle(accent)
                    } else {
                        Button { Task { await request(b.work, kind) } } label: { Text(BookLogic.kindLabel(kind)) }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                }
            }
        }
        .frame(width: Metrics.pick(220, tv: 360), alignment: .leading)
        .padding(Metrics.pick(12, tv: 20))
        .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
    }

    private func request(_ work: String, _ kind: String) async {
        guard let client = app.client else { return }
        if let r = try? await client.requestBook(kind: kind, work: work) {
            asked["\(work)-\(kind)"] = r.status
        }
    }
}


/// Discover's page for music, audiobooks or e-books: genre chips, tonight's pick, rows, and things to request.
struct MediaDiscoverView: View {
    enum Media: String { case music, audiobook, ebook }
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    let media: Media
    @State private var genre: String?
    @State private var pick = 0
    private struct Shelf: Identifiable {
        let id: String
        let title: String
        var albums: [AlbumCard] = []
        var books: [BookCard] = []
    }
    private struct Hero {
        var album: AlbumCard?
        var book: BookCard?
        let reason: String
    }
    @State private var rows: [Shelf] = []
    @State private var genres: [PicksGenre] = []
    @State private var hero: Hero?
    @State private var empty: PicksEmpty?
    @State private var artists: [SuggestedArtist] = []
    @State private var books: [BookHit] = []
    @State private var suggestedTitle: String?
    @State private var loaded = false
    @State private var failed: String?
    @State private var asked: [String: String] = [:]
    /// Things to request, with pictures, placed among the rows (newer servers). When set, the
    /// older text-card suggestions aren't shown.
    @State private var wanted: [PickRequestRow]?

    private var tileWidth: CGFloat { media == .music ? Metrics.pick(140, pad: 170, tv: 260) : Metrics.posterWidth }

    /// The rows to request that sit after library row `n` (and, after the last row, any placed past it).
    private func wanted(after n: Int) -> [PickRequestRow] {
        (wanted ?? []).filter { $0.after == n || (n == rows.count && n > 0 && $0.after > rows.count) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 36)) {
            if !genres.isEmpty { chips }
            if let failed, !loaded {
                ErrorBanner(message: failed) { Task { await load() } }
            } else if !loaded {
                Spinner().frame(maxWidth: .infinity).padding(.vertical, 40)
            }
            if let empty {
                VStack(alignment: .leading, spacing: 6) {
                    Text(empty.title).bodyText(Metrics.pick(16, tv: 26), weight: 600, style: .headline).foregroundStyle(Palette.text)
                    Text(empty.message).bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.muted)
                }
                .padding(Metrics.pick(14, tv: 24))
                .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
                .padding(.horizontal, Metrics.gutter)
            }
            if let hero { heroCard(hero) }
            ForEach(wanted(after: 0)) { wantedRow($0) }
            ForEach(Array(rows.enumerated()), id: \.element.id) { i, row in
                VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
                    SectionTitle(row.title).padding(.horizontal, Metrics.gutter)
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                            ForEach(row.albums) { a in
                                NavigationLink(value: Route.album(a.id)) { AlbumTile(album: a, width: tileWidth) }
                                    .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                            }
                            ForEach(row.books) { b in
                                NavigationLink(value: Route.book(b.id)) { BookTile(book: b, width: tileWidth) }
                                    .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                            }
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, 12)
                    }
                    .scrollClipDisabled()
                }
                ForEach(wanted(after: i + 1)) { wantedRow($0) }
            }
            if wanted == nil, !artists.isEmpty {
                SectionTitle(suggestedTitle ?? "Artists you might like").padding(.horizontal, Metrics.gutter)
                suggestions {
                    ForEach(artists) { s in
                        card {
                            Text(s.name).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(2)
                            if let st = asked[s.mbid] {
                                Text(MusicLogic.statusLabel(st)).bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(accent)
                            } else {
                                Button { Task { await requestArtist(s.mbid) } } label: { Text("Request their albums") }
                                    .buttonStyle(SecondaryButtonStyle())
                            }
                        }
                    }
                }
            }
            if wanted == nil, !books.isEmpty {
                SectionTitle(suggestedTitle ?? "More by authors you read").padding(.horizontal, Metrics.gutter)
                suggestions {
                    ForEach(books) { b in
                        card {
                            Text(b.title).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(2)
                            Text(b.meta).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
                            ForEach(requestKinds, id: \.self) { kind in
                                if let st = asked["\(b.work)-\(kind)"] {
                                    Text("\(BookLogic.kindLabel(kind)): \(MusicLogic.statusLabel(st))")
                                        .bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .caption1).foregroundStyle(accent)
                                } else {
                                    Button { Task { await requestBook(b.work, kind) } } label: { Text(BookLogic.kindLabel(kind)) }
                                        .buttonStyle(SecondaryButtonStyle())
                                }
                            }
                        }
                    }
                }
            }
        }
        .task(id: "\(media.rawValue)|\(genre ?? "")|\(pick)|\(app.refreshToken)") { await load() }
    }

    private var requestKinds: [String] { media == .music ? [] : [media.rawValue] }

    /// A row of artists or books the server doesn't have: pictures, each with a Request button
    /// under it (tapping the picture never sends a request).
    private func wantedRow(_ row: PickRequestRow) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
            SectionTitle(row.title).padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(row.items) { wantedCard($0) }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 12)
            }
            .scrollClipDisabled()
        }
    }

    private func wantedCard(_ item: PickRequest) -> some View {
        let artist = item.kind == "artist"
        let width = tileWidth
        let key = artist ? item.id : "\(item.id)-\(media.rawValue)"
        return VStack(alignment: .leading, spacing: 6) {
            if artist {
                // an artist's picture and name open their page: songs, albums and singles to request
                NavigationLink(value: Route.musicArtist(item.id)) {
                    VStack(alignment: .leading, spacing: 6) {
                        WantedPicture(url: item.image.flatMap(URL.init(string:)), title: item.title, round: true)
                            .frame(width: width, height: width)
                        Text(item.title).bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.text).lineLimit(1)
                    }
                }
                .buttonStyle(FocusRingStyle(radius: width / 2))
                .accessibilityLabel("\(item.title): songs and albums")
            } else {
                WantedPicture(url: item.image.flatMap(URL.init(string:)), title: item.title, round: false)
                    .frame(width: width, height: width * 1.5)
                Text(item.title).bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.text).lineLimit(1)
            }
            if let sub = item.subtitle {
                Text(sub).bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.muted).lineLimit(1)
            }
            if let st = asked[key] ?? item.requested {
                Text(MusicLogic.statusLabel(st)).bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .footnote).foregroundStyle(accent)
            } else {
                Button {
                    Task { if artist { await requestArtist(item.id) } else { await requestBook(item.id, media.rawValue) } }
                } label: {
                    // the page already says which (Music, Audiobooks or E-books)
                    Text("Request").lineLimit(1)
                }
                .buttonStyle(SecondaryButtonStyle())
                .accessibilityLabel(artist ? "Request their albums: \(item.title)" : "Request the \(media == .ebook ? "e-book" : "audiobook"): \(item.title)")
            }
        }
        .frame(width: width, alignment: .leading)
    }

    private var chips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                Button { choose(nil) } label: { Chip(label: "For you", selected: genre == nil) }
                    .buttonStyle(FocusRingStyle(radius: 30))
                ForEach(genres) { g in
                    Button { choose(g.id) } label: { Chip(label: g.name, selected: genre == g.id) }
                        .buttonStyle(FocusRingStyle(radius: 30))
                }
                Button {
                    if let g = genres.randomElement() { genre = g.id }
                    pick = Int.random(in: 0..<12)
                } label: {
                    Label("Surprise me", systemImage: "shuffle")
                        .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
                        .foregroundStyle(Palette.soft)
                        .padding(.horizontal, Metrics.pick(14, tv: 26))
                        .frame(minHeight: Metrics.pick(34, tv: 56))
                        .glassSurface(shape: Capsule(), weight: .thin)
                }
                .buttonStyle(FocusRingStyle(radius: 30))
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 8)
        }
        .scrollClipDisabled()
    }

    private func heroCard(_ h: Hero) -> some View {
        HStack(alignment: .center, spacing: Metrics.pick(14, tv: 30)) {
            if let a = h.album {
                NavigationLink(value: Route.album(a.id)) { AlbumTile(album: a, width: Metrics.pick(120, pad: 160, tv: 260)) }
                    .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
            } else if let b = h.book {
                NavigationLink(value: Route.book(b.id)) { BookTile(book: b, width: Metrics.pick(110, pad: 150, tv: 240)) }
                    .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
            }
            VStack(alignment: .leading, spacing: 8) {
                Text("Tonight\u{2019}s pick").bodyText(Metrics.pick(12, tv: 20), weight: 600).foregroundStyle(Palette.muted)
                HStack(spacing: 6) {
                    Circle().fill(accent).frame(width: 6, height: 6)
                    Text(h.reason).lineLimit(2)
                }
                .bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.soft)
                Button { pick += 1 } label: { Label("Something else", systemImage: "shuffle") }
                    .buttonStyle(SecondaryButtonStyle())
            }
            Spacer(minLength: 0)
        }
        .padding(Metrics.pick(12, tv: 24))
        .glassSurface(shape: RoundedRectangle(cornerRadius: 18, style: .continuous), weight: .thick)
        .padding(.horizontal, Metrics.gutter)
    }

    private func suggestions<C: View>(@ViewBuilder _ content: () -> C) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) { content() }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 12)
        }
        .scrollClipDisabled()
    }

    private func card<C: View>(@ViewBuilder _ content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 8) { content() }
            .frame(width: Metrics.pick(220, tv: 360), alignment: .leading)
            .padding(Metrics.pick(12, tv: 20))
            .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
    }

    private func choose(_ g: String?) {
        genre = g
        pick = 0
    }

    private func load() async {
        guard let client = app.client else { return }
        do {
            if media == .music {
                let p = try await client.musicPicks(genre: genre, pick: pick)
                rows = p.rows.map { Shelf(id: $0.id, title: $0.title, albums: $0.items) }
                genres = p.genres ?? []
                hero = p.pick.map { Hero(album: $0.item, reason: $0.reason) }
                empty = p.empty
                artists = p.suggestedArtists
                books = []
                suggestedTitle = p.suggestedTitle
                wanted = p.requestRows
            } else {
                let p = try await client.bookPicks(kind: media.rawValue, genre: genre, pick: pick)
                rows = p.rows.map { Shelf(id: $0.id, title: $0.title, books: $0.items) }
                genres = p.genres ?? []
                hero = p.pick.map { Hero(book: $0.item, reason: $0.reason) }
                empty = p.empty
                artists = []
                books = p.suggestedBooks
                suggestedTitle = p.suggestedTitle
                wanted = p.requestRows
            }
            if Task.isCancelled { return }
            loaded = true
            failed = nil
        } catch {
            if Task.isCancelled { return }
            failed = error.localizedDescription
        }
    }

    private func requestArtist(_ mbid: String) async {
        guard let client = app.client else { return }
        if let r = try? await client.requestMusic(kind: "artist", mbid: mbid, watch: true) { asked[mbid] = r.status }
    }

    private func requestBook(_ work: String, _ kind: String) async {
        guard let client = app.client else { return }
        if let r = try? await client.requestBook(kind: kind, work: work) { asked["\(work)-\(kind)"] = r.status }
    }
}

/// The picture of something to request: an artist's photo (round) or a book's cover, with its
/// name on a plain tile when there is none.
private struct WantedPicture: View {
    let url: URL?
    let title: String
    let round: Bool
    @State private var loaded = false

    var body: some View {
        Palette.fill
            .overlay { if let url { CachedImage(url: url, loaded: $loaded) } }
            .overlay {
                if url == nil {
                    Text(title).bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.ink2)
                        .multilineTextAlignment(.center).padding(10)
                }
            }
            .clipShape(round ? AnyShape(Circle()) : AnyShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous)))
            .accessibilityHidden(true)
    }
}
