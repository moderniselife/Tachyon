import SwiftUI
import TachyonKit

/// Apple TV: a top tab bar (Home, Shows, Movies, Anime, Search, Settings) over the section content.
struct MainShell: View {
    @Environment(AppModel.self) private var app
    @State private var selection: AppSection = .home
    @State private var path = NavigationPath()
    @Namespace private var heroNamespace

    var body: some View {
        NavigationStack(path: $path) {
            SectionContent(section: selection)
                .id(selection)
                .safeAreaInset(edge: .top, spacing: 0) {
                    TopBar(selection: $selection)
                }
                .background(Palette.night.ignoresSafeArea())
                .focusScope(heroNamespace)
                .environment(\.heroNamespace, heroNamespace)
                .tachyonDestinations()
        }
        .onAppear(perform: openPendingLink)
        .onChange(of: app.pendingLink) { openPendingLink() }
    }

    /// A top shelf item: its title page, or straight into playback.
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
        }
    }
}

/// Floating glass capsule: brand, sections with a sliding glass highlight, clock and profile.
private struct TopBar: View {
    @Environment(AppModel.self) private var app
    @Binding var selection: AppSection
    @Namespace private var highlight

    var body: some View {
        HStack(spacing: 28) {
            Wordmark()
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(app.visibleSections) { section in
                        Button { withAnimation(Motion.spring) { selection = section } } label: {
                            Group {
                                if section == .search {
                                    Image(systemName: "magnifyingglass").font(.system(size: 24, weight: .medium))
                                } else {
                                    Text(section.title)
                                }
                            }
                            .bodyText(22, weight: 500, style: .headline)
                            .foregroundStyle(selection == section ? Palette.ink : Palette.ink2)
                            .padding(.horizontal, 22)
                            .padding(.vertical, 10)
                            .background {
                                if selection == section {
                                    Capsule()
                                        .fill(Color.white.opacity(0.16))
                                        .matchedGeometryEffect(id: "navHighlight", in: highlight)
                                }
                            }
                        }
                        .buttonStyle(FocusRingStyle(radius: 30))
                        .accessibilityLabel(section.title)
                        .accessibilityAddTraits(selection == section ? [.isButton, .isSelected] : [.isButton])
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 14)
            }
            .scrollClipDisabled()
            Spacer(minLength: 0)
            Text(Date.now, style: .time)
                .bodyText(22)
                .foregroundStyle(Palette.ink2)
                .accessibilityHidden(true)
            Button { app.switchProfile() } label: {
                Text(String((app.profile?.name ?? "?").prefix(1)).uppercased())
                    .bodyText(22, weight: 600)
                    .foregroundStyle(Palette.ink)
                    .frame(width: 56, height: 56)
                    .background(Color.white.opacity(0.12), in: Circle())
            }
            .buttonStyle(FocusRingStyle(radius: 28))
            .accessibilityLabel("Switch profile, currently \(app.profile?.name ?? "none")")
        }
        .padding(.horizontal, 36)
        .padding(.vertical, 8)
        .glassSurface(shape: Capsule())
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, 24)
        .padding(.bottom, 12)
    }
}
