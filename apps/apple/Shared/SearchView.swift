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

    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: Metrics.posterWidth), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                if let error {
                    ErrorBanner(message: error)
                } else if query.trimmingCharacters(in: .whitespaces).isEmpty {
                    DiscoverView()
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
        .task(id: query) { await search() }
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

    private var searchField: some View {
            HStack(spacing: 12) {
                Image(systemName: "magnifyingglass")
                    .foregroundStyle(Palette.muted)
                    .accessibilityHidden(true)
                TextField("Search titles", text: $query)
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
            searching = false
            error = nil
            return
        }
        // Debounce: the task is cancelled and restarted on every keystroke.
        try? await Task.sleep(nanoseconds: 300_000_000)
        if Task.isCancelled { return }
        searching = true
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
