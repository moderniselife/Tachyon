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
    private var tabs: [AppSection] {
        let all = MoreView.phoneSections(app)
        // iOS shows five tabs at most, Search included: a sixth sends the rest to the system's
        // own More list. So four of ours (the fourth is our More page when there are more) and
        // Search beside them.
        let n = MoreView.barSections
        return all.count <= n + 1 ? all : Array(all.prefix(n)) + [.more]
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
            get: { tabs.contains(selection) || selection == .search ? selection : .home },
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

/// The phone's More tab: the sections that don't fit in the tab bar, as glass rows over the
/// ambient backdrop.
struct MoreView: View {
    @Environment(AppModel.self) private var app

    /// Sections in the phone's tab bar before our More tab (Search is a tab of its own).
    static let barSections = 3

    static func phoneSections(_ app: AppModel) -> [AppSection] {
        let visible = Set(app.visibleSections)
        // Search has its own tab (the floating bubble), never a place in the bar or under More.
        return AppSection.phoneOrder.filter { visible.contains($0) && $0 != .search }
    }

    private struct Entry: Identifiable {
        let id: String
        let title: String
        let symbol: String
        let route: Route
    }

    /// Libraries that are not a tab of their own (Recordings), then the sections that don't fit.
    private var entries: [Entry] {
        let libs = app.otherLibraries.map { Entry(id: "lib-\($0.id)", title: $0.name, symbol: $0.kind == .movies ? "film" : "tv", route: .library($0)) }
        let sections = Self.phoneSections(app).dropFirst(Self.barSections).map { Entry(id: $0.rawValue, title: $0.title, symbol: $0.symbol, route: .section($0)) }
        return libs + sections
    }

    var body: some View {
        let rest = entries
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text("More")
                    .display(30, weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                    .accessibilityAddTraits(.isHeader)
                    .padding(.top, 8)
                VStack(spacing: 0) {
                    ForEach(Array(rest.enumerated()), id: \.element.id) { i, entry in
                        // By value, like every other push: a view-built link inside a stack driven by a
                        // path is popped the moment something pushes a value (a title from Search, say).
                        NavigationLink(value: entry.route) {
                            HStack(spacing: 14) {
                                Image(systemName: entry.symbol)
                                    .font(.system(size: 18, weight: .semibold))
                                    .foregroundStyle(app.accentColor)
                                    .frame(width: 28)
                                Text(entry.title)
                                    .bodyText(17, weight: 500, style: .body)
                                    .foregroundStyle(Palette.text)
                                Spacer()
                                Image(systemName: "chevron.right")
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(Palette.muted)
                            }
                            .padding(.horizontal, 18)
                            .frame(minHeight: 54)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        if i < rest.count - 1 {
                            Divider().overlay(Color.white.opacity(0.08)).padding(.leading, 60)
                        }
                    }
                }
                .glassSurface(shape: RoundedRectangle(cornerRadius: 22, style: .continuous))
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.bottom, 40)
        }
        .ambientPage()
    }
}
