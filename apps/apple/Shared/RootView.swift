import SwiftUI
import TachyonKit

/// Switches between onboarding screens and the platform's main shell, and hosts the player.
struct RootView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        @Bindable var bindable = app
        Group {
            switch app.phase {
            case .launching: SplashView()
            case .needsServer: ServerEntryView()
            case .needsLogin: LoginView()
            case .needsProfile: ProfilePickerView()
            case .ready: MainShell()
            }
        }
        .background(Palette.bg.ignoresSafeArea())
        .environment(\.accent, app.accentColor)
        .tint(app.accentColor)
        .preferredColorScheme(.dark)
        .task { await app.bootstrap() }
        .task(id: app.phase) { if app.phase == .ready { await app.loadLibraries() } }
        .fullScreenCover(item: $bindable.playing, onDismiss: { app.refreshToken += 1 }) { target in
            PlayerScreen(titleId: target.titleId)
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
    }
}

enum AppSection: String, CaseIterable, Identifiable, Hashable {
    case home, shows, movies, anime, search, settings

    var id: String { rawValue }

    var title: String {
        switch self {
        case .home: return "Home"
        case .shows: return "Shows"
        case .movies: return "Movies"
        case .anime: return "Anime"
        case .search: return "Search"
        case .settings: return "Settings"
        }
    }

    var symbol: String {
        switch self {
        case .home: return "house"
        case .shows: return "tv"
        case .movies: return "film"
        case .anime: return "sparkles.tv"
        case .search: return "magnifyingglass"
        case .settings: return "gearshape"
        }
    }
}

/// Content for one section, plus the pushed destinations every section shares.
struct SectionContent: View {
    let section: AppSection

    var body: some View {
        switch section {
        case .home: HomeView()
        case .shows: LibraryKindView(kind: .shows, name: "Shows")
        case .movies: LibraryKindView(kind: .movies, name: "Movies")
        case .anime: LibraryKindView(kind: .anime, name: "Anime")
        case .search: SearchView()
        case .settings: SettingsView()
        }
    }
}

extension View {
    func tachyonDestinations() -> some View {
        navigationDestination(for: Route.self) { route in
            switch route {
            case .title(let id): TitleView(id: id)
            case .library(let lib): LibraryView(library: lib)
            }
        }
    }
}
