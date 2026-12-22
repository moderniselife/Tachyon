import SwiftUI
import TachyonKit

// MARK: - Watchlist

struct WatchlistView: View {
    @Environment(AppModel.self) private var app
    @State private var pager = Pager<TitleCard>()
    /// The tabs: "" (all), "movie" or "show".
    @State private var kind = ""

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                ScreenTitle("My List", subtitle: "Shows and movies you saved for later.")
                ChipBar(options: [("", "All"), ("movie", "Movies"), ("show", "Shows")], selection: $kind)
                if pager.items.isEmpty, pager.isLoading {
                    Spinner()
                } else if pager.items.isEmpty, let e = pager.error {
                    ErrorBanner(message: e) { Task { await reload() } }
                } else if pager.items.isEmpty {
                    ErrorBanner(message: kind.isEmpty ? "Nothing saved yet. Press + on anything to keep it here." : "No \(kind == "movie" ? "movies" : "shows") saved yet.")
                } else {
                    TitleGrid(titles: pager.items) { item in
                        pager.appeared(item, app: app) { [kind] in try await $0.watchlist(cursor: $1, kind: kind.isEmpty ? nil : kind) }
                    }
                    if pager.isLoading { Spinner() }
                }
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .loadTask(id: "\(app.refreshToken)|\(kind)") { await reload() }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
    }

    private func reload() async {
        pager.reset()
        let kind = kind
        await pager.loadMore(app: app) { try await $0.watchlist(cursor: $1, kind: kind.isEmpty ? nil : kind) }
    }
}

// MARK: - Collections

struct CollectionsView: View {
    @Environment(AppModel.self) private var app
    @State private var list = Loadable<[CollectionSummary]>()
    @State private var charts: [Chart] = []
    @State private var search = ""
    @State private var query = ""
    @State private var byName = false

    private var tile: CGFloat { Metrics.pick(150, pad: 190, tv: 300) }
    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: tile), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                ScreenTitle("Collections")
                if query.isEmpty {
                    ForEach(charts) { c in
                        if !c.items.isEmpty { ChartRow(chart: c) }
                    }
                }
                HStack(spacing: 12) {
                    Image(systemName: "magnifyingglass").foregroundStyle(Palette.muted).accessibilityHidden(true)
                    TextField("Find a collection: Marvel, Harry Potter…", text: $search)
                        .bodyText(Metrics.pick(16, tv: 26))
                        .foregroundStyle(Palette.text)
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .submitLabel(.search)
                        #endif
                        .onSubmit { query = search.trimmingCharacters(in: .whitespaces) }
                        .onChange(of: search) { _, v in if v.isEmpty { query = "" } }
                }
                .padding(.horizontal, Metrics.pick(14, tv: 24))
                .padding(.vertical, Metrics.pick(10, tv: 16))
                .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 18), style: .continuous), weight: .thin)
                .padding(.horizontal, Metrics.gutter)
                ChipBar(options: [(false, "Biggest first"), (true, "A–Z")], selection: $byName)
                if let items = list.value {
                    if items.isEmpty {
                        ErrorBanner(message: query.isEmpty ? "No collections yet. An admin can create them on the server." : "No collection called “\(query)”.")
                    } else {
                        LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(18, tv: 40)) {
                            ForEach(items) { c in
                                NavigationLink(value: Route.collection(c.id)) {
                                    MosaicTile(art: c.art, name: c.name, detail: "\(c.count) titles", width: tile)
                                }
                                .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                            }
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, 12)
                    }
                } else if let e = list.error {
                    ErrorBanner(message: e) { Task { await reload() } }
                } else {
                    Spinner()
                }
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .loadTask(id: "\(app.refreshToken)|\(query)|\(byName)") { await reload() }
        .task(id: app.refreshToken) { charts = (try? await app.client?.charts()) ?? [] }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
    }

    private func reload() async {
        let (q, n) = (query, byName)
        await list.run(app: app) { try await $0.collections(query: q.isEmpty ? nil : q, byName: n) }
    }
}

struct MosaicTile: View {
    let art: [Art]
    let name: String
    let detail: String
    let width: CGFloat

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Mosaic(art: art, title: name).frame(width: width, height: width)
            Text(name)
                .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
                .foregroundStyle(Palette.text)
                .lineLimit(1)
                .frame(width: width, alignment: .leading)
            Text(detail)
                .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                .foregroundStyle(Palette.muted)
                .frame(width: width, alignment: .leading)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(name), \(detail)")
    }
}

struct CollectionView: View {
    @Environment(AppModel.self) private var app
    let id: String
    @State private var summary = Loadable<CollectionSummary>()
    @State private var pager = Pager<TitleCard>()

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                ScreenTitle(summary.value?.name ?? "Collection", subtitle: subtitle)
                if let c = summary.value, c.count > 0 {
                    HStack(spacing: Metrics.pick(10, tv: 18)) {
                        Button {
                            Task { await app.playQueue(.collection(id)) }
                        } label: { Label("Play all", systemImage: "play.fill") }
                            .buttonStyle(PrimaryButtonStyle())
                        Button {
                            Task { await app.playQueue(.collection(id, shuffle: true)) }
                        } label: { Label("Shuffle", systemImage: "shuffle") }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, 6)
                }
                if pager.items.isEmpty, pager.isLoading {
                    Spinner()
                } else if pager.items.isEmpty, let e = pager.error {
                    ErrorBanner(message: e) { Task { await reload() } }
                } else {
                    TitleGrid(titles: pager.items) { item in
                        pager.appeared(item, app: app) { try await $0.collectionTitles(id: id, cursor: $1) }
                    }
                    if pager.isLoading { Spinner() }
                }
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .loadTask(id: app.refreshToken) { await reload() }
        .pushedScreen()
    }

    private var subtitle: String? {
        guard let c = summary.value else { return nil }
        return [c.description, "\(c.count) titles"].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
    }

    private func reload() async {
        await summary.run(app: app) { try await $0.collection(id: id) }
        pager.reset()
        await pager.loadMore(app: app) { try await $0.collectionTitles(id: id, cursor: $1) }
    }
}

// MARK: - Playlists

struct PlaylistsView: View {
    @Environment(AppModel.self) private var app
    @State private var list = Loadable<[PlaylistSummary]>()

    private var tile: CGFloat { Metrics.pick(150, pad: 190, tv: 300) }
    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: tile), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                ScreenTitle("Playlists")
                if let items = list.value {
                    if items.isEmpty {
                        ErrorBanner(message: "No playlists yet. Create one in the web app and it will show up here.")
                    } else {
                        LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(18, tv: 40)) {
                            ForEach(items) { p in
                                NavigationLink(value: Route.playlist(p.id)) {
                                    MosaicTile(art: p.art, name: p.name, detail: "\(p.count) items \u{00B7} \(Format.duration(ms: p.durationMs))", width: tile)
                                }
                                .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                            }
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, 12)
                    }
                } else if let e = list.error {
                    ErrorBanner(message: e) { Task { await reload() } }
                } else {
                    Spinner()
                }
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .loadTask(id: app.refreshToken) { await reload() }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
    }

    private func reload() async { await list.run(app: app) { try await $0.playlists() } }
}

struct PlaylistView: View {
    @Environment(AppModel.self) private var app
    let id: String
    @State private var detail = Loadable<PlaylistDetail>()

    var body: some View {
        ScrollView {
            if let d = detail.value {
                VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                    ScreenTitle(d.summary.name, subtitle: [d.summary.description, "\(d.summary.count) items \u{00B7} \(Format.duration(ms: d.summary.durationMs))"].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " \u{00B7} "))
                    if !d.items.isEmpty {
                        HStack(spacing: Metrics.pick(10, tv: 18)) {
                            Button {
                                Task { await app.playQueue(.playlist(id)) }
                            } label: { Label("Play all", systemImage: "play.fill") }
                                .buttonStyle(PrimaryButtonStyle())
                            Button {
                                Task { await app.playQueue(.playlist(id, shuffle: true)) }
                            } label: { Label("Shuffle", systemImage: "shuffle") }
                                .buttonStyle(SecondaryButtonStyle())
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, 6)
                    }
                    LazyVStack(spacing: Metrics.pick(6, tv: 12)) {
                        ForEach(d.items) { item in
                            Button {
                                Task { await app.playQueue(.playlist(id, startItemId: item.itemId)) }
                            } label: { PlaylistRow(card: item.title) }
                            .buttonStyle(FocusRingStyle(radius: 16))
                        }
                    }
                    .padding(.horizontal, Metrics.gutter)
                }
                .padding(.bottom, 40)
            } else if let e = detail.error {
                ErrorBanner(message: e) { Task { await load() } }
            } else {
                Spinner()
            }
        }
        .ambientPage()
        .task(id: app.refreshToken) { await load() }
        .pushedScreen()
    }

    private func load() async { await detail.run(app: app) { try await $0.playlist(id: id) } }
}

private struct PlaylistRow: View {
    let card: MediaCard

    var body: some View {
        HStack(spacing: Metrics.pick(12, tv: 24)) {
            ArtView(art: card.art, title: "", shape: .landscape, pixelWidth: 420)
                .frame(width: Metrics.pick(120, pad: 160, tv: 172), height: Metrics.pick(68, pad: 90, tv: 96))
                .overlay(alignment: .bottom) {
                    if let p = card.progress, p > 0 { ProgressBar(value: p) }
                }
                .clipShape(RoundedRectangle(cornerRadius: 10))
            VStack(alignment: .leading, spacing: 3) {
                if let e = card.episode {
                    Text("\(e.showTitle) \u{00B7} \(e.code)")
                        .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                        .foregroundStyle(Palette.muted)
                        .lineLimit(1)
                }
                Text(card.title)
                    .bodyText(Metrics.pick(16, tv: 24), weight: 600, style: .headline)
                    .foregroundStyle(Palette.text)
                    .lineLimit(2)
                Text(card.meta)
                    .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                    .foregroundStyle(Palette.muted)
                    .lineLimit(1)
            }
            Spacer(minLength: 4)
        }
        .padding(Metrics.pick(6, tv: 14))
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([card.episode?.showTitle, card.episode?.code, card.title].compactMap { $0 }.joined(separator: ", "))
        .accessibilityHint("Plays the playlist from here")
    }
}
