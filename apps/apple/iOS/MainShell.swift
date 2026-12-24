import SwiftUI
import TachyonKit

/// Compact width (iPhone in any orientation, a foldable's outer display): bottom tab bar. Regular width
/// (iPad, a foldable's inner display): sidebar split view. The selected section and each section's navigation stack live
/// here, above the switch, so folding or unfolding keeps the user where they were.
struct MainShell: View {
    @Environment(AppModel.self) private var app
    @Environment(OfflineManager.self) private var offline
    #if os(macOS)
    // A Mac window always has room for the sidebar.
    private let sizeClass: UserInterfaceSizeClass? = .regular
    private let heightClass: UserInterfaceSizeClass? = .regular
    #else
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.verticalSizeClass) private var heightClass
    #endif
    @State private var selection: AppSection = .home
    @State private var paths: [AppSection: NavigationPath] = [:]

    private func path(for section: AppSection) -> Binding<NavigationPath> {
        Binding(get: { paths[section] ?? NavigationPath() }, set: { paths[section] = $0 })
    }

    /// A link: a watch party (the join sheet, filled in), a live channel (plays), a title page.
    private func openPendingLink() {
        guard !app.offlineOnly, let link = app.pendingLink else { return }
        app.pendingLink = nil
        switch link {
        case .title(let id):
            selection = .home
            path(for: .home).wrappedValue.append(Route.title(id))
        case .play(let id):
            app.play(id)
        case .party(let code):
            app.partyInvite = PartyInvite(code: code)
        case .live(let id):
            app.playLive(id)
        case .shared(let kind, let id, let server):
            if let server, !TopShelfLink.sameServer(server, app.serverDisplay) {
                app.linkNotice = "This link is for the Tachyon server at \(server), but you're signed in to a different one. Switch servers in Settings, then open the link again."
                return
            }
            selection = .home
            path(for: .home).wrappedValue.append(kind == .album ? Route.album(id) : kind == .book ? Route.book(id) : Route.title(id))
        }
    }

    var body: some View {
        @Bindable var bindable = app
        Group {
            if app.offlineOnly {
                OfflineShell()
            } else if sizeClass == .regular && heightClass != .compact {
                // A large iPhone on its side reports regular width too, but compact height: a
                // sidebar would take half its short screen, so it keeps the tab bar.
                SidebarShell(selection: $selection, path: path(for:))
            } else {
                #if os(macOS)
                SidebarShell(selection: $selection, path: path(for:))
                #else
                PhoneTabs(selection: $selection, path: path(for:))
                #endif
            }
        }
        .task(id: app.phase) {
            if app.phase == .ready, !app.offlineOnly { await offline.resume() }
        }
        .onChange(of: app.requestedSection) { _, s in
            guard let s else { return }
            selection = s
            app.requestedSection = nil
        }
        .onAppear(perform: openPendingLink)
        .onChange(of: app.pendingLink) { openPendingLink() }
        .alert("Another server", isPresented: Binding(get: { app.linkNotice != nil }, set: { if !$0 { app.linkNotice = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(app.linkNotice ?? "") }
        .onChange(of: app.pushRoute) { _, r in
            guard let r else { return }
            path(for: selection).wrappedValue.append(r)
            app.pushRoute = nil
        }
        .coverScreen(item: $bindable.offlinePlaying) { item in
            OfflinePlayerScreen(item: item)
                .environment(app)
                .environment(offline)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
    }
}

/// No server: the downloads on this device, and nothing else.
private struct OfflineShell: View {
    var body: some View {
        NavigationStack {
            DownloadsView()
                .hideNavigationBar()
        }
    }
}

#if !os(macOS)
private struct PhoneTabs: View {
    @Environment(AppModel.self) private var app
    @Binding var selection: AppSection
    let path: (AppSection) -> Binding<NavigationPath>
    /// Home, Live TV, New & Hot, My Stuff, and Search beside them: five, iOS's limit, so the system
    /// never adds a More tab of its own (docs/design.md).
    private var tabs: [AppSection] {
        let visible = Set(app.visibleSections)
        return AppSection.phoneTabs.filter { visible.contains($0) }
    }

    private func stack(_ section: AppSection) -> some View {
        NavigationStack(path: path(section)) {
            SectionContent(section: section)
                .tachyonDestinations()
                .hideNavigationBar()
        }
    }

    var body: some View {
        // The sidebar can have a section selected that the tab bar hides; show Home then.
        let current = Binding<AppSection>(
            get: { tabs.contains(selection) || selection == .search ? selection : (tabs.contains(.mine) ? .mine : .home) },
            set: { selection = $0 }
        )
        if #available(iOS 18, *) {
            // Search is its own tab with the search role: on iOS 26 it floats as a separate glass
            // bubble beside the bar, as in Apple's own apps.
            TabView(selection: current) {
                ForEach(tabs) { section in
                    Tab(section.title, systemImage: section.symbol, value: section) { stack(section) }
                }
                Tab(value: AppSection.search, role: .search) { stack(.search) }
            }
            .modifier(TabBarStyle())
        } else {
            TabView(selection: current) {
                ForEach(tabs + [.search]) { section in
                    stack(section)
                        .tabItem { Label(section.title, systemImage: section.symbol) }
                        .tag(section)
                }
            }
            .modifier(TabBarStyle())
        }
    }
}

/// iOS 26 keeps the system floating Liquid Glass tab bar; earlier versions get a frosted bar.
private struct TabBarStyle: ViewModifier {
    @ViewBuilder
    func body(content: Content) -> some View {
        if #available(iOS 26, *) {
            content
        } else {
            content
                .toolbarBackground(.ultraThinMaterial, for: .tabBar)
                .toolbarBackground(.visible, for: .tabBar)
                .toolbarColorScheme(.dark, for: .tabBar)
        }
    }
}
#endif

private struct SidebarShell: View {
    @Environment(AppModel.self) private var app
    @Binding var selection: AppSection
    let path: (AppSection) -> Binding<NavigationPath>

    var body: some View {
        let listSelection = Binding<AppSection?>(get: { selection }, set: { if let s = $0 { selection = s } })
        NavigationSplitView {
            List(selection: listSelection) {
                ForEach(app.visibleSections) { section in
                    Label(section.title, systemImage: section.symbol)
                        .tag(section)
                        .accessibilityLabel(section.title)
                }
                // Libraries that are not a tab of their own (Recordings): opened over the current section.
                if !app.otherLibraries.isEmpty {
                    Section("More libraries") {
                        ForEach(app.otherLibraries) { lib in
                            Button { path(selection).wrappedValue.append(Route.library(lib)) } label: {
                                Label(lib.name, systemImage: lib.kind == .movies ? "film" : "tv")
                            }
                        }
                    }
                }
            }
            .navigationTitle("Tachyon")
            .scrollContentBackground(.hidden)
            .background(Palette.night)
        } detail: {
            NavigationStack(path: path(selection)) {
                SectionContent(section: selection)
                    .tachyonDestinations()
                    .hideNavigationBar()
            }
            .id(selection)
        }
        .navigationSplitViewStyle(.balanced)
    }
}

