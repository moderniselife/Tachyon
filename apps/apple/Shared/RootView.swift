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
            case .needsProfile:
                #if os(iOS)
                ProfilePickerWithRotationTest()
                #else
                ProfilePickerView()
                #endif
            case .ready: MainShell()
            }
        }
        .background(Palette.bg.ignoresSafeArea())
        .environment(\.accent, app.accentColor)
        .tint(app.accentColor)
        .preferredColorScheme(.dark)
        .task {
            ImpressionSender.start(app)
            await app.bootstrap()
        }
        .task(id: app.phase) {
            app.syncTopShelf()
            if app.phase == .ready {
                await app.loadServerFeatures()
                await app.loadTaste()
            }
        }
        .sheet(isPresented: $bindable.showServers) {
            ServersView()
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        .sheet(item: $bindable.pendingPair) { link in
            PairLinkSheet(link: link)
        }
        .sheet(item: $bindable.pendingEmailSignIn) { link in
            EmailSignInSheet(link: link)
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        .sheet(item: $bindable.pendingInvite) { invite in
            JoinView(invite: invite)
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        .coverScreen(isPresented: $bindable.showTaste) {
            TasteView(editing: app.tasteEditing)
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        #if os(tvOS)
        .coverScreen(item: $bindable.playing, onDismiss: { app.refreshToken += 1; app.syncTopShelf() }) { target in
            PlayerScreen(titleId: target.titleId, queue: target.queue, fileId: target.fileId)
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        #else
        // iPhone, iPad and Mac: the player is a view over the app, not a cover, so it can shrink to a
        // small window and carry on while you browse (the same player, never restarted).
        .overlay { PlayerHost() }
        .onChange(of: app.playing) { _, p in
            if p == nil { app.refreshToken += 1; app.syncTopShelf() }
        }
        #endif
        .sheet(item: $bindable.partyInvite) { invite in
            JoinPartySheet(code: invite.code)
                .environment(app)
        }
        .coverScreen(item: $bindable.livePlaying) { target in
            LivePlayerScreen(channelId: target.channelId)
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        .coverScreen(item: $bindable.youtubePlaying) { target in
            YouTubePlayerScreen(videoId: target.videoId, restart: target.restart)
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        .coverScreen(isPresented: $bindable.showNowPlaying) {
            NowPlayingView()
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        .coverScreen(isPresented: $bindable.showAudiobook) {
            AudiobookPlayerView()
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        .alert("Tachyon", isPresented: Binding(get: { app.notice != nil }, set: { if !$0 { app.notice = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(app.notice ?? "")
        }
    }
}

enum AppSection: String, CaseIterable, Identifiable, Hashable {
    case home, liveTV, newHot, mine, shows, movies, watchlist, anime, youtube, music, photos, books, courses, collections, playlists, search, requests, downloads, settings
    /// The phone tab bar's fifth tab: every section that doesn't fit.
    case more

    var id: String { rawValue }

    var title: String {
        switch self {
        case .home: return "Home"
        case .newHot: return "New & Hot"
        case .mine: return "My Stuff"
        case .shows: return "Shows"
        case .movies: return "Movies"
        case .anime: return "Anime"
        case .liveTV: return "Live TV"
        case .youtube: return "YouTube"
        case .music: return "Music"
        case .photos: return "Photos"
        case .books: return "Books"
        case .courses: return "Courses"
        case .watchlist: return "My List"
        case .collections: return "Collections"
        case .playlists: return "Playlists"
        case .search: return "Search"
        case .requests: return "Requests"
        case .downloads: return "Downloads"
        case .settings: return "Settings"
        case .more: return "More"
        }
    }

    var symbol: String {
        switch self {
        case .home: return "house"
        case .newHot: return "flame"
        case .mine: return "person.crop.circle"
        case .shows: return "tv"
        case .movies: return "film"
        case .anime: return "sparkles.tv"
        case .liveTV: return "antenna.radiowaves.left.and.right"
        case .youtube: return "play.rectangle"
        case .music: return "music.note"
        case .photos: return "photo.on.rectangle"
        case .books: return "books.vertical"
        case .courses: return "graduationcap"
        case .watchlist: return "bookmark"
        case .collections: return "square.stack"
        case .playlists: return "list.bullet"
        case .search: return "magnifyingglass"
        case .requests: return "tray.and.arrow.down"
        case .downloads: return "arrow.down.circle"
        case .settings: return "gearshape"
        case .more: return "ellipsis"
        }
    }

    /// The phone tab bar (docs/design.md): four places, and Search beside them.
    static let phoneTabs: [AppSection] = [.home, .liveTV, .newHot, .mine]
}

/// Content for one section, plus the pushed destinations every section shares.
struct SectionContent: View {
    let section: AppSection

    var body: some View {
        content.miniPlayerInset()
    }

    @ViewBuilder
    private var content: some View {
        switch section {
        case .home: HomeView()
        case .newHot: NewHotView()
        case .mine: MyStuffView()
        case .shows: LibraryKindView(kind: .shows, name: "Shows")
        case .movies: LibraryKindView(kind: .movies, name: "Movies")
        case .anime: LibraryKindView(kind: .anime, name: "Anime")
        case .liveTV: LiveTVView()
        case .youtube: YouTubeView()
        case .music: MusicView()
        case .photos: PhotosView()
        case .books: BooksView()
        case .courses: CoursesView()
        case .watchlist: WatchlistView()
        case .collections: CollectionsView()
        case .playlists: PlaylistsView()
        case .search: SearchView()
        case .requests: RequestsView()
        case .downloads:
            #if !os(tvOS)
            DownloadsView()
            #else
            EmptyView()
            #endif
        case .settings: SettingsView()
        case .more: MyStuffView()
        }
    }
}

/// The page a `Route` opens. Shared by the stack's destinations and by chips that open a page themselves.
struct RouteDestination: View {
    let route: Route

    var body: some View {
        switch route {
        case .title(let id): TitleView(id: id).onAppear { ImpressionLog.shared.opened(titleId: id) }
        case .tmdbTitle(let mediaType, let tmdbId): TmdbTitleView(mediaType: mediaType, tmdbId: tmdbId)
        case .library(let lib): LibraryView(library: lib)
        case .collection(let id): CollectionView(id: id)
        case .playlist(let id): PlaylistView(id: id)
        case .album(let id): AlbumView(id: id)
        case .musicPlaylist(let id): MusicPlaylistView(id: id)
        case .artist(let id): ArtistView(id: id)
        case .book(let id): BookView(id: id)
        case .course(let id): CourseView(id: id)
        case .requests(let q): RequestsView(initialQuery: q)
        case .youtubeChannel(let id): YouTubeChannelView(id: id)
        case .category(let id): CategoryView(id: id)
        case .musicArtist(let id): MusicArtistRequestView(mbid: id)
        case .musicAlbum(let id): MusicAlbumRequestView(mbid: id)
        case .liveNetwork(let id): LiveNetworkView(id: id)
        case .section(let section):
            #if os(iOS)
            SectionContent(section: section)
                .navigationTitle(section.title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbarBackground(.hidden, for: .navigationBar)
            #else
            SectionContent(section: section)
            #endif
        }
    }
}

extension View {
    func tachyonDestinations() -> some View {
        navigationDestination(for: Route.self) { route in
            RouteDestination(route: route).tvBarInset()
        }
    }

    /// Apple TV: keeps the floating top bar's height clear at the top of a page. Nothing elsewhere.
    func tvBarInset() -> some View {
        modifier(TVBarInset())
    }
}

/// A section's main scroll view (Home, a library, Music...). On Apple TV it goes back to its top
/// when the remote's Back is pressed on the section (`tvScrollToTop` changes); elsewhere it is a
/// plain vertical ScrollView.
struct SectionScroll<Content: View>: View {
    @ViewBuilder let content: Content

    #if os(tvOS)
    @Environment(\.tvScrollToTop) private var request

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 0) {
                    Color.clear.frame(height: 0).id(Self.top)
                    content
                }
            }
            .onChange(of: request) {
                withAnimation(Motion.spring) { proxy.scrollTo(Self.top, anchor: .top) }
            }
        }
    }

    private static var top: String { "section-top" }
    #else
    // Exactly the plain scroll view the phone, iPad and Mac had: the system tab bar and its
    // scroll effects follow the page's own ScrollView.
    var body: some View {
        ScrollView { content }
    }
    #endif
}

private struct TVScrollToTopKey: EnvironmentKey {
    static let defaultValue = 0
}

private struct TVBarHeightKey: EnvironmentKey {
    static let defaultValue: CGFloat = 0
}

extension EnvironmentValues {
    /// Apple TV: changes when the section's page should scroll back to its top.
    var tvScrollToTop: Int {
        get { self[TVScrollToTopKey.self] }
        set { self[TVScrollToTopKey.self] = newValue }
    }

    /// The Apple TV top bar's height; 0 where there is none.
    var tvBarHeight: CGFloat {
        get { self[TVBarHeightKey.self] }
        set { self[TVBarHeightKey.self] = newValue }
    }
}

private struct TVBarInset: ViewModifier {
    @Environment(\.tvBarHeight) private var height

    func body(content: Content) -> some View {
        if height > 0 {
            content.safeAreaInset(edge: .top, spacing: 0) { Color.clear.frame(height: height) }
        } else {
            content
        }
    }
}

extension LibraryKind {
    /// One SF Symbol per library kind, the same pairing as the web Browse menu and the Android app.
    var symbol: String {
        switch self {
        case .movies: return "film"
        case .shows, .anime: return "tv"
        case .music: return "music.note"
        case .photos: return "photo"
        case .books: return "book"
        case .courses: return "graduationcap"
        case .live: return "antenna.radiowaves.left.and.right"
        case .other: return "tv"
        }
    }
}
