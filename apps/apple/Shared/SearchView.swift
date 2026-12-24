import SwiftUI
import TachyonKit

struct SearchView: View {
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var results: [TitleCard] = []
    /// Matches in a category this profile hid: folded at the very bottom until opened.
    @State private var hiddenResults: [TitleCard] = []
    @State private var showHidden = false
    @State private var channels: [Channel] = []
    @State private var channelTotal = 0
    /// Matches the library doesn't have (TMDB, through Requests): open one to request it.
    @State private var outside: [RequestHit] = []
    @State private var searching = false
    @State private var error: String?
    @FocusState private var fieldFocused: Bool
    /// What it looks through (the chips above Discover and the results).
    @State private var kind: SearchKind = .video
    /// Category pills under the chips: only titles in all of them (the library's, not TMDB's).
    @State private var categories: [String] = []
    @State private var matchAny = false
    /// Music chip: the library's artists and albums. Book chips: the library's books of that form.
    @State private var music: LibraryMusicSearch?
    @State private var books: [BookCard] = []
    /// What the Music and book chips can request, mixed into the same lists as the library's.
    @State private var askMusic: MusicSearchResult?
    @State private var askBooks: [BookHit] = []
    @State private var askedBooks: [String: String] = [:]
    /// Requests sent from the chips ("title-movie-1", "album-<mbid>"), the ones on their way, and why one failed.
    @State private var askedKeys: Set<String> = []
    @State private var busyKeys: Set<String> = []
    @State private var requestError: String?
    /// A page a chip opens when it can't act in place (a show's seasons, an artist's albums, a book).
    @State private var goto: Route?

    /// Profiles that may not request get no "Request" chip.
    private var canRequest: Bool { app.requestsStatus?.canRequest ?? true }
    private func askPill(_ requested: Bool) -> SearchPill? { requested ? .requested : (canRequest ? .request : nil) }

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
                    .searchFocusSection()
                if shownKind == .video {
                    CategoryPickerRow(kind: "all", selected: $categories, matchAny: $matchAny)
                        .searchFocusSection()
                }
                if let requestError {
                    Text(requestError).bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted).padding(.horizontal, Metrics.gutter).accessibilityAddTraits(.isStaticText)
                }
                // One focus section for everything under the chips: Down from any chip (not only the first,
                // which sits above the first card) lands on the nearest card instead of going nowhere.
                VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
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
                                SearchChipCell(pill: .play, label: "Play \(item.title)", posterHeight: Metrics.posterHeight, action: { Task { await playTitle(item) } }) {
                                    NavigationLink(value: Route.title(item.id)) {
                                        PosterCard(card: .title(item), pill: .play)
                                    }
                                    .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                                }
                            case .request(let h):
                                let key = "title-\(h.mediaType)-\(h.tmdbId)"
                                let requested = OutsidePoster.isRequested(h) || askedKeys.contains(key)
                                SearchChipCell(
                                    pill: askPill(requested), label: "Request \(h.title)", posterHeight: Metrics.posterHeight, busy: busyKeys.contains(key),
                                    action: {
                                        // A film asks in one tap; a show asks which seasons, so its page opens.
                                        if SearchChips.requestsInOneTap(mediaType: h.mediaType) { Task { await requestFilm(h) } }
                                        else { goto = .tmdbTitle(mediaType: h.mediaType, tmdbId: h.tmdbId) }
                                    }
                                ) {
                                    NavigationLink(value: Route.tmdbTitle(mediaType: h.mediaType, tmdbId: h.tmdbId)) {
                                        OutsidePoster(title: h.title, year: h.year, poster: h.poster, requested: requested)
                                    }
                                    .buttonStyle(FocusRingStyle(radius: Radius.poster))
                                    .accessibilityLabel("\(h.title)\(h.year.map { ", \($0)" } ?? ""), \(requested ? "requested" : "not in the library, request it")")
                                }
                            }
                        }
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, 12)
                    if !channels.isEmpty { liveResults }
                }
                if shownKind == .video, !trimmed.isEmpty, error == nil, !hiddenResults.isEmpty { hiddenSection }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .searchFocusSection()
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
        .navigationDestination(item: $goto) { RouteDestination(route: $0).tvBarInset() }
        .task(id: "\(shownKind.rawValue)|\(query)|\(categories.joined(separator: ","))|\(matchAny)|\(app.refreshToken)") { await search() }
    }

    private var tileWidth: CGFloat { Metrics.posterWidth }

    /// "Hidden by you (N)": folded by default, the last thing on the page. A button, so the remote and VoiceOver reach it.
    private var hiddenSection: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 24)) {
            Button { withAnimation { showHidden.toggle() } } label: {
                HStack(spacing: 8) {
                    Text("Hidden by you (\(hiddenResults.count))").bodyText(Metrics.pick(15, tv: 24), weight: 600)
                    Image(systemName: showHidden ? "chevron.up" : "chevron.down").accessibilityHidden(true)
                }
                .foregroundStyle(Palette.muted)
                .padding(.vertical, 6)
            }
            .buttonStyle(FocusRingStyle(radius: 12))
            .accessibilityValue(showHidden ? "expanded" : "collapsed")
            .accessibilityHint("Matches in a category you hid")
            if showHidden {
                Text("These match your search, but sit in a category you hid.")
                    .bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted)
                LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
                    ForEach(hiddenResults) { item in
                        NavigationLink(value: Route.title(item.id)) { PosterCard(card: .title(item), pill: .play) }
                            .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                    }
                }
            }
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, Metrics.pick(8, tv: 20))
    }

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
                    artistCell(pill: .play, label: "Play \(a.name)", action: { Task { await app.playMusic(MusicQueueRequest(artistId: a.id)) } }) {
                        NavigationLink(value: Route.artist(a.id)) { artistRow(name: a.name, meta: a.meta) }
                            .buttonStyle(FocusRingStyle(radius: 12))
                            .accessibilityLabel("\(a.name), in the library")
                    }
                case .request(let a):
                    let pill = SearchPill.forRequest(status: a.requested)
                    // An artist is asked for by choosing albums, so the chip opens the artist's request page.
                    artistCell(pill: askPill(pill == .requested), label: "Request \(a.name)", action: { goto = .musicArtist(a.mbid) }) {
                        NavigationLink(value: Route.musicArtist(a.mbid)) {
                            artistRow(name: a.name, meta: (["Artist"] + [a.disambiguation, a.country].compactMap { $0 }).joined(separator: " \u{00B7} "))
                        }
                        .buttonStyle(FocusRingStyle(radius: 12))
                        .accessibilityLabel("\(a.name), \(pill == .requested ? "requested" : "not in the library, request it")")
                    }
                }
            }
            if !albums.isEmpty {
                LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
                    ForEach(Array(albums.enumerated()), id: \.offset) { _, entry in
                        switch entry {
                        case .library(let album):
                            SearchChipCell(pill: .play, label: "Play \(album.title)", posterHeight: tileWidth, action: { Task { await app.playMusic(MusicQueueRequest(albumId: album.id)) } }) {
                                NavigationLink(value: Route.album(album.id)) { AlbumTile(album: album, width: tileWidth, pill: .play) }
                                    .buttonStyle(FocusRingStyle(radius: Radius.poster))
                            }
                        case .request(let a):
                            let key = "album-\(a.mbid)"
                            let pill = SearchPill.forRequest(status: askedKeys.contains(key) ? "pending" : a.requested)
                            SearchChipCell(pill: askPill(pill == .requested), label: "Request \(a.title)", posterHeight: tileWidth, busy: busyKeys.contains(key), action: { Task { await requestAlbum(a) } }) {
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
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.vertical, 12)
    }

    /// An artist's row; its chip is drawn by `artistCell`, beside it (under it on Apple TV).
    private func artistRow(name: String, meta: String) -> some View {
        HStack(spacing: 12) {
            Image(systemName: "music.mic").foregroundStyle(Palette.muted).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(name).bodyText(Metrics.pick(15, tv: 24), weight: 600).foregroundStyle(Palette.text)
                Text(meta).bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.muted)
            }
            Spacer()
        }
        .padding(.vertical, 4)
        .padding(.trailing, Metrics.isTV ? 0 : 100)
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
                            SearchChipCell(
                                pill: .play, label: "\(b.kind == .audiobook ? "Listen to" : "Read") \(b.title)", posterHeight: tileWidth * 1.5,
                                action: { Task { await playBook(b) } }
                            ) {
                                NavigationLink(value: Route.book(b.id)) { BookTile(book: b, width: tileWidth, pill: .play) }
                                    .buttonStyle(FocusRingStyle(radius: Radius.poster))
                            }
                        case .request(let b):
                            let state = askedBooks["\(shownKind.rawValue)-\(b.work)"] ?? b.requested
                            let pill = SearchPill.forRequest(status: state)
                            // A book has no page to choose on: the poster and its chip both ask for it.
                            SearchChipCell(
                                pill: askPill(pill == .requested), label: "Request \(b.title)", posterHeight: tileWidth * 1.5, busy: busyKeys.contains("book-\(b.work)"),
                                action: { Task { await requestBook(b) } }
                            ) {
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
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.vertical, 12)
    }

    /// An artist row with its chip: beside the row on a phone, under it on Apple TV.
    @ViewBuilder
    private func artistCell<Row: View>(pill: SearchPill?, label: String, action: @escaping () -> Void, @ViewBuilder row: () -> Row) -> some View {
        if Metrics.isTV {
            VStack(alignment: .leading, spacing: 8) {
                row().environment(\.searchPillHidden, true)
                SearchChipCell(pill: pill, label: label, posterHeight: 0, action: action) { EmptyView() }
            }
        } else {
            ZStack(alignment: .trailing) {
                row().environment(\.searchPillHidden, true)
                SearchChipCell(pill: pill, label: label, posterHeight: 0, action: action) { EmptyView() }
                    .padding(.trailing, 0)
            }
        }
    }

    /// Runs a request, with the chip showing "Requesting" meanwhile; a failure is said in plain words above the results.
    private func sendRequest(_ key: String, _ send: (TachyonClient) async throws -> Void) async {
        guard let client = app.client, !busyKeys.contains(key) else { return }
        busyKeys.insert(key)
        requestError = nil
        defer { busyKeys.remove(key) }
        do {
            try await send(client)
            askedKeys.insert(key)
        } catch {
            requestError = error.localizedDescription
            app.handle(error)
        }
    }

    private func requestFilm(_ h: RequestHit) async {
        await sendRequest("title-\(h.mediaType)-\(h.tmdbId)") { _ = try await $0.createRequest(mediaType: h.mediaType, tmdbId: h.tmdbId) }
    }

    private func requestAlbum(_ a: MusicAlbum) async {
        await sendRequest("album-\(a.mbid)") { _ = try await $0.requestMusic(kind: "album", mbid: a.mbid) }
    }

    private func requestBook(_ b: BookHit) async {
        let kindName = shownKind.rawValue
        let key = "book-\(b.work)"
        await sendRequest(key) { client in
            askedBooks["\(kindName)-\(b.work)"] = try await client.requestBook(kind: kindName, work: b.work).status
        }
    }

    /// The Play chip on a film or show: starts it without opening its page (a show at its next episode).
    private func playTitle(_ item: TitleCard) async {
        guard item.kind == .show, let client = app.client else { app.play(item.id); return }
        do {
            let detail = try await client.title(id: item.id)
            app.play(SearchChips.playTargetId(isShow: true, id: item.id, nextId: detail.next?.id))
        } catch {
            goto = .title(item.id)
        }
    }

    /// An audiobook starts where it left off; an e-book has no player here, so its page (with Read) opens.
    private func playBook(_ b: BookCard) async {
        guard b.kind == .audiobook, let client = app.client else { goto = .book(b.id); return }
        do {
            await app.openAudiobook(try await client.book(id: b.id))
        } catch {
            goto = .book(b.id)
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
            hiddenResults = []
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
            async let tmdb: [RequestHit]? = reqOn && categories.isEmpty ? (try? await client.requestSearch(q)) : nil
            let r = try await client.searchAll(q, categories: categories, matchAny: matchAny)
            let l = await live
            let o = await tmdb
            if Task.isCancelled { return }
            results = r.items
            if hiddenResults.map(\.id) != r.hidden.map(\.id) { showHidden = false }
            hiddenResults = r.hidden
            channels = l?.items ?? []
            channelTotal = l?.total ?? 0
            // A hit the library already has (even one this profile hid) is not a Request card: the server fills its titleId.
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

private extension View {
    /// A focus section on Apple TV (see the Search page); iPhone and iPad have no focus engine.
    @ViewBuilder func searchFocusSection() -> some View {
        #if os(tvOS)
        focusSection()
        #else
        self
        #endif
    }
}
