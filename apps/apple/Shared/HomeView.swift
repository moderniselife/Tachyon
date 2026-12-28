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
                            #if os(tvOS)
                            .overlay(alignment: .topTrailing) { HomeChips().padding(.trailing, Metrics.gutter).padding(.top, 150) }
                            #endif
                    } else {
                        Color.clear.frame(height: Metrics.pick(120, tv: 120))
                    }
                    TunePromptCard()
                    WhatToWatchCard()
                    // One Top 10 (the server's country) under the hero, or under Continue watching
                    // when that comes first; the rest are in New & Hot.
                    let top = (data.charts ?? []).first(where: { !$0.items.isEmpty })
                    let firstRow = data.rows.first { !$0.items.isEmpty }?.id
                    let chartAfter = firstRow == "continue" ? "continue" : nil
                    if let top, chartAfter == nil { ChartRow(chart: top, seeAll: true) }
                    // the mood tiles and the band follow the row they name (the first category row)
                    let anchor = data.moods?.after ?? data.band?.after
                    let anchored = anchor.map { a in data.rows.contains { $0.id == a && !$0.items.isEmpty } } ?? false
                    ForEach(data.rows) { row in
                        if !row.items.isEmpty { MediaRow(row: row, about: data.about?[row.id]) }
                        if let top, row.id == chartAfter { ChartRow(chart: top, seeAll: true) }
                        if anchored && row.id == anchor { homeExtras(data) }
                    }
                    if !anchored { homeExtras(data) }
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
        // iOS 18+ reports scrolling directly (the geometry preference above can miss it there)
        .scrolledPast(60, into: $scrolled)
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

    @ViewBuilder
    private func homeExtras(_ data: HomeData) -> some View {
        if let moods = data.moods { MoodTilesView(moods: moods) }
        if let band = data.band { BandView(band: band) }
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
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Wordmark()
                Spacer()
                NavigationLink(value: Route.tune) {
                    Image(systemName: "heart")
                        .font(.system(size: 20, weight: .semibold))
                        .foregroundStyle(Palette.ink)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("Tune your recommendations")
                Button {
                    showSettings = true
                } label: {
                    ProfileAvatar(profile: app.profile, size: 32, fontSize: 14)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("Account and settings")
            }
            // All / Shows / Movies / Categories as frosted pills (the Categories sheet holds the rest).
            ScrollView(.horizontal, showsIndicators: false) { HomeChips() }
                .scrollClipDisabled()
            .buttonStyle(.plain)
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
                    .ignoresSafeArea(edges: [.top, .horizontal])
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
    /// What Home says about the row: a line under the title, the category it opens, card labels
    /// and a title to request (after the third card).
    var about: RowAbout? = nil

    /// Rows of things already started play straight away; the rest open the title page.
    private var playsDirectly: Bool { row.id == "continue" || row.id == "up-next" }
    /// On a TV, category rows are wide stills (the design's TV Home).
    private var landscape: Bool { row.style == .landscape || (Metrics.isTV && row.id.hasPrefix("category:")) }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            VStack(alignment: .leading, spacing: Metrics.pick(3, tv: 6)) {
                if let c = about?.category {
                    NavigationLink(value: Route.category(c)) { RowTitleLink(title: row.title) }
                        .buttonStyle(.plain)
                } else {
                    SectionTitle(row.title)
                }
                if let line = about?.subtitle {
                    Text(line).bodyText(Metrics.pick(12.5, tv: 20)).foregroundStyle(Palette.ink.opacity(0.62))
                }
            }
            .padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(Array(row.items.enumerated()), id: \.element.id) { i, item in
                        cell(item)
                            .impression(item.destinationId, surface: row.id, slot: i)
                        if i == min(2, row.items.count - 1) && !landscape {
                            ForEach(about?.requests ?? []) { RequestPosterCard(item: $0) }
                        }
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
        let tag = about?.tags[item.id]
        let card = landscape
            ? AnyView(LandscapeCard(card: item))
            : AnyView(PosterCard(card: item).overlay(alignment: .topLeading) {
                if let tag { CardTag(text: tag).offset(y: Metrics.posterHeight - Metrics.pick(30, tv: 44)) }
            })
        if playsDirectly && item.playable {
            let resume = Button { app.play(item.id) } label: { card }
                .buttonStyle(FocusRingStyle(radius: landscape ? Radius.landscape : Radius.poster))
                // Resuming is the tap; the (i) (touch) opens the page to choose another episode.
                .overlay(alignment: .topTrailing) {
                    CardInfoButton(id: item.destinationId, title: item.episode?.showTitle ?? item.title)
                }
            #if os(tvOS)
            if row.id == "continue" {
                // Apple TV: holding Select opens the show or movie page straight away. (iPhone and
                // iPad have the (i) on the card and keep their menu.)
                resume.onLongPressGesture(minimumDuration: 0.5) { app.pushRoute = .title(item.destinationId) }
            } else {
                resume.contextMenu {
                    Button { app.play(item.id) } label: { Label("Play", systemImage: "play.fill") }
                    NavigationLink(value: Route.title(item.destinationId)) { Label("More about \(item.episode?.showTitle ?? item.title)", systemImage: "info.circle") }
                }
            }
            #else
            resume.contextMenu {
                Button { app.play(item.id) } label: { Label("Play", systemImage: "play.fill") }
                NavigationLink(value: Route.title(item.destinationId)) { Label("More about \(item.episode?.showTitle ?? item.title)", systemImage: "info.circle") }
            }
            #endif
        } else {
            NavigationLink(value: Route.title(item.destinationId)) { card }
                .buttonStyle(FocusRingStyle(radius: landscape ? Radius.landscape : Radius.poster))
        }
    }
}

// MARK: - Opening a title from its card

/// A layer that opens a title's page when the card under its buttons is tapped. Laid below the
/// buttons so they keep their own taps; its words sit over it with hit testing off. Apple TV
/// leaves it out: the remote's Select on the card keeps its buttons (Play, More info) and focus
/// order as they are.
struct OpensTitle: View {
    let id: String
    let title: String

    var body: some View {
        #if os(tvOS)
        EmptyView()
        #else
        NavigationLink(value: Route.title(id)) {
            Color.clear.contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("More about \(title)")
        #endif
    }
}

/// The small (i) on a Continue watching card: opens the title so another episode can be picked.
/// Touch only; on Apple TV a long press of Select opens the same page.
private struct CardInfoButton: View {
    let id: String
    let title: String

    var body: some View {
        #if os(tvOS)
        EmptyView()
        #else
        NavigationLink(value: Route.title(id)) {
            Image(systemName: "info")
                .font(.system(size: 13, weight: .bold))
                .foregroundStyle(Palette.ink)
                .frame(width: 28, height: 28)
                .glassSurface(shape: Circle())
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(2)
        .accessibilityLabel("More about \(title)")
        #endif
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
                            // a scrim at the top keeps the header legible over bright art
                            LinearGradient(stops: [.init(color: Palette.night.opacity(0.7), location: 0), .init(color: .clear, location: 0.26), .init(color: .clear, location: 0.45), .init(color: Palette.night.opacity(0.9), location: 1)], startPoint: .top, endPoint: .bottom)
                            if !Metrics.isPhone {
                                LinearGradient(colors: [Palette.night.opacity(0.85), Palette.night.opacity(0.5), .clear], startPoint: .leading, endPoint: UnitPoint(x: 0.7, y: 0.5))
                            }
                        }
                    }
                    // Art and scrim fade out together into the ambient wash below rather than ending on an edge.
                    .mask(LinearGradient(stops: [.init(color: .black, location: 0.55), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
                    .ignoresSafeArea(edges: .horizontal)
            }
            .overlay { OpensTitle(id: hero.card.id, title: hero.card.title) }
            .overlay(alignment: Metrics.isPhone ? .bottom : .bottomLeading) { text }
            .ignoresSafeArea(edges: .top)
            .padding(.bottom, -Metrics.pick(48, tv: 72))
            .accessibilityElement(children: .contain)
    }

    private var text: some View {
        VStack(alignment: Metrics.isPhone ? .center : .leading, spacing: Metrics.pick(10, tv: 18)) {
            if let b = hero.card.badge { BadgePill(badge: b) }
            Text(hero.card.title)
                .display(Metrics.pick(32, pad: 64, tv: 104), weight: 600, scaled: true)
                .foregroundStyle(Palette.ink)
                .multilineTextAlignment(Metrics.isPhone ? .center : .leading)
                .lineLimit(2)
                .minimumScaleFactor(0.6)
                .allowsHitTesting(false)
                .accessibilityAddTraits(.isHeader)
            if !metaLine.isEmpty {
                Text(metaLine)
                    .bodyText(Metrics.pick(14, tv: 22), weight: 500, style: .subheadline)
                    .foregroundStyle(Palette.ink2)
                    .lineLimit(1)
                    .allowsHitTesting(false)
            }
            if let overview = hero.overview, !overview.isEmpty, !Metrics.isPhone {
                Text(overview)
                    .bodyText(Metrics.pick(15, pad: 17, tv: 24), style: .callout)
                    .foregroundStyle(Palette.soft)
                    .lineLimit(Metrics.isTV ? 3 : 2)
                    .frame(maxWidth: Metrics.isTV ? 820 : 560, alignment: .leading)
                    .allowsHitTesting(false)
            }
            HStack(spacing: Metrics.pick(10, tv: 20)) {
                Button { app.play(playId) } label: {
                    Label(playLabel, systemImage: "play.fill")
                }
                .buttonStyle(PrimaryButtonStyle())
                #if os(tvOS)
                .heroDefaultFocus(heroNamespace)
                #endif
                if !Metrics.isPhone {
                    NavigationLink(value: Route.title(hero.card.id)) {
                        Text("More info")
                    }
                    .buttonStyle(SecondaryButtonStyle())
                }
                Button {
                    guard !added, let client = app.client else { return }
                    added = true
                    Task {
                        do {
                            try await client.setWatchlist(id: hero.card.id, on: true)
                            // Home's watchlist row (and My List) show it straight away
                            app.refreshToken += 1
                        } catch { added = false }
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
        .frame(maxWidth: .infinity, alignment: Metrics.isPhone ? .center : .leading)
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

extension View {
    /// Sets `flag` once the scroll view has scrolled `distance` points, for a header that goes
    /// frosted when there's content under it.
    @ViewBuilder
    func scrolledPast(_ distance: CGFloat, into flag: Binding<Bool>) -> some View {
        if #available(iOS 18, tvOS 18, macOS 15, *) {
            onScrollGeometryChange(for: Bool.self) { g in
                g.contentOffset.y + g.contentInsets.top > distance
            } action: { _, s in
                if s != flag.wrappedValue { withAnimation(.easeOut(duration: 0.2)) { flag.wrappedValue = s } }
            }
        } else {
            self
        }
    }
}
