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
                        ForEach(results) { item in
                            NavigationLink(value: Route.title(item.id)) {
                                PosterCard(card: .title(item))
                            }
                            .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                        }
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, 12)
                    if !outside.isEmpty { outsideResults }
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

    /// Music chip: what the library has, then what can be requested.
    private var musicResults: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 22)) {
            if let m = music {
                if m.artists.isEmpty && m.albums.isEmpty && !searching {
                    Text("No music on the server matches \u{201C}\(trimmed)\u{201D}.")
                        .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                }
                ForEach(m.artists) { a in
                    NavigationLink(value: Route.artist(a.id)) {
                        HStack(spacing: 12) {
                            Image(systemName: "music.mic").foregroundStyle(Palette.muted).accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(a.name).bodyText(Metrics.pick(15, tv: 24), weight: 600).foregroundStyle(Palette.text)
                                Text(a.meta).bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.muted)
                            }
                            Spacer()
                        }
                        .padding(.vertical, 4)
                    }
                    .buttonStyle(FocusRingStyle(radius: 12))
                }
                if !m.albums.isEmpty {
                    LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
                        ForEach(m.albums) { album in
                            NavigationLink(value: Route.album(album.id)) { AlbumTile(album: album, width: tileWidth) }
                                .buttonStyle(FocusRingStyle(radius: Radius.poster))
                        }
                    }
                }
            }
            if app.requestsStatus?.music == true {
                MusicRequestsSection(query: trimmed, resultsOnly: true)
            }
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.vertical, 12)
    }

    /// Audiobooks or E-books chip: the library's books of that form, then what can be requested.
    private var bookResults: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 22)) {
            if books.isEmpty && !searching {
                Text("No \(shownKind == .audiobook ? "audiobooks" : "e-books") on the server match \u{201C}\(trimmed)\u{201D}.")
                    .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
            }
            if !books.isEmpty {
                LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
                    ForEach(books) { b in
                        NavigationLink(value: Route.book(b.id)) { BookTile(book: b, width: tileWidth) }
                            .buttonStyle(FocusRingStyle(radius: Radius.poster))
                    }
                }
            }
            if app.requestsStatus?.books == true {
                BookRequestsSection(query: trimmed, only: shownKind.rawValue).id(shownKind)
            }
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.vertical, 12)
    }

    /// Not in the library: what TMDB has by that name, each opening its own page to request it or watch its trailer.
    private var outsideResults: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            Text("Not in the library").bodyText(Metrics.pick(20, tv: 32), weight: 700, style: .title3).foregroundStyle(Palette.text)
                .padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(outside) { h in
                        NavigationLink(value: Route.tmdbTitle(mediaType: h.mediaType, tmdbId: h.tmdbId)) { OutsidePoster(hit: h) }
                            .buttonStyle(FocusRingStyle(radius: Radius.poster))
                            .accessibilityLabel("\(h.title)\(h.year.map { ", \($0)" } ?? ""), not in the library")
                    }
                }
                .padding(.horizontal, Metrics.gutter)
            }
            .scrollClipDisabled()
        }
        .padding(.bottom, 12)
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
            searching = false
            error = nil
            return
        }
        // Debounce: the task is cancelled and restarted on every keystroke.
        try? await Task.sleep(nanoseconds: 300_000_000)
        if Task.isCancelled { return }
        searching = true
        // Music, audiobooks and e-books search their own libraries (requests come from the
        // sections below the results).
        switch shownKind {
        case .music:
            do {
                let m = try await client.searchLibraryMusic(q)
                if Task.isCancelled { return }
                music = m
                error = nil
            } catch {
                if Task.isCancelled { return }
                self.error = error.localizedDescription
            }
            searching = false
            return
        case .audiobook, .ebook:
            do {
                let page = try await client.books(kind: shownKind == .audiobook ? .audiobook : .ebook, query: q)
                if Task.isCancelled { return }
                books = page.items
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
        self.init(title: hit.title, year: hit.year, poster: hit.poster,
                  requested: ["pending", "processing", "partial"].contains(hit.status))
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
                .overlay(alignment: .bottomLeading) {
                    Text(requested ? "Requested" : "Request")
                        .bodyText(Metrics.pick(10, tv: 16), weight: 600, style: .caption2)
                        .foregroundStyle(Palette.ink)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Palette.night.opacity(0.78), in: Capsule())
                        .padding(6)
                }
                .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
            Text(title).bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.text).lineLimit(1)
            if let y = year { Text(String(y)).bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.muted) }
        }
        .frame(width: Metrics.posterWidth, alignment: .leading)
    }
}
