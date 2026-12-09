import SwiftUI
import TachyonKit

/// Compact width (iPhone, a foldable's outer display): bottom tab bar. Regular width (iPad, a foldable's
/// inner display): sidebar split view. The selected section and each section's navigation stack live
/// here, above the switch, so folding or unfolding keeps the user where they were.
struct MainShell: View {
    @Environment(AppModel.self) private var app
    @Environment(OfflineManager.self) private var offline
    @Environment(\.horizontalSizeClass) private var sizeClass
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
            } else if sizeClass == .regular {
                SidebarShell(selection: $selection, path: path(for:))
            } else {
                PhoneTabs(selection: $selection, path: path(for:))
            }
        }
        .task(id: app.phase) {
            if app.phase == .ready, !app.offlineOnly { await offline.resume() }
        }
        .fullScreenCover(item: $bindable.offlinePlaying) { item in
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
                .toolbar(.hidden, for: .navigationBar)
        }
    }
}

private struct PhoneTabs: View {
    @Environment(AppModel.self) private var app
    @Binding var selection: AppSection
    let path: (AppSection) -> Binding<NavigationPath>
    private var tabs: [AppSection] {
        let visible = Set(app.visibleSections)
        return AppSection.phoneOrder.filter { visible.contains($0) }
    }

    var body: some View {
        // The sidebar can have a section selected that the tab bar hides; show Home then.
        let current = Binding<AppSection>(
            get: { tabs.contains(selection) ? selection : .home },
            set: { selection = $0 }
        )
        TabView(selection: current) {
            ForEach(tabs) { section in
                NavigationStack(path: path(section)) {
                    SectionContent(section: section)
                        .tachyonDestinations()
                        .toolbar(.hidden, for: .navigationBar)
                }
                .tabItem { Label(section.title, systemImage: section.symbol) }
                .tag(section)
            }
        }
        .modifier(TabBarStyle())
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

private struct SidebarShell: View {
    @Environment(AppModel.self) private var app
    @Binding var selection: AppSection
    let path: (AppSection) -> Binding<NavigationPath>

    var body: some View {
        let listSelection = Binding<AppSection?>(get: { selection }, set: { if let s = $0 { selection = s } })
        NavigationSplitView {
            List(app.visibleSections, selection: listSelection) { section in
                Label(section.title, systemImage: section.symbol)
                    .tag(section)
                    .accessibilityLabel(section.title)
            }
            .navigationTitle("Tachyon")
            .scrollContentBackground(.hidden)
            .background(Palette.night)
        } detail: {
            NavigationStack(path: path(selection)) {
                SectionContent(section: selection)
                    .tachyonDestinations()
                    .toolbar(.hidden, for: .navigationBar)
            }
            .id(selection)
        }
        .navigationSplitViewStyle(.balanced)
    }
}
