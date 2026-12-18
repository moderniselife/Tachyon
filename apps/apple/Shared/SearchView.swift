import SwiftUI
import TachyonKit

struct SearchView: View {
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var results: [TitleCard] = []
    @State private var channels: [Channel] = []
    @State private var channelTotal = 0
    /// Matches the library doesn't have (TMDB, through Requests): open one to request it.
    @State private var outside: [RequestHit] = []
    @State private var searching = false
    @State private var error: String?
    @FocusState private var fieldFocused: Bool
    /// What it looks through (the chips above Discover and the results).
    @State private var kind: SearchKind = .video
    /// Music chip: the library's artists and albums. Book chips: the library's books of that form.
    @State private var music: LibraryMusicSearch?
    @State private var books: [BookCard] = []
    /// What the Music and book chips can request, mixed into the same lists as the library's.
    @State private var askMusic: MusicSearchResult?
    @State private var askBooks: [BookHit] = []
    @State private var askedBooks: [String: String] = [:]

    private var kinds: [(SearchKind, String)] { SearchKind.available(app) }
    private var shownKind: SearchKind { kinds.contains { $0.0 == kind } ? kind : .video }
    private var trimmed: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: Metrics.posterWidth), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                SearchKindChips(kinds: kinds, kind: $kind)
                if let error {
                    ErrorBanner(message: error)
                } else if query.trimmingCharacters(in: .whitespaces).isEmpty {
                    DiscoverView(kind: shownKind)
                } else if shownKind == .music {
                    musicResults
                } else if shownKind == .audiobook || shownKind == .ebook {
                    bookResults
                } else if results.isEmpty && channels.isEmpty && outside.isEmpty && !searching {
                    VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 20)) {
                        Text("No results for \u{201C}\(query)\u{201D}.")
                            .bodyText(Metrics.pick(15, tv: 24))
                            .foregroundStyle(Palette.muted)
                        if app.requestsEnabled {
                            NavigationLink(value: Route.requests(query.trimmingCharacters(in: .whitespacesAndNewlines))) {
                                Label("Request it", systemImage: "tray.and.arrow.down")
                            }
                            .buttonStyle(PrimaryButtonStyle())
                            .accessibilityHint("Ask for this title through Seerr")
                        }
                    }
                    .padding(.horizontal, Metrics.gutter)
                } else {
                    LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
                        // The library's titles and the ones that can only be requested, best match first.
                        ForEach(Array(SearchMix.titles(library: results, requestable: outside, query: trimmed).enumerated()), id: \.offset) { _, entry in
                            switch entry {
                            case .library(let item):
                                NavigationLink(value: Route.title(item.id)) {
                                    PosterCard(card: .title(item), pill: .play)
                                }
                                .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                            case .request(let h):
                                NavigationLink(value: Route.tmdbTitle(mediaType: h.mediaType, tmdbId: h.tmdbId)) { OutsidePoster(hit: h) }
                                    .buttonStyle(FocusRingStyle(radius: Radius.poster))
                                    .accessibilityLabel("\(h.title)\(h.year.map { ", \($0)" } ?? ""), \(OutsidePoster.isRequested(h) ? "requested" : "not in the library, request it")")
                            }
                        }
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, 12)
                    if !channels.isEmpty { liveResults }
                }
            }
            .padding(.bottom, 40)
        }
        // The search field stays pinned at the top while Discover or the results scroll under it.
        .safeAreaInset(edge: .top, spacing: 0) {
            searchField
        }
        #if os(iOS)
        .scrollDismissesKeyboard(.interactively)
        #endif
        .ambientPage()
        .task(id: "\(shownKind.rawValue)|\(query)") { await search() }
    }

    private var tileWidth: CGFloat { Metrics.posterWidth }

    /// Music chip: the library's artists and albums mixed with the ones that can be requested.
    private var musicResults: some View {
        let artists = SearchMix.artists(library: music?.artists ?? [], requestable: askMusic?.artists ?? [], query: trimmed)
        let albums = SearchMix.albums(library: music?.albums ?? [], requestable: askMusic?.albums ?? [], query: trimmed)
        return VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 22)) {
            if music != nil, artists.isEmpty, albums.isEmpty, !searching {
                Text("No music matches \u{201C}\(trimmed)\u{201D}.")
                    .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
            }
            ForEach(Array(artists.enumerated()), id: \.offset) { _, entry in
                switch entry {
                case .library(let a):
                    NavigationLink(value: Route.artist(a.id)) { artistRow(name: a.name, meta: a.meta, pill: .play) }
                        .buttonStyle(FocusRingStyle(radius: 12))
                        .accessibilityLabel("\(a.name), in the library")
                case .request(let a):
                    let pill = SearchPill.forRequest(status: a.requested)
                    NavigationLink(value: Route.musicArtist(a.mbid)) {
                        artistRow(name: a.name, meta: (["Artist"] + [a.disambiguation, a.country].compactMap { $0 }).joined(separator: " \u{00B7} "), pill: pill)
                    }
                    .buttonStyle(FocusRingStyle(radius: 12))
                    .accessibilityLabel("\(a.name), \(pill == .requested ? "requested" : "not in the library, request it")")
                }
            }
            if !albums.isEmpty {
                LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
                    ForEach(Array(albums.enumerated()), id: \.offset) { _, entry in
                        switch entry {
                        case .library(let album):
                            NavigationLink(value: Route.album(album.id)) { AlbumTile(album: album, width: tileWidth, pill: .play) }
                                .buttonStyle(FocusRingStyle(radius: Radius.poster))
                        case .request(let a):
                            let pill = SearchPill.forRequest(status: a.requested)
                            NavigationLink(value: Route.musicAlbum(a.mbid)) {
                                RequestCoverTile(title: a.title, subtitle: a.artist, cover: a.cover, pill: pill, width: tileWidth, square: true)
                            }
                            .buttonStyle(FocusRingStyle(radius: Radius.poster))
                            .accessibilityLabel("\(a.title) by \(a.artist), \(pill == .requested ? "requested" : "not in the library, request it")")
                        }
                    }
                }
            }
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.vertical, 12)
    }

    private func artistRow(name: String, meta: String, pill: SearchPill) -> some View {
        HStack(spacing: 12) {
            Image(systemName: "music.mic").foregroundStyle(Palette.muted).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(name).bodyText(Metrics.pick(15, tv: 24), weight: 600).foregroundStyle(Palette.text)
                Text(meta).bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.muted)
            }
            Spacer()
            SearchPillView(pill: pill)
        }
        .padding(.vertical, 4)
    }

    /// Audiobooks or E-books chip: the library's books mixed with the ones that can be requested.
    private var bookResults: some View {
        let entries = SearchMix.books(library: books, requestable: askBooks, query: trimmed)
        return VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 22)) {
            if entries.isEmpty && !searching {
                Text("No \(shownKind == .audiobook ? "audiobooks" : "e-books") match \u{201C}\(trimmed)\u{201D}.")
                    .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
            }
            if !entries.isEmpty {
                LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
                    ForEach(Array(entries.enumerated()), id: \.offset) { _, entry in
                        switch entry {
                        case .library(let b):
                            NavigationLink(value: Route.book(b.id)) { BookTile(book: b, width: tileWidth, pill: .play) }
                                .buttonStyle(FocusRingStyle(radius: Radius.poster))
                        case .request(let b):
                            let state = askedBooks["\(shownKind.rawValue)-\(b.work)"] ?? b.requested
                            let pill = SearchPill.forRequest(status: state)
                            Button { Task { await requestBook(b) } } label: {
                                RequestCoverTile(title: b.title, subtitle: b.author ?? "", cover: b.cover, pill: pill, width: tileWidth, square: false)
                            }
                            .buttonStyle(FocusRingStyle(radius: Radius.poster))
                            .disabled(pill == .requested)
                            .accessibilityLabel("\(b.title)\(b.author.map { ", \($0)" } ?? ""), \(pill == .requested ? "requested" : "not in the library, request it")")
                        }
                    }
                }
            }
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.vertical, 12)
    }

    private func requestBook(_ b: BookHit) async {
        guard let client = app.client else { return }
        let key = "\(shownKind.rawValue)-\(b.work)"
        do {
            askedBooks[key] = try await client.requestBook(kind: shownKind.rawValue, work: b.work).status
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Live TV channels matching the search, under the titles.
    private var liveResults: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
            HStack(alignment: .firstTextBaseline) {
                Text("Live TV").bodyText(Metrics.pick(20, tv: 32), weight: 700, style: .title3).foregroundStyle(Palette.text)
                Spacer()
                if channelTotal > channels.count {
                    Text("\(channelTotal) channels").bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                }
            }
            ForEach(channels) { c in
                Button { app.playLive(c.id) } label: { ChannelRow(channel: c) }
                    .buttonStyle(FocusRingStyle(radius: 14))
            }
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.bottom, 12)
    }

    private var placeholder: String {
        switch shownKind {
        case .video: return "Search titles"
        case .music: return "Search artists and albums"
        case .audiobook: return "Search audiobooks and authors"
        case .ebook: return "Search e-books and authors"
        }
    }

    private var searchField: some View {
            HStack(spacing: 12) {
                Image(systemName: "magnifyingglass")
                    .foregroundStyle(Palette.muted)
                    .accessibilityHidden(true)
                TextField(placeholder, text: $query)
                    .bodyText(Metrics.pick(17, tv: 28))
                    .foregroundStyle(Palette.text)
                    .focused($fieldFocused)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.search)
                    #endif
                    .accessibilityLabel("Search")
                if searching { ProgressView().tint(Palette.muted) }
            }
            .padding(.horizontal, Metrics.pick(14, tv: 24))
            .padding(.vertical, Metrics.pick(12, tv: 18))
            .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 18), style: .continuous), weight: .regular)
            .frame(maxWidth: Metrics.isTV ? 1400 : .infinity, alignment: .leading)
            .padding(.horizontal, Metrics.gutter)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, Metrics.pick(8, tv: 12))
            .padding(.bottom, Metrics.pick(8, tv: 12))
    }

    private func search() async {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty, let client = app.client else {
            results = []
            outside = []
            channels = []
            channelTotal = 0
            music = nil
            books = []
            askMusic = nil
            askBooks = []
            searching = false
            error = nil
            return
        }
        // Debounce: the task is cancelled and restarted on every keystroke.
        try? await Task.sleep(nanoseconds: 300_000_000)
        if Task.isCancelled { return }
        searching = true
        // Music, audiobooks and e-books search their own libraries and, beside it, what can be requested.
        switch shownKind {
        case .music:
            do {
                let musicOn = app.requestsStatus?.music == true
                async let ask: MusicSearchResult? = musicOn ? (try? await client.musicSearch(q)) : nil
                let m = try await client.searchLibraryMusic(q)
                let a = await ask
                if Task.isCancelled { return }
                music = m
                askMusic = a
                error = nil
            } catch {
                if Task.isCancelled { return }
                self.error = error.localizedDescription
            }
            searching = false
            return
        case .audiobook, .ebook:
            do {
                let kindName = shownKind.rawValue
                let booksOn = app.requestsStatus?.books == true
                async let ask: BookSearchResult? = booksOn ? (try? await client.bookSearch(q, kind: kindName)) : nil
                let page = try await client.books(kind: shownKind == .audiobook ? .audiobook : .ebook, query: q)
                let a = await ask
                if Task.isCancelled { return }
                books = page.items
                askBooks = a?.books ?? []
                error = nil
            } catch {
                if Task.isCancelled { return }
                self.error = error.localizedDescription
            }
            searching = false
            return
        case .video:
            break
        }
        do {
            let liveOn = app.liveTVEnabled
            async let live: (items: [Channel], total: Int)? = liveOn
                ? (try? await client.channels(ChannelFilter(query: q), offset: 0, limit: 8))
                : nil
            let reqOn = app.requestsEnabled
            async let tmdb: [RequestHit]? = reqOn ? (try? await client.requestSearch(q)) : nil
            let r = try await client.search(q)
            let l = await live
            let o = await tmdb
            if Task.isCancelled { return }
            results = r
            channels = l?.items ?? []
            channelTotal = l?.total ?? 0
            outside = (o ?? []).filter { $0.titleId == nil }
            error = nil
        } catch {
            if Task.isCancelled { return }
            self.error = error.localizedDescription
            app.handle(error)
        }
        searching = false
    }
}

/// A title the server doesn't have: its poster with a "Request" (or "Requested") label. Search
/// results and Discover's rows to request.
struct OutsidePoster: View {
    let title: String
    let year: Int?
    let poster: String?
    let requested: Bool
    @State private var loaded = false

    init(title: String, year: Int?, poster: String?, requested: Bool) {
        self.title = title
        self.year = year
        self.poster = poster
        self.requested = requested
    }

    init(hit: RequestHit) {
        self.init(title: hit.title, year: hit.year, poster: hit.poster, requested: Self.isRequested(hit))
    }

    /// Someone has asked for it (or part of it is here and the rest was asked for).
    static func isRequested(_ hit: RequestHit) -> Bool {
        SearchPill.forRequest(status: hit.status) == .requested || hit.status == "partial"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Palette.fill
                .frame(width: Metrics.posterWidth, height: Metrics.posterHeight)
                .overlay { CachedImage(url: poster.flatMap(URL.init(string:)), loaded: $loaded) }
                .overlay {
                    if poster == nil {
                        Text(title).bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.ink2)
                            .multilineTextAlignment(.center).padding(10)
                    }
                }
                .searchPill(requested ? SearchPill.requested : SearchPill.request)
                .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
            Text(title).bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.text).lineLimit(1)
            if let y = year { Text(String(y)).bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.muted) }
        }
        .frame(width: Metrics.posterWidth, alignment: .leading)
    }
}

/// A cover of something that can only be requested (an album or a book), with its Request pill.
struct RequestCoverTile: View {
    let title: String
    let subtitle: String
    let cover: String?
    let pill: SearchPill
    let width: CGFloat
    /// Albums are square, books are 2:3.
    let square: Bool
    @State private var loaded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Palette.fill
                .frame(width: width, height: square ? width : width * 1.5)
                .overlay { CachedImage(url: cover.flatMap { $0.isEmpty ? nil : URL(string: $0) }, loaded: $loaded) }
                .overlay {
                    if !loaded {
                        Text(title).bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.ink2)
                            .multilineTextAlignment(.center).padding(10)
                    }
                }
                .searchPill(pill)
                .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius))
            Text(title).bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(Palette.text).lineLimit(1)
                .frame(width: width, alignment: .leading)
            if !subtitle.isEmpty {
                Text(subtitle).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted).lineLimit(1)
                    .frame(width: width, alignment: .leading)
            }
        }
        .frame(width: width, alignment: .leading)
    }
}
