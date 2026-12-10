import SwiftUI
import TachyonKit
import Observation

/// Cursor-paged list of titles for one library, filter and sort.
@MainActor
@Observable
final class LibraryPager {
    var items: [TitleCard] = []
    var isLoading = false
    var finished = false
    var error: String?

    @ObservationIgnored private var cursor: String?
    @ObservationIgnored private var generation = 0

    func reset() {
        generation += 1
        items = []
        cursor = nil
        finished = false
        isLoading = false
        error = nil
    }

    func loadMore(app: AppModel, libraryId: String, filter: LibraryFilter, sort: LibrarySort) async {
        guard !isLoading, !finished, let client = app.client else { return }
        isLoading = true
        error = nil
        let gen = generation
        do {
            let page = try await client.libraryTitles(id: libraryId, filter: filter, sort: sort, cursor: cursor, limit: 60)
            guard gen == generation else { return }
            var seen = Set(items.map(\.id))
            items.append(contentsOf: page.items.filter { seen.insert($0.id).inserted })
            cursor = page.nextCursor
            finished = page.nextCursor == nil
        } catch {
            guard gen == generation, !Task.isCancelled else { return }
            self.error = error.localizedDescription
            app.handle(error)
        }
        if gen == generation { isLoading = false }
    }

    /// Call as each cell appears: loads the next page when the last few items are on screen.
    func itemAppeared(_ item: TitleCard, app: AppModel, libraryId: String, filter: LibraryFilter, sort: LibrarySort) {
        guard let idx = items.firstIndex(where: { $0.id == item.id }), idx >= items.count - 12 else { return }
        Task { await loadMore(app: app, libraryId: libraryId, filter: filter, sort: sort) }
    }
}

private struct PagerKey: Hashable {
    let library: String
    let filter: LibraryFilter
    let sort: LibrarySort
    let refresh: Int
}

struct LibraryView: View {
    @Environment(AppModel.self) private var app
    let library: Library
    /// Draw the ambient backdrop; off when a parent (the Shows tab with its library switcher)
    /// draws one behind both, so there is no band between them.
    var ambient = true
    @State private var filter: LibraryFilter = .all
    @State private var sort: LibrarySort = .title
    @State private var pager = LibraryPager()

    private var key: PagerKey { PagerKey(library: library.id, filter: filter, sort: sort, refresh: app.refreshToken) }

    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: Metrics.posterWidth), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                header
                controls
                if pager.items.isEmpty, pager.isLoading {
                    Spinner()
                } else if pager.items.isEmpty, let error = pager.error {
                    ErrorBanner(message: error) { reload() }
                } else if pager.items.isEmpty, pager.finished {
                    ErrorBanner(message: "Nothing matches this filter.")
                } else {
                    LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
                        ForEach(pager.items) { item in
                            NavigationLink(value: Route.title(item.id)) {
                                PosterCard(card: .title(item))
                            }
                            .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                            .onAppear { pager.itemAppeared(item, app: app, libraryId: library.id, filter: filter, sort: sort) }
                        }
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, 12)
                    if pager.isLoading { Spinner() }
                    if let error = pager.error, !pager.items.isEmpty {
                        ErrorBanner(message: error) { Task { await loadMore() } }
                    }
                }
            }
            .padding(.bottom, 40)
        }
        .background { if ambient { AmbientBackdrop(art: app.ambient) } }
        .task(id: key) {
            pager.reset()
            await loadMore()
        }
        #if os(iOS)
        .refreshable {
            pager.reset()
            await loadMore()
        }
        #endif
        #if os(iOS)
        // On Apple TV the page's own heading is the title; a navigation title would repeat it.
        .navigationTitle(library.name)
        #endif
    }

    private func reload() {
        pager.reset()
        Task { await loadMore() }
    }

    private func loadMore() async {
        await pager.loadMore(app: app, libraryId: library.id, filter: filter, sort: sort)
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(library.name)
                .display(Metrics.pick(30, pad: 38, tv: 72), weight: 700, scaled: true)
                .foregroundStyle(Palette.text)
                .accessibilityAddTraits(.isHeader)
            Text("\(library.countLabel) titles")
                .bodyText(Metrics.pick(14, tv: 22), style: .subheadline)
                .foregroundStyle(Palette.muted)
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, Metrics.pick(8, tv: 12))
    }

    private var controls: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Metrics.pick(8, tv: 12)) {
                // Binge ready and Returning describe shows; a film is neither.
                ForEach(LibraryFilter.allCases.filter { library.kind != .movies || ($0 != .bingeReady && $0 != .returning) }) { f in
                    Button { filter = f } label: { Chip(label: f.label, selected: f == filter) }
                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                        .accessibilityAddTraits(f == filter ? [.isButton, .isSelected] : [.isButton])
                }
                Menu {
                    Picker("Sort", selection: $sort) {
                        ForEach(LibrarySort.allCases) { s in Text(s.label).tag(s) }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "arrow.up.arrow.down")
                        Text(sort.label)
                    }
                    .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
                    .foregroundStyle(Palette.soft)
                    .padding(.horizontal, Metrics.pick(14, tv: 26))
                    .frame(minHeight: Metrics.pick(34, tv: 56))
                    .background(Palette.chip, in: Capsule())
                }
                .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                .accessibilityLabel("Sort by \(sort.label)")
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 10)
        }
        .scrollClipDisabled()
    }
}

/// Top-level Shows / Movies / Anime tab: the libraries of one kind, with a switcher when there are several.
struct LibraryKindView: View {
    @Environment(AppModel.self) private var app
    let kind: LibraryKind
    let name: String
    @State private var chosen: String?

    var body: some View {
        let libs = app.libraries(of: kind)
        Group {
            if libs.isEmpty {
                VStack {
                    if app.libraries.isEmpty {
                        Spinner()
                    } else {
                        ErrorBanner(message: "No \(name.lowercased()) library on this server yet.")
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .ambientPage()
            } else {
                let current = libs.first { $0.id == chosen } ?? libs[0]
                // The switcher floats over the grid on frosted glass, so the page scrolls under it
                // and the backdrop runs to the top edge, the same as a library with no switcher.
                LibraryView(library: current, ambient: false).id(current.id)
                    .safeAreaInset(edge: .top, spacing: 0) {
                        if libs.count > 1 {
                            #if os(tvOS)
                            // The same chips as the filters below: a segmented control is a wide
                            // grey slab on a TV.
                            ChipBar(options: libs.map { ($0.id, $0.name) }, selection: Binding(get: { current.id }, set: { chosen = $0 }))
                                .frame(maxWidth: .infinity, alignment: .leading)
                            #else
                            Picker("Library", selection: Binding(get: { current.id }, set: { chosen = $0 })) {
                                ForEach(libs) { Text($0.name).tag($0.id) }
                            }
                            .pickerStyle(.segmented)
                            .padding(.horizontal, Metrics.gutter)
                            .padding(.vertical, 8)
                            .frame(maxWidth: .infinity)
                            .background(.ultraThinMaterial, ignoresSafeAreaEdges: .top)
                            #endif
                        }
                    }
                .ambientPage()
            }
        }
        .task { if app.libraries.isEmpty { await app.loadLibraries() } }
    }
}
