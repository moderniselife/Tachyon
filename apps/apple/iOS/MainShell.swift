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
        .toolbarBackground(Palette.surface, for: .tabBar)
        .toolbarBackground(.visible, for: .tabBar)
        .toolbarColorScheme(.dark, for: .tabBar)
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
