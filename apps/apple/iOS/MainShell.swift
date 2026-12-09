import SwiftUI
import TachyonKit

/// iPhone: bottom tab bar. iPad (regular width): sidebar split view.
struct MainShell: View {
    @Environment(AppModel.self) private var app
    @Environment(OfflineManager.self) private var offline
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        @Bindable var bindable = app
        Group {
            if app.offlineOnly {
                OfflineShell()
            } else if sizeClass == .regular {
                SidebarShell()
            } else {
                PhoneTabs()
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
    @State private var selection: AppSection = .home
    private var tabs: [AppSection] {
        let visible = Set(app.visibleSections)
        return AppSection.phoneOrder.filter { visible.contains($0) }
    }

    var body: some View {
        TabView(selection: $selection) {
            ForEach(tabs) { section in
                NavigationStack {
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
    @State private var selection: AppSection? = .home

    var body: some View {
        NavigationSplitView {
            List(app.visibleSections, selection: $selection) { section in
                Label(section.title, systemImage: section.symbol)
                    .tag(section)
                    .accessibilityLabel(section.title)
            }
            .navigationTitle("Tachyon")
            .scrollContentBackground(.hidden)
            .background(Palette.night)
        } detail: {
            NavigationStack {
                SectionContent(section: selection ?? .home)
                    .tachyonDestinations()
                    .toolbar(.hidden, for: .navigationBar)
            }
            .id(selection)
        }
        .navigationSplitViewStyle(.balanced)
    }
}
