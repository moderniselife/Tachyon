import SwiftUI
import TachyonKit

// Categories (the approved Home / Categories / New & Hot design): Home's chips, the Categories
// sheet, mood tiles, the weekend band, a category's page, and what Home rows show from `about`.

/// Chips that wrap onto more lines (the Categories sheet, "Narrow it down").
struct WrapLayout: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        var x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0, widest: CGFloat = 0
        for v in subviews {
            let s = v.sizeThatFits(.unspecified)
            if x > 0 && x + s.width > width {
                y += line + spacing
                x = 0
                line = 0
            }
            x += s.width + spacing
            line = max(line, s.height)
            widest = max(widest, x - spacing)
        }
        return CGSize(width: proposal.width ?? widest, height: y + line)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX, y = bounds.minY, line: CGFloat = 0
        for v in subviews {
            let s = v.sizeThatFits(.unspecified)
            if x > bounds.minX && x + s.width > bounds.maxX {
                y += line + spacing
                x = bounds.minX
                line = 0
            }
            v.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(s))
            x += s.width + spacing
            line = max(line, s.height)
        }
    }
}

/// A frosted pill (Home's All / Shows / Movies / Categories).
struct GlassPill: View {
    let label: String
    var selected = false
    var chevron = false

    var body: some View {
        HStack(spacing: Metrics.pick(4, tv: 8)) {
            Text(label)
            if chevron { Image(systemName: "chevron.down").font(.system(size: Metrics.pick(12, tv: 18), weight: .semibold)) }
        }
        .bodyText(Metrics.pick(14, tv: 21), weight: 600)
        .foregroundStyle(selected ? Palette.night : Palette.ink)
        .padding(.horizontal, Metrics.pick(14, tv: 22))
        .frame(minHeight: Metrics.pick(34, tv: 56))
        .background {
            if selected {
                Capsule().fill(Palette.ink)
            } else {
                Capsule().fill(.ultraThinMaterial).overlay(Capsule().fill(Color(hex: "#121319").opacity(0.55))).overlay(Capsule().strokeBorder(Color.white.opacity(0.18), lineWidth: 0.5))
            }
        }
    }
}

/// All / Shows / Movies / Categories on top of Home (TV: Shows / Movies / Categories, top right).
struct HomeChips: View {
    @Environment(AppModel.self) private var app
    @State private var sheet = false

    var body: some View {
        HStack(spacing: Metrics.pick(8, tv: 12)) {
            if !Metrics.isTV { GlassPill(label: "All", selected: true) }
            if app.visibleSections.contains(.shows) {
                NavigationLink(value: Route.section(.shows)) { GlassPill(label: "Shows") }
                    .buttonStyle(FocusRingStyle(radius: 28))
            }
            if app.visibleSections.contains(.movies) {
                NavigationLink(value: Route.section(.movies)) { GlassPill(label: "Movies") }
                    .buttonStyle(FocusRingStyle(radius: 28))
            }
            Button { sheet = true } label: { GlassPill(label: "Categories", chevron: true) }
                .buttonStyle(FocusRingStyle(radius: 28))
                .accessibilityHint("Opens every category")
        }
        .sheet(isPresented: $sheet) {
            CategorySheet { sheet = false }
                .environment(app)
                .preferredColorScheme(.dark)
                #if os(iOS)
                .presentationDetents([.large])
                .presentationDragIndicator(.visible)
                #endif
        }
    }
}

/// Every way into the library, grouped, with a box to find a category at any level. A category with a chevron has
/// sub-categories under it (four levels down); the chevron goes in and the breadcrumb comes back. On Home a tap opens the
/// category's page. With `selected` (Films, Shows and Search) a tap ticks it instead, several at once, and a parent includes
/// everything under it.
struct CategorySheet: View {
    @Environment(AppModel.self) private var app
    let onClose: () -> Void
    var selected: Binding<[String]>? = nil
    @State private var kind: String
    @State private var find = ""
    @State private var groups = Loadable<[CategoryGroup]>()
    @State private var trail: [(id: String, name: String)] = []
    @State private var level: [TreeNode] = []
    @State private var levelParent: TreeParent?
    @State private var levelNext: String?
    @State private var levelState = Loadable<TreeLevel>()
    @State private var found: [TreeNode]?
    /// Apple TV: after "Show more", focus goes to the first new category, not the button that moved down.
    @FocusState private var focusedChip: String?

    init(kind: String = "all", selected: Binding<[String]>? = nil, onClose: @escaping () -> Void) {
        self.onClose = onClose
        self.selected = selected
        _kind = State(initialValue: kind)
    }

    private var query: String { find.trimmingCharacters(in: .whitespaces) }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 24)) {
            HStack {
                Text("Categories")
                    .display(Metrics.pick(24, tv: 48), weight: 700)
                    .foregroundStyle(Palette.ink)
                    .accessibilityAddTraits(.isHeader)
                Spacer()
                #if !os(tvOS)
                Button(selected == nil ? "Close" : "Done", action: onClose)
                    .bodyText(15, weight: 600)
                    .foregroundStyle(Palette.ink)
                    .frame(minHeight: 44)
                #endif
            }
            TextField("Find a category: heist, '90s, Korean\u{2026}", text: $find)
                .bodyText(Metrics.pick(15, tv: 26))
                #if os(iOS)
                .textFieldStyle(.plain)
                .padding(.horizontal, 14)
                .frame(height: 44)
                .background(Color.white.opacity(0.07), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                #endif
            Picker("Show categories for", selection: $kind) {
                Text("Everything").tag("all")
                Text("Shows").tag("shows")
                Text("Movies").tag("movies")
            }
            .pickerStyle(.segmented)
            if !trail.isEmpty && query.count < 2 { breadcrumb }
            ScrollView {
                VStack(alignment: .leading, spacing: Metrics.pick(20, tv: 32)) {
                    if query.count >= 2 { searchResults } else if !trail.isEmpty { levelView } else { topLevel }
                }
                .padding(.vertical, Metrics.pick(6, tv: 16))
            }
            .scrollClipDisabled(Metrics.isTV)
        }
        .padding(.horizontal, Metrics.pick(20, tv: 80))
        .padding(.top, Metrics.pick(18, tv: 60))
        .background(Color(hex: "#15161C").ignoresSafeArea())
        .task(id: kind) { await load() }
        .task(id: "\(trail.last?.id ?? "")|\(kind)") { await loadLevel() }
        .task(id: "\(query)|\(kind)") { await search() }
        #if os(tvOS)
        .onExitCommand { if !trail.isEmpty { trail.removeLast() } else { onClose() } }
        #endif
    }

    // MARK: Parts

    private var breadcrumb: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 4) {
                Button("All categories") { trail = [] }
                    .buttonStyle(FocusRingStyle(radius: 10))
                ForEach(Array(trail.enumerated()), id: \.offset) { i, c in
                    Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)).foregroundStyle(Palette.ink.opacity(0.5))
                    Button(c.name) { trail = Array(trail.prefix(i + 1)) }
                        .buttonStyle(FocusRingStyle(radius: 10))
                        .accessibilityAddTraits(i == trail.count - 1 ? [.isButton, .isSelected] : [.isButton])
                }
            }
            .bodyText(Metrics.pick(13, tv: 22), weight: 600)
            .foregroundStyle(Palette.ink)
            .padding(.vertical, 4)
        }
    }

    @ViewBuilder private var topLevel: some View {
        if let e = groups.error {
            ErrorBanner(message: e) { Task { await load() } }
        } else if groups.value == nil {
            Spinner()
        } else if (groups.value ?? []).isEmpty {
            Text("Nothing here yet.").bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.ink2)
        }
        ForEach(groups.value ?? []) { g in
            VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 16)) {
                HStack {
                    Text(g.name)
                        .bodyText(Metrics.pick(13, tv: 22), weight: 600)
                        .foregroundStyle(Palette.ink.opacity(0.62))
                        .accessibilityAddTraits(.isHeader)
                    if g.id == "topics" || g.id == "decades" {
                        Button("See all") { trail = [(g.id, g.name)] }
                            .bodyText(Metrics.pick(12, tv: 20))
                            .buttonStyle(FocusRingStyle(radius: 10))
                            .foregroundStyle(Palette.ink.opacity(0.7))
                    }
                }
                WrapLayout(spacing: Metrics.pick(8, tv: 12)) {
                    ForEach(g.items) { c in item(c, plain: g.id == "moods") }
                }
            }
        }
    }

    @ViewBuilder private var levelView: some View {
        if let e = levelState.error {
            ErrorBanner(message: e) { Task { await loadLevel() } }
        } else if levelState.value == nil {
            Spinner()
        } else {
            WrapLayout(spacing: Metrics.pick(8, tv: 12)) {
                if let here = trail.last {
                    item(CategoryRef(id: here.id, name: "All of \(here.name)", count: levelParent?.count ?? 0), plain: false)
                }
                ForEach(level) { n in item(n.ref, plain: false) }
            }
            if level.isEmpty {
                Text("Nothing narrower than this yet.").bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.ink2)
            }
            if levelNext != nil {
                Button("Show more") { Task { await loadMore() } }
                    .buttonStyle(SecondaryButtonStyle())
            }
        }
    }

    @ViewBuilder private var searchResults: some View {
        if let found {
            if found.isEmpty {
                Text("No category matches \u{201C}\(find)\u{201D}.").bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.ink2)
            }
            WrapLayout(spacing: Metrics.pick(8, tv: 12)) {
                ForEach(found) { n in item(n.ref, plain: false, path: n.path) }
            }
        } else {
            Spinner()
        }
    }

    /// A category: its chip (opens the page, or ticks it) and, when it has sub-categories, a chevron that goes in.
    private func item(_ c: CategoryRef, plain: Bool, path: [String] = []) -> some View {
        let on = selected?.wrappedValue.contains(c.id) == true
        return HStack(spacing: 2) {
            Button {
                if let selected {
                    selected.wrappedValue = CategoryPills.toggled(selected.wrappedValue, c.id)
                } else {
                    onClose()
                    app.pushRoute = .category(c.id)
                }
            } label: {
                HStack(spacing: Metrics.pick(6, tv: 10)) {
                    if !path.isEmpty {
                        Text(path.joined(separator: " \u{203A} ") + " \u{203A}")
                            .bodyText(Metrics.pick(12, tv: 18), weight: 500)
                            .foregroundStyle((on ? Palette.bg : Palette.ink).opacity(0.55))
                    }
                    Text(c.name).bodyText(Metrics.pick(14, tv: 22), weight: 550).foregroundStyle(on ? Palette.bg : Palette.ink)
                    if !plain {
                        Text(CategoryText.shortCount(c.count))
                            .bodyText(Metrics.pick(12, tv: 18), weight: 500)
                            .foregroundStyle((on ? Palette.bg : Palette.ink).opacity(0.55))
                    }
                }
                .padding(.horizontal, Metrics.pick(13, tv: 22))
                .frame(minHeight: Metrics.pick(36, tv: 60))
                .background(on ? Palette.ink : Color.white.opacity(0.08), in: Capsule())
                .overlay(Capsule().strokeBorder(Color.white.opacity(0.1), lineWidth: 0.5))
            }
            .buttonStyle(FocusRingStyle(radius: Metrics.pick(18, tv: 30)))
            .focused($focusedChip, equals: c.id)
            .accessibilityLabel(plain ? c.name : (path + [c.name]).joined(separator: ", ") + ", \(c.count) titles")
            .accessibilityAddTraits(on ? [.isButton, .isSelected] : [.isButton])
            if c.hasChildren {
                Button {
                    find = ""
                    trail.append((c.id, c.name))
                } label: {
                    Image(systemName: "chevron.right")
                        .font(.system(size: Metrics.pick(12, tv: 18), weight: .bold))
                        .foregroundStyle(Palette.ink)
                        .padding(.horizontal, Metrics.pick(10, tv: 16))
                        .frame(minHeight: Metrics.pick(36, tv: 60))
                        .background(Color.white.opacity(0.08), in: Capsule())
                }
                .buttonStyle(FocusRingStyle(radius: Metrics.pick(18, tv: 30)))
                .accessibilityLabel("Sub-categories of \(c.name)")
            }
        }
    }

    // MARK: Loading

    private func load() async {
        let k = kind
        await groups.run(app: app) { try await $0.categories(kind: k) }
    }

    private func loadLevel() async {
        guard let here = trail.last else { level = []; levelNext = nil; levelParent = nil; return }
        let k = kind
        levelState = Loadable<TreeLevel>()
        await levelState.run(app: app) { try await $0.categoryTree(parent: here.id, kind: k) }
        if let l = levelState.value {
            level = l.items
            levelNext = l.nextCursor
            levelParent = l.parent
        }
    }

    private func loadMore() async {
        guard let here = trail.last, let cursor = levelNext, let client = app.client else { return }
        if let l = try? await client.categoryTree(parent: here.id, kind: kind, cursor: cursor) {
            level += l.items
            levelNext = l.nextCursor
            #if os(tvOS)
            if let first = l.items.first?.id {
                await Task.yield()
                focusedChip = first
            }
            #endif
        }
    }

    private func search() async {
        let q = query
        guard q.count >= 2 else { found = nil; return }
        try? await Task.sleep(nanoseconds: 250_000_000)
        guard !Task.isCancelled, let client = app.client else { return }
        found = (try? await client.categorySearch(q, kind: kind)) ?? []
    }
}

/// "In the mood for something…": a tile per mood. Two columns on a phone, one row elsewhere.
struct MoodTilesView: View {
    @Environment(AppModel.self) private var app
    let moods: Moods

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 18)) {
            SectionTitle(moods.title).padding(.horizontal, Metrics.gutter)
            if Metrics.isPhone {
                LazyVGrid(columns: [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)], spacing: 8) {
                    ForEach(moods.tiles) { tile($0) }
                }
                .padding(.horizontal, Metrics.gutter)
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Metrics.pick(12, pad: 12, tv: 16)) {
                        ForEach(moods.tiles) { tile($0).frame(width: Metrics.pick(160, pad: 200, tv: 280)) }
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, Metrics.pick(4, tv: 14))
                }
                .scrollClipDisabled()
            }
        }
    }

    private func tile(_ t: MoodTile) -> some View {
        NavigationLink(value: Route.category(t.category)) {
            // The tile's height is fixed first and the name sits in it; the tilted poster is laid
            // over the top right corner afterwards, so its height can't push the name out of view.
            Text(t.name)
                .bodyText(Metrics.pick(15, tv: 26), weight: 650)
                .foregroundStyle(Palette.ink)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
                .shadow(color: .black.opacity(0.45), radius: 4)
                .padding(.leading, Metrics.pick(12, tv: 20))
                .padding(.trailing, Metrics.pick(64, tv: 96))
                .padding(.bottom, Metrics.pick(10, tv: 16))
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
                .frame(height: Metrics.pick(64, pad: 88, tv: 120))
                .background(Color(hex: t.color))
                .overlay(alignment: .topTrailing) {
                    if let art = t.art {
                        ArtView(art: art, title: "", shape: .poster, pixelWidth: 200)
                            .frame(width: Metrics.pick(66, tv: 100), height: Metrics.pick(99, tv: 150))
                            .clipShape(RoundedRectangle(cornerRadius: Metrics.pick(6, tv: 8), style: .continuous))
                            .rotationEffect(.degrees(12))
                            .opacity(0.85)
                            .shadow(color: .black.opacity(0.4), radius: 9, y: 6)
                            .offset(x: Metrics.pick(10, tv: 14), y: Metrics.pick(-14, tv: -20))
                            .accessibilityHidden(true)
                    }
                }
            .clipShape(RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 14), style: .continuous))
        }
        .buttonStyle(FocusRingStyle(radius: Metrics.pick(12, tv: 14)))
        .accessibilityLabel(t.name)
    }
}

/// A collection shown big: its own backdrop, a few titles, and the way into all of it.
struct BandView: View {
    @Environment(AppModel.self) private var app
    let band: Band

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 20)) {
            VStack(alignment: .leading, spacing: Metrics.pick(4, tv: 8)) {
                Text(band.eyebrow).bodyText(Metrics.pick(12, tv: 18), weight: 600).foregroundStyle(app.accentColor)
                Text(band.title)
                    .display(Metrics.pick(26, pad: 34, tv: 52), weight: 700)
                    .foregroundStyle(Palette.ink)
                    .accessibilityAddTraits(.isHeader)
                Text(band.subtitle).bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.ink.opacity(0.72))
            }
            .padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(alignment: .top, spacing: Metrics.pick(8, tv: 16)) {
                    ForEach(band.items) { it in
                        NavigationLink(value: Route.title(it.id)) {
                            VStack(alignment: .leading, spacing: Metrics.pick(6, tv: 10)) {
                                ArtView(art: it.art, title: it.title, shape: .landscape, titleSize: Metrics.pick(13, tv: 20), pixelWidth: 480)
                                    .frame(width: Metrics.pick(150, pad: 240, tv: 300), height: Metrics.pick(84, pad: 135, tv: 169))
                                    .clipShape(RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous))
                                Text(it.title).bodyText(Metrics.pick(13, tv: 21), weight: 600).foregroundStyle(Palette.ink).lineLimit(1)
                                if let d = band.details[it.id] {
                                    Text(d).bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.ink.opacity(0.65))
                                }
                            }
                            .frame(width: Metrics.pick(150, pad: 240, tv: 300), alignment: .leading)
                        }
                        .buttonStyle(FocusRingStyle(radius: Radius.landscape))
                        .accessibilityLabel([it.title, band.details[it.id]].compactMap { $0 }.joined(separator: ", "))
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, Metrics.pick(4, tv: 14))
            }
            .scrollClipDisabled()
            NavigationLink(value: Route.category(band.category)) {
                Text("See the collection")
                    .bodyText(Metrics.pick(13.5, tv: 21), weight: 600)
                    .foregroundStyle(Palette.night)
                    .padding(.horizontal, Metrics.pick(16, tv: 26))
                    .frame(minHeight: Metrics.pick(36, tv: 56))
                    .background(Palette.ink, in: Capsule())
            }
            .buttonStyle(FocusRingStyle(radius: 28))
            .padding(.horizontal, Metrics.gutter)
        }
        .padding(.vertical, Metrics.pick(22, tv: 48))
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            ZStack {
                if let b = band.backdrop {
                    ArtView(art: Art(poster: nil, backdrop: b, thumb: nil, bg: "#0B0C10", ink: "#F2F3F5"), title: "", shape: .backdrop, pixelWidth: 1600)
                        .opacity(0.45)
                }
                LinearGradient(stops: [
                    .init(color: Palette.night, location: 0),
                    .init(color: Palette.night.opacity(0.5), location: 0.3),
                    .init(color: Palette.night.opacity(0.75), location: 0.75),
                    .init(color: Palette.night, location: 1),
                ], startPoint: .top, endPoint: .bottom)
            }
            .clipped()
            .accessibilityHidden(true)
        }
    }
}

/// A short label on a card ("84 min", "New episodes", "Request").
struct CardTag: View {
    let text: String

    var body: some View {
        Text(text)
            .bodyText(Metrics.pick(10.5, tv: 16), weight: 600)
            .foregroundStyle(Palette.ink)
            .padding(.horizontal, Metrics.pick(7, tv: 10))
            .padding(.vertical, Metrics.pick(2, tv: 4))
            .background(.ultraThinMaterial, in: Capsule())
            .background(Palette.night.opacity(0.6), in: Capsule())
            .padding(Metrics.pick(6, tv: 10))
            .accessibilityHidden(true)
    }
}

/// A title the server doesn't have, among a row's cards: its page, where it can be requested.
struct RequestPosterCard: View {
    let item: RequestSuggestion

    var body: some View {
        NavigationLink(value: Route.tmdbTitle(mediaType: item.mediaType, tmdbId: item.tmdbId)) {
            ArtView(art: Art(poster: item.poster, backdrop: nil, thumb: nil, bg: "#1C1F27", ink: "#F2F3F5"), title: item.title, shape: .poster, titleSize: Metrics.pick(14, tv: 22), pixelWidth: 340)
                .frame(width: Metrics.posterWidth, height: Metrics.posterHeight)
                .overlay(alignment: .bottomLeading) { CardTag(text: item.requested ? "Requested" : "Request") }
                .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
        }
        .buttonStyle(FocusRingStyle(radius: Radius.poster))
        .accessibilityLabel("\(item.title), not on the server, \(item.requested ? "requested" : "can be requested")")
    }
}

/// One category: what the library has, narrowed and sorted, and what it could ask for.
struct CategoryView: View {
    @Environment(AppModel.self) private var app
    let id: String
    @State private var kind = "all"
    @State private var chip: String?
    @State private var sort = "best"
    @State private var page = Loadable<CategoryPage>()
    @State private var more: [TitleCard] = []
    @State private var cursor: String?
    @State private var loadingMore = false
    @State private var asked: Set<String> = []
    /// The library shows its first rows until "Show all" (the design: three rows on a phone).
    @State private var showAll = false
    /// Apple TV: focus follows the "Show all" / "Show more" button, which moves to the end of the
    /// longer list and dragged the page to the bottom. Focus goes to the first new title instead.
    @FocusState private var focusedTitle: String?

    private static let sorts = [("best", "Best rated"), ("newest", "Newest"), ("added", "Recently added"), ("name", "A to Z")]
    private var items: [TitleCard] { (page.value?.items ?? []) + more }
    private var columnCount: Int { Metrics.isTV ? 7 : Metrics.isPad ? 5 : 3 }
    private var columns: [GridItem] { Array(repeating: GridItem(.flexible(), spacing: Metrics.pick(8, pad: 14, tv: 24)), count: columnCount) }
    private var shown: [TitleCard] { showAll ? items : Array(items.prefix(columnCount * (Metrics.isPhone ? 3 : 2))) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(16, tv: 28)) {
                if let p = page.value {
                    header(p)
                    filters(p)
                    if !p.narrow.isEmpty { narrow(p) }
                    library(p)
                    if !p.toRequest.isEmpty { requests(p) }
                } else if let e = page.error {
                    ErrorBanner(message: e) { Task { await load() } }.padding(.top, 140)
                } else {
                    Spinner().frame(maxWidth: .infinity).padding(.top, 200)
                }
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.bottom, 60)
        }
        .background(alignment: .top) {
            if let art = items.first(where: { $0.art.backdrop != nil })?.art {
                ZStack {
                    ArtView(art: art, title: "", shape: .backdrop, pixelWidth: 1600)
                        .mask(LinearGradient(stops: [.init(color: .black, location: 0.4), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
                    LinearGradient(stops: [
                        .init(color: Palette.night.opacity(0.7), location: 0),
                        .init(color: Palette.night.opacity(0.2), location: 0.35),
                        .init(color: Palette.night.opacity(0.85), location: 1),
                    ], startPoint: .top, endPoint: .bottom)
                }
                .frame(height: Metrics.pick(330, pad: 440, tv: 600))
                .clipped()
                .ignoresSafeArea(edges: [.top, .horizontal])
                .accessibilityHidden(true)
            }
        }
        // the design's plain night page, not the blurred ambient art other pages use
        .background(Palette.night.ignoresSafeArea())
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.hidden, for: .navigationBar)
        #endif
        .loadTask(id: "\(id)|\(kind)|\(chip ?? "")|\(sort)") { showAll = false; await load() }
    }

    private func header(_ p: CategoryPage) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
            Text(p.name)
                .display(Metrics.pick(34, pad: 46, tv: 80), weight: 700, scaled: true)
                .foregroundStyle(Palette.ink)
                .accessibilityAddTraits(.isHeader)
            Text(CategoryText.pageLine(p))
                .bodyText(Metrics.pick(14, tv: 24))
                .foregroundStyle(Palette.ink.opacity(0.75))
                .fixedSize(horizontal: false, vertical: true)
        }
        // the design puts the name 198pt from the top of the screen; the scroll view starts under the bar
        .padding(.top, Metrics.pick(96, pad: 150, tv: 240))
    }

    private func filters(_ p: CategoryPage) -> some View {
        HStack(spacing: Metrics.pick(8, tv: 12)) {
            if p.only == nil {
                ForEach([("all", "All"), ("shows", "Shows"), ("movies", "Movies")], id: \.0) { k in
                    Button { kind = k.0 } label: { Chip(label: k.1, selected: kind == k.0) }
                        .buttonStyle(FocusRingStyle(radius: 20))
                        .accessibilityAddTraits(kind == k.0 ? [.isButton, .isSelected] : [.isButton])
                }
            }
            Spacer()
            Menu {
                ForEach(Self.sorts, id: \.0) { s in
                    Button { sort = s.0 } label: {
                        if sort == s.0 { Label(s.1, systemImage: "checkmark") } else { Text(s.1) }
                    }
                }
            } label: {
                HStack(spacing: 4) {
                    Text(Self.sorts.first { $0.0 == sort }?.1 ?? "Best rated")
                    Image(systemName: "chevron.down").font(.system(size: Metrics.pick(12, tv: 18), weight: .semibold))
                }
                .bodyText(Metrics.pick(14, tv: 22), weight: 500)
                .foregroundStyle(Palette.ink.opacity(0.75))
                .frame(minHeight: Metrics.pick(32, tv: 56))
            }
            .accessibilityLabel("Sort")
        }
    }

    private func narrow(_ p: CategoryPage) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
            Text("Narrow it down").bodyText(Metrics.pick(13, tv: 22), weight: 600).foregroundStyle(Palette.ink.opacity(0.62))
            WrapLayout(spacing: Metrics.pick(8, tv: 12)) {
                ForEach(p.narrow) { n in
                    let on = chip == n.id
                    Button { chip = on ? nil : n.id } label: {
                        Text(n.name)
                            .bodyText(Metrics.pick(13.5, tv: 21), weight: 550)
                            .foregroundStyle(on ? Palette.night : Palette.ink)
                            .padding(.horizontal, Metrics.pick(12, tv: 22))
                            .frame(minHeight: Metrics.pick(34, tv: 56))
                            .background(on ? Palette.ink : .clear, in: Capsule())
                            .overlay(Capsule().strokeBorder(Color.white.opacity(on ? 0 : 0.22), lineWidth: 0.5))
                    }
                    .buttonStyle(FocusRingStyle(radius: 28))
                    .accessibilityAddTraits(on ? [.isButton, .isSelected] : [.isButton])
                }
            }
        }
    }

    private func library(_ p: CategoryPage) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            SectionTitle("In your library")
            if items.isEmpty {
                Text("Nothing in your library fits\(chip == nil ? "" : " with that filter") yet.")
                    .bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.ink2)
            } else {
                LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(10, tv: 30)) {
                    ForEach(shown) { t in
                        // the poster carries the name; under it just "Series · 2024" (the design)
                        NavigationLink(value: Route.title(t.id)) {
                            VStack(alignment: .leading, spacing: 6) {
                                ArtView(art: t.art, title: t.title, shape: .poster, titleSize: Metrics.pick(13, tv: 20), pixelWidth: 360)
                                    .aspectRatio(2 / 3, contentMode: .fit)
                                    .clipShape(RoundedRectangle(cornerRadius: Metrics.pick(7, tv: 10), style: .continuous))
                                Text(CategoryText.kindYear(t)).bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.ink.opacity(0.68)).lineLimit(1)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(7, tv: 10)))
                        .focused($focusedTitle, equals: t.id)
                        .accessibilityLabel("\(t.title), \(CategoryText.kindYear(t))")
                    }
                }
            }
            let folded = !showAll && p.libraryCount > shown.count
            if folded || cursor != nil {
                Button {
                    if folded {
                        let before = shown.count
                        showAll = true
                        focusTitle(at: before)
                        if items.count < p.libraryCount { Task { await loadMore() } }
                    } else {
                        let before = items.count
                        Task { await loadMore(); focusTitle(at: before) }
                    }
                } label: {
                    Text(loadingMore ? "Loading\u{2026}" : folded || p.libraryCount - items.count <= 200 ? "Show all \(p.libraryCount.formatted())" : "Show more")
                        .bodyText(Metrics.pick(14, tv: 22), weight: 600)
                        .foregroundStyle(Palette.ink)
                        .padding(.horizontal, Metrics.pick(18, tv: 30))
                        .padding(.vertical, Metrics.pick(10, tv: 16))
                        .background(Color.white.opacity(0.09), in: Capsule())
                }
                .buttonStyle(FocusRingStyle(radius: 24))
                .disabled(loadingMore)
                .frame(maxWidth: .infinity)
            }
        }
    }

    private func requests(_ p: CategoryPage) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            VStack(alignment: .leading, spacing: 3) {
                SectionTitle("Not on the server yet")
                Text("Popular in this category: ask and it arrives on its own")
                    .bodyText(Metrics.pick(12.5, tv: 20)).foregroundStyle(Palette.ink.opacity(0.65))
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(alignment: .top, spacing: Metrics.pick(10, tv: 24)) {
                    ForEach(p.toRequest) { r in
                        VStack(alignment: .leading, spacing: Metrics.pick(6, tv: 10)) {
                            NavigationLink(value: Route.tmdbTitle(mediaType: r.mediaType, tmdbId: r.tmdbId)) {
                                ArtView(art: Art(poster: r.poster, backdrop: nil, thumb: nil, bg: "#1C1F27", ink: "#F2F3F5"), title: r.title, shape: .poster, pixelWidth: 340)
                                    .frame(width: Metrics.pick(112, tv: 200), height: Metrics.pick(168, tv: 300))
                                    .clipShape(RoundedRectangle(cornerRadius: Metrics.pick(7, tv: 10), style: .continuous))
                                    .opacity(0.88)
                            }
                            .buttonStyle(FocusRingStyle(radius: Metrics.pick(7, tv: 10)))
                            .accessibilityLabel("\(r.title), not on the server")
                            Text(r.title).bodyText(Metrics.pick(12.5, tv: 20), weight: 600).foregroundStyle(Palette.ink).lineLimit(1)
                            let done = r.requested || asked.contains(r.id)
                            // the design's light, full-width button
                            Button { Task { await request(r) } } label: {
                                Text(done ? "Requested" : "Request")
                                    .bodyText(Metrics.pick(13, tv: 20), weight: 600)
                                    .foregroundStyle(done ? Palette.ink : Palette.night)
                                    .frame(maxWidth: .infinity, minHeight: Metrics.pick(32, tv: 52))
                                    .background(done ? Color.white.opacity(0.09) : Palette.ink, in: Capsule())
                            }
                            .buttonStyle(FocusRingStyle(radius: Metrics.pick(16, tv: 26)))
                            .disabled(done)
                            .accessibilityLabel(done ? "\(r.title): requested" : "Request \(r.title)")
                        }
                        .frame(width: Metrics.pick(112, tv: 200))
                    }
                }
                .padding(.vertical, Metrics.pick(4, tv: 16))
            }
            .scrollClipDisabled()
        }
    }

    private func load() async {
        let (k, c, s) = (kind, chip, sort)
        more = []
        await page.run(app: app) { try await $0.category(id, kind: k, with: c, sort: s) }
        cursor = page.value?.nextCursor
    }

    private func focusTitle(at index: Int) {
        #if os(tvOS)
        guard items.indices.contains(index) else { return }
        let id = items[index].id
        Task { @MainActor in
            await Task.yield()
            focusedTitle = id
        }
        #endif
    }

    private func loadMore() async {
        guard let client = app.client, let c = cursor else { return }
        loadingMore = true
        if let p = try? await client.category(id, kind: kind, with: chip, sort: sort, limit: 200, cursor: c) {
            more += p.items
            cursor = p.nextCursor
        }
        loadingMore = false
    }

    private func request(_ r: RequestSuggestion) async {
        guard let client = app.client else { return }
        if (try? await client.createRequest(mediaType: r.mediaType, tmdbId: r.tmdbId)) != nil {
            asked.insert(r.id)
        }
    }
}
