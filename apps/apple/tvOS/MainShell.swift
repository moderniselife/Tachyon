import SwiftUI
import TachyonKit

/// Apple TV: a top bar (Home, the main libraries, a Libraries menu, Search, Settings) over every page.
struct MainShell: View {
    @Environment(AppModel.self) private var app
    @State private var selection: AppSection = .home
    @State private var path = NavigationPath()
    @State private var barHeight: CGFloat = 126
    /// Back pressed on a section's page: scroll it to the top and focus its tab, as tvOS tab bars do.
    @State private var scrollToTop = 0
    @FocusState private var barFocus: BarItem?
    @Namespace private var heroNamespace

    var body: some View {
        // The bar floats over every page (a title, a collection), not only the section roots;
        // choosing a section goes back to its root. Each page keeps the bar's height clear at its
        // top (art that runs under the bar ignores that, as on Home and title pages).
        ZStack(alignment: .top) {
            NavigationStack(path: $path) {
                SectionContent(section: selection)
                    .id(selection)
                    .environment(\.tvScrollToTop, scrollToTop)
                    .tvBarInset()
                    .background(Palette.night.ignoresSafeArea())
                    .focusScope(heroNamespace)
                    .environment(\.heroNamespace, heroNamespace)
                    .tachyonDestinations()
            }
            // Both halves are focus sections: down from any item of the bar lands on the page even
            // when nothing sits straight below it (the gear, the magnifying glass), and up from the
            // page always reaches the bar.
            .focusSection()
            TopBar(selection: Binding(get: { selection }, set: { s in
                path = NavigationPath()
                selection = s
            }), open: { path.append($0) }, focus: $barFocus)
            .focusSection()
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { barHeight = $0 }
        }
        .environment(\.tvBarHeight, barHeight)
        // Menu is handled here, around the page AND the bar, because the bar sits outside the
        // navigation stack: with focus on it a page's own handler never hears Menu and the app left.
        .onExitCommand(perform: exitAction)
        .onAppear(perform: openPendingLink)
        .onChange(of: app.pendingLink) { openPendingLink() }
        .onChange(of: app.pushRoute) { _, r in
            guard let r else { return }
            path.append(r)
            app.pushRoute = nil
        }
        .onChange(of: app.requestedSection) { _, s in
            guard let s else { return }
            path = NavigationPath()
            selection = s
            app.requestedSection = nil
        }
    }

    /// What Menu does: go back one page while one is open (focus anywhere, the bar included); on a
    /// section's own page go up to the bar, as tvOS tab bars do; with focus already on the bar
    /// there is nothing to handle, so the system takes it and leaves the app.
    private var exitAction: (() -> Void)? {
        if !path.isEmpty { return { path.removeLast() } }
        if barFocus == nil {
            return {
                scrollToTop += 1
                barFocus = BarItem(selection, pinned: TopBar.pinned)
            }
        }
        return nil
    }

    /// A link: a top shelf item (its title page, or straight into playback), a watch party (the
    /// join sheet, filled in) or a live channel (plays).
    private func openPendingLink() {
        guard let link = app.pendingLink else { return }
        app.pendingLink = nil
        switch link {
        case .title(let id):
            selection = .home
            path = NavigationPath()
            path.append(Route.title(id))
        case .play(let id):
            app.play(id)
        case .party(let code):
            app.partyInvite = PartyInvite(code: code)
        case .live(let id):
            app.playLive(id)
        case .shared(let kind, let id, _):
            selection = .home
            path = NavigationPath()
            path.append(kind == .album ? Route.album(id) : kind == .book ? Route.book(id) : Route.title(id))
        }
    }
}

/// What can hold focus in the bar: a section's tab, or the Libraries menu.
enum BarItem: Hashable {
    case section(AppSection)
    case libraries

    /// The bar item that shows `s`: its tab, or the Libraries menu for the sections in it.
    init(_ s: AppSection, pinned: [AppSection]) {
        self = pinned.contains(s) || s == .search ? .section(s) : .libraries
    }
}

/// Floating glass capsule: brand, Home and the main libraries, a Libraries menu with everything
/// else (as on the web's TV layout), search, settings, clock and profile. Fixed, never scrolling:
/// however many libraries a server has, the bar fits the screen.
private struct TopBar: View {
    @Environment(AppModel.self) private var app
    @Binding var selection: AppSection
    /// Opens a page over the current section (a library from the Libraries menu).
    let open: (Route) -> Void
    var focus: FocusState<BarItem?>.Binding
    @Namespace private var highlight

    /// Shown in the bar itself when the server has them; the rest go in the Libraries menu.
    static let pinned: [AppSection] = [.home, .shows, .movies, .liveTV, .newHot, .watchlist]
    /// Search starts the bar as an icon; Settings is the last thing in Browse.
    private static let tools: [AppSection] = [.search, .settings]
    /// The tabs sit 4 points apart: a standard ring gap would run over the next tab's pill.
    static let ringGap: CGFloat = 2

    private var bar: [AppSection] { Self.pinned.filter { app.visibleSections.contains($0) } }
    private var menu: [AppSection] {
        app.visibleSections.filter { !Self.pinned.contains($0) && !Self.tools.contains($0) && $0 != .mine } + [.settings]
    }

    var body: some View {
        HStack(spacing: 28) {
            Wordmark()
            Spacer(minLength: 12)
            HStack(spacing: 4) {
                tab(.search) {
                    Image(systemName: "magnifyingglass").font(.system(size: 24, weight: .medium))
                }
                .accessibilityLabel("Search")
                ForEach(bar) { section in
                    tab(section) { Text(section.title) }
                }
                if !menu.isEmpty || !app.otherLibraries.isEmpty {
                    let inMenu = menu.contains(selection)
                    Menu {
                        // Libraries that are not a section of their own (Recordings) open over the page.
                        ForEach(app.otherLibraries) { lib in
                            Button { open(.library(lib)) } label: {
                                Label(lib.name, systemImage: lib.kind.symbol)
                            }
                        }
                        ForEach(menu) { section in
                            Button { withAnimation(Motion.spring) { selection = section } } label: {
                                Label(section.title, systemImage: section.symbol)
                            }
                        }
                        // Apple TV has no My Stuff: type the code a friend sent to join their party.
                        Button { app.partyInvite = PartyInvite(code: "") } label: {
                            Label("Join a watch party", systemImage: "person.2")
                        }
                    } label: {
                        HStack(spacing: 10) {
                            // The current section's name when it is one of these, so the bar says where you are.
                            Text(inMenu ? selection.title : "Browse")
                            Image(systemName: "chevron.down").font(.system(size: 18, weight: .semibold))
                        }
                        .modifier(TabLabel(selected: inMenu, highlight: highlight))
                    }
                    .buttonStyle(FocusRingStyle(radius: 30, gap: TopBar.ringGap))
                    .focused(focus, equals: .libraries)
                    .accessibilityLabel(inMenu ? "Browse, showing \(selection.title)" : "Browse")
                }
            }
            .padding(6)
            .glassSurface(shape: Capsule())
            Spacer(minLength: 12)
            Text(Date.now, style: .time)
                .bodyText(22)
                .foregroundStyle(Palette.ink2)
                .fixedSize()
                .accessibilityHidden(true)
            Button { app.showServers = true } label: {
                Image(systemName: "server.rack")
                    .font(.system(size: 24, weight: .semibold))
                    .foregroundStyle(Palette.ink)
                    .frame(width: 56, height: 56)
                    .background(Palette.surface2, in: Circle())
            }
            .buttonStyle(FocusRingStyle(radius: 28))
            .accessibilityLabel("Switch server")
            Button { open(.tune) } label: {
                Image(systemName: "heart")
                    .font(.system(size: 24, weight: .semibold))
                    .foregroundStyle(Palette.ink)
                    .frame(width: 56, height: 56)
                    .background(Palette.surface2, in: Circle())
            }
            .buttonStyle(FocusRingStyle(radius: 28))
            .accessibilityLabel("Tune your recommendations")
            Button { app.switchProfile() } label: {
                ProfileAvatar(profile: app.profile, size: 56, fontSize: 22)
            }
            .buttonStyle(FocusRingStyle(radius: 28))
            .accessibilityLabel("Switch profile, currently \(app.profile?.name ?? "none")")
        }
        .lineLimit(1)
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, 24)
        .padding(.bottom, 12)
    }

    private func tab<L: View>(_ section: AppSection, @ViewBuilder label: () -> L) -> some View {
        Button { withAnimation(Motion.spring) { selection = section } } label: {
            label().modifier(TabLabel(selected: selection == section, highlight: highlight))
        }
        .buttonStyle(FocusRingStyle(radius: 30, gap: TopBar.ringGap))
        .focused(focus, equals: .section(section))
        .accessibilityLabel(section.title)
        .accessibilityAddTraits(selection == section ? [.isButton, .isSelected] : [.isButton])
    }
}

/// A bar item: its text, and the white pill that slides to the selected one.
private struct TabLabel: ViewModifier {
    let selected: Bool
    let highlight: Namespace.ID

    func body(content: Content) -> some View {
        content
            .bodyText(22, weight: selected ? 600 : 500, style: .headline)
            .foregroundStyle(selected ? Palette.night : Palette.ink2)
            .padding(.horizontal, 22)
            .padding(.vertical, 10)
            .background {
                if selected {
                    Capsule()
                        .fill(Palette.ink)
                        .matchedGeometryEffect(id: "navHighlight", in: highlight)
                }
            }
    }
}
