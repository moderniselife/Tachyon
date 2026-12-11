import SwiftUI
import TachyonKit

struct SearchView: View {
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var results: [TitleCard] = []
    @State private var channels: [Channel] = []
    @State private var channelTotal = 0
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
                } else if results.isEmpty && channels.isEmpty && !searching {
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
            let r = try await client.search(q)
            let l = await live
            if Task.isCancelled { return }
            results = r
            channels = l?.items ?? []
            channelTotal = l?.total ?? 0
            error = nil
        } catch {
            if Task.isCancelled { return }
            self.error = error.localizedDescription
            app.handle(error)
        }
        searching = false
    }
}
