import SwiftUI
import TachyonKit

/// iPhone: bottom tab bar. iPad (regular width): sidebar split view.
struct MainShell: View {
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        if sizeClass == .regular {
            SidebarShell()
        } else {
            PhoneTabs()
        }
    }
}

private struct PhoneTabs: View {
    @State private var selection: AppSection = .home
    private let tabs: [AppSection] = [.home, .shows, .movies, .anime, .search]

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
        .toolbarBackground(Palette.surface, for: .tabBar)
        .toolbarBackground(.visible, for: .tabBar)
        .toolbarColorScheme(.dark, for: .tabBar)
    }
}

private struct SidebarShell: View {
    @State private var selection: AppSection? = .home

    var body: some View {
        NavigationSplitView {
            List(AppSection.allCases, selection: $selection) { section in
                Label(section.title, systemImage: section.symbol)
                    .tag(section)
                    .accessibilityLabel(section.title)
            }
            .navigationTitle("Tachyon")
            .scrollContentBackground(.hidden)
            .background(Palette.surface)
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
