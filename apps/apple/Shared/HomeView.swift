import SwiftUI
import TachyonKit

struct HeroNamespaceKey: EnvironmentKey {
    static let defaultValue: Namespace.ID? = nil
}

extension EnvironmentValues {
    var heroNamespace: Namespace.ID? {
        get { self[HeroNamespaceKey.self] }
        set { self[HeroNamespaceKey.self] = newValue }
    }
}

struct HomeView: View {
    @Environment(AppModel.self) private var app
    @State private var home = Loadable<HomeData>()
    /// Scrolled past the top: the header gets a frosted bar so rows don't run under its text.
    @State private var scrolled = false

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(22, pad: 28, tv: 30)) {
                if let data = home.value {
                    if let hero = data.hero {
                        HeroView(hero: hero)
                    } else {
                        Color.clear.frame(height: Metrics.pick(120, tv: 120))
                    }
                    // Continue watching (when there is one), then what's hot on the streaming
                    // services, then the rest
                    let lead = data.rows.first?.style == .landscape ? 1 : 0
                    ForEach(data.rows.prefix(lead)) { row in
                        if !row.items.isEmpty { MediaRow(row: row) }
                    }
                    ForEach(data.charts ?? []) { chart in
                        if !chart.items.isEmpty { ChartRow(chart: chart) }
                    }
                    ForEach(data.rows.dropFirst(lead)) { row in
                        if !row.items.isEmpty { MediaRow(row: row) }
                    }
                    if data.hero == nil && data.rows.allSatisfy({ $0.items.isEmpty }) {
                        ErrorBanner(message: "Nothing to show yet. Add a library on the server and it will appear here.")
                    }
                } else if let error = home.error {
                    ErrorBanner(message: error) { Task { await reload() } }
                        .padding(.top, 140)
                } else {
                    Spinner().padding(.top, 140)
                }
            }
            .padding(.bottom, 40)
            .background(GeometryReader { g in
                Color.clear.preference(key: HomeScrollKey.self, value: g.frame(in: .named("home")).minY)
            })
        }
        .coordinateSpace(name: "home")
        .onPreferenceChange(HomeScrollKey.self) { y in
            let s = y < -60
            if s != scrolled { withAnimation(.easeOut(duration: 0.2)) { scrolled = s } }
        }
        // The billboard runs up under the status bar (and, on TV, edge to edge; the rows keep
        // their own gutter, which is wider than the TV's safe area).
        .ignoresSafeArea(edges: Metrics.isTV ? [.top, .horizontal] : .top)
        .ambientPage()
        // What was played most recently (the billboard), or the first row item with art.
        .onChange(of: home.value?.hero?.card.art, initial: true) { _, art in
            app.setAmbient(art ?? home.value?.rows.lazy.flatMap(\.items).first { $0.art.backdrop ?? $0.art.thumb != nil }?.art)
        }
        #if os(iOS)
        .overlay(alignment: .top) { HomeHeader(scrolled: scrolled) }
        #endif
        .task(id: app.refreshToken) { await reload() }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
    }

    private func reload() async {
        await home.run(app: app) { try await $0.home() }
    }
}

private struct HomeScrollKey: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = nextValue() }
}

#if os(iOS)
struct HomeHeader: View {
    @Environment(AppModel.self) private var app
    @State private var showSettings = false
    var scrolled = false

    var body: some View {
        HStack {
            Text("Tachyon")
                .display(20, weight: 700)
                .foregroundStyle(Palette.ink)
                .accessibilityAddTraits(.isHeader)
            Spacer()
            Button {
                showSettings = true
            } label: {
                Text(String((app.profile?.name ?? "?").prefix(1)).uppercased())
                    .bodyText(16, weight: 600)
                    .foregroundStyle(Palette.ink)
                    .frame(width: 44, height: 44)
                    .glassSurface(shape: Circle())
            }
            .accessibilityLabel("Account and settings")
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, 8)
        .padding(.bottom, 10)
        .background {
            if scrolled {
                // Frosted from under the status bar down, fading out at the bottom edge.
                Rectangle()
                    .fill(.ultraThinMaterial)
                    .overlay(LinearGradient(colors: [Palette.night.opacity(0.55), Palette.night.opacity(0.2)], startPoint: .top, endPoint: .bottom))
                    .mask(LinearGradient(stops: [.init(color: .black, location: 0), .init(color: .black, location: 0.75), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
                    .ignoresSafeArea(edges: .top)
                    .transition(.opacity)
            }
        }
        .sheet(isPresented: $showSettings) {
            NavigationStack {
                SettingsView()
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Done") { showSettings = false }
                        }
                    }
            }
            .preferredColorScheme(.dark)
            .tint(app.accentColor)
            .environment(\.accent, app.accentColor)
        }
    }
}
#endif

struct MediaRow: View {
    @Environment(AppModel.self) private var app
    let row: Row

    /// Rows of things already started play straight away; the rest open the title page.
    private var playsDirectly: Bool { row.id == "continue" || row.id == "up-next" }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            SectionTitle(row.title).padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(row.items) { item in
                        cell(item)
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 14)
            }
            .scrollClipDisabled()
        }
    }

    @ViewBuilder
    private func cell(_ item: MediaCard) -> some View {
        let card = row.style == .landscape ? AnyView(LandscapeCard(card: item)) : AnyView(PosterCard(card: item))
        if playsDirectly && item.playable {
            Button { app.play(item.id) } label: { card }
                .buttonStyle(FocusRingStyle(radius: row.style == .landscape ? Radius.landscape : Radius.poster))
        } else {
            NavigationLink(value: Route.title(item.destinationId)) { card }
                .buttonStyle(FocusRingStyle(radius: row.style == .landscape ? Radius.landscape : Radius.poster))
        }
    }
}

// MARK: - Hero

/// Full-bleed billboard: backdrop edge to edge, scrim bottom-left, title, overview and actions.
struct HeroView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.heroNamespace) private var heroNamespace
    let hero: Hero
    @State private var added = false

    private var playId: String { hero.next?.id ?? hero.card.id }
    private var playLabel: String { Format.playLabel(next: hero.next, progress: hero.card.progress) }

    private var detailLine: String {
        guard let n = hero.next else { return hero.card.meta }
        var parts = [n.code]
        if let left = Format.left(positionMs: n.positionMs, durationMs: n.durationMs) { parts.append(left) }
        return parts.joined(separator: " \u{00B7} ")
    }

    private var metaLine: String {
        // The badge already says "New episode"; don't say it twice.
        let label = hero.label.caseInsensitiveCompare(hero.card.badge?.label ?? "") == .orderedSame ? "" : hero.label
        return [label, detailLine].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
    }

    var body: some View {
        // The billboard is as tall as most of the screen, but never shorter than its text (a
        // phone on its side is short). The picture sits behind, edge to edge past the notch; the
        // text stays inside the safe area.
        Color.clear
            .containerRelativeFrame(.vertical) { h, _ in Metrics.isTV ? h * 0.78 : max(h * 0.68, Metrics.pick(440, pad: 520, tv: 0)) }
            .frame(maxWidth: .infinity)
            .background {
                ArtView(art: hero.card.art, title: "", shape: .backdrop, pixelWidth: Metrics.isTV ? 1920 : 1000)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .clipped()
                    .overlay {
                        // Bottom-left scrim so the text always reads, fading into the night canvas below.
                        ZStack {
                            LinearGradient(stops: [.init(color: .clear, location: 0.35), .init(color: Palette.night.opacity(0.9), location: 1)], startPoint: .top, endPoint: .bottom)
                            LinearGradient(colors: [Palette.night.opacity(0.65), .clear], startPoint: .leading, endPoint: UnitPoint(x: 0.75, y: 0.5))
                        }
                    }
                    // Art and scrim fade out together into the ambient wash below rather than ending on an edge.
                    .mask(LinearGradient(stops: [.init(color: .black, location: 0.55), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
                    .ignoresSafeArea(edges: .horizontal)
            }
            .overlay(alignment: .bottomLeading) { text }
            .ignoresSafeArea(edges: .top)
            .padding(.bottom, -Metrics.pick(48, tv: 72))
            .accessibilityElement(children: .contain)
    }

    private var text: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            if let b = hero.card.badge { BadgePill(badge: b) }
            Text(hero.card.title)
                .display(Metrics.pick(40, pad: 64, tv: 96), weight: 700, scaled: true)
                .foregroundStyle(Palette.ink)
                .lineLimit(2)
                .minimumScaleFactor(0.6)
                .accessibilityAddTraits(.isHeader)
            if !metaLine.isEmpty {
                Text(metaLine)
                    .bodyText(Metrics.pick(14, tv: 22), weight: 500, style: .subheadline)
                    .foregroundStyle(Palette.ink2)
                    .lineLimit(1)
            }
            if let overview = hero.overview, !overview.isEmpty {
                Text(overview)
                    .bodyText(Metrics.pick(15, pad: 17, tv: 24), style: .callout)
                    .foregroundStyle(Palette.soft)
                    .lineLimit(Metrics.isTV ? 3 : 2)
                    .frame(maxWidth: Metrics.isTV ? 820 : 560, alignment: .leading)
            }
            HStack(spacing: Metrics.pick(10, tv: 20)) {
                Button { app.play(playId) } label: {
                    Label(playLabel, systemImage: "play.fill")
                }
                .buttonStyle(PrimaryButtonStyle())
                #if os(tvOS)
                .heroDefaultFocus(heroNamespace)
                #endif
                NavigationLink(value: Route.title(hero.card.id)) {
                    Text("More info")
                }
                .buttonStyle(SecondaryButtonStyle())
                Button {
                    guard !added, let client = app.client else { return }
                    added = true
                    Task {
                        do { try await client.setWatchlist(id: hero.card.id, on: true) } catch { added = false }
                    }
                } label: {
                    Image(systemName: added ? "checkmark" : "plus")
                        .font(.system(size: Metrics.pick(17, tv: 28), weight: .semibold))
                }
                .buttonStyle(GlassCircleButtonStyle(size: Metrics.pick(46, tv: 76)))
                .accessibilityLabel(added ? "Added to watchlist" : "Add to watchlist")
            }
            .padding(.top, 4)
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.bottom, Metrics.pick(48, tv: 72) + Metrics.pick(20, tv: 30))
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

#if os(tvOS)
private extension View {
    @ViewBuilder
    func heroDefaultFocus(_ ns: Namespace.ID?) -> some View {
        if let ns {
            self.prefersDefaultFocus(true, in: ns)
        } else {
            self
        }
    }
}
#endif
