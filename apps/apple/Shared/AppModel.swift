import SwiftUI
#if os(tvOS)
import TVServices
#endif
import TachyonKit
import Observation

enum Route: Hashable {
    /// Tune your recommendations: the heart next to the profile picture.
    case tune
    /// "Not sure what to watch?": questions, then a pick.
    case whatToWatch
    case title(String)
    /// A movie or show the library doesn't have (a chart entry, a search result, a request): TMDB's page for it.
    case tmdbTitle(mediaType: String, tmdbId: Int)
    case library(Library)
    case collection(String)
    case playlist(String)
    case album(String)
    /// One of the person's music playlists.
    case musicPlaylist(String)
    case artist(String)
    case book(String)
    /// A course's page: sections, lessons and progress.
    case course(String)
    /// Requests (Seerr) with a search already typed, from "Request it" on an empty library search.
    case requests(String)
    /// A whole section pushed from the phone's More page (Watchlist, Collections, ...).
    case section(AppSection)
    /// A YouTube channel's videos (`UC…` id or `@handle`).
    case youtubeChannel(String)
    /// A category's page (`GET /categories/{id}`).
    case category(String)
    /// An artist or album the server doesn't have: songs and albums to request (MusicBrainz ids).
    case musicArtist(String)
    case musicAlbum(String)
    /// A Live TV network's page: its channels with what is on now and next.
    case liveNetwork(String)
}

struct PlayTarget: Identifiable, Hashable {
    let id = UUID()
    let titleId: String
    /// A server play queue (playlist, collection) this item belongs to.
    var queue: QueueCursor?
    /// Play this version (file) of the title instead of the server's default.
    var fileId: String?
    /// Set when the title is a lesson of this course: the player keeps the course's speed and its autoplay stays inside the course.
    var courseId: String?
    /// The course's saved playback speed.
    var courseSpeed: Double?
}

struct YouTubeTarget: Identifiable, Hashable {
    let id = UUID()
    let videoId: String
    var restart = false
}

struct PartyInvite: Identifiable, Hashable {
    let code: String
    var id: String { code }
}

struct LiveTarget: Identifiable, Hashable {
    let id = UUID()
    let channelId: String
}

@MainActor
@Observable
final class AppModel {
    enum Phase { case launching, needsServer, needsLogin, needsProfile, ready }

    var phase: Phase = .launching
    var client: TachyonClient?
    var user: User?
    var profiles: [Profile] = []
    var profile: Profile?
    var accent: Accent
    var setupNeeded = false
    var serverText: String
    var errorMessage: String?
    var busy = false
    var libraries: [Library] = []
    var liveStatus: LiveStatus?
    var requestsStatus: RequestsStatus?
    /// Settings: turn loud titles down to a common level.
    var evenOutVolume: Bool
    /// Settings: keep 5.1 surround as it is. nil is Automatic (by what the audio output takes), true On, false Off (the server mixes it down to stereo).
    var keepSurround: Bool?
    /// Settings: show the AirPlay button in the player (iPhone and iPad).
    var showCastButton: Bool
    /// Settings: "Who's watching?" each time the app starts.
    var askProfileOnLaunch: Bool
    /// The profile used last on this device: highlighted in the picker, and picked for CarPlay
    /// when the app starts without its window.
    var lastProfileId: String?
    var playing: PlayTarget?
    /// The video player is shrunk to a small floating window over the app (iPhone, iPad, Mac), so you can browse while it plays.
    var playerMinimized = false
    /// iPhone and iPad: the server cannot be reached, so only the downloads on this device are offered.
    var offlineOnly = false
    /// iPhone and iPad: a download being played from the device's own storage.
    var offlinePlaying: OfflineItem?
    /// The server update vote shown in the player's "restart coming" banner.
    let updateNotice = UpdateNoticeModel()
    var livePlaying: LiveTarget?
    var youtubePlaying: YouTubeTarget?
    /// YouTube on this server for this profile (signed in or not).
    var youtubeStatus: YouTubeStatus?
    var showNowPlaying = false
    /// A short message shown as an alert (playback problems).
    var notice: String?
    var showAudiobook = false
    let music = MusicController()
    let audiobook = AudiobookController()
    /// Bumped when playback ends so screens refresh their progress.
    var refreshToken = 0
    /// This profile's taste: the onboarding shows while the server says it hasn't been asked.
    var taste: Taste?
    var showTaste = false
    var tasteEditing = false
    /// A section to switch to (Open Discover after the onboarding).
    var requestedSection: AppSection?
    /// Open New & Hot on its Top 10 tab at this service and kind (Home's Top 10 row); read once by that page.
    var newHotTop: (service: String, films: Bool)?
    /// A page to open on top of the current section, from somewhere without a navigation stack of
    /// its own (the Categories sheet). The shell pushes it and clears this.
    var pushRoute: Route?
    /// Bumped when taste changes, so Discover reloads.
    var tasteToken = 0
    /// A `tachyon://` link (top shelf, watch party, live channel) waiting for the main screen:
    /// opened once the person is signed in.
    var pendingLink: TopShelfLink?
    /// A plain sentence when a link can't be opened (it belongs to another server); shown as an alert.
    var linkNotice: String?
    /// A watch party someone was sent a link to: the join sheet shows it, filled in.
    var partyInvite: PartyInvite?
    /// The art behind every page (the ambient backdrop): what was last played or opened, kept
    /// across launches so no page starts on plain black.
    var ambient: Art? = AppModel.savedAmbient()

    /// Title pages already loaded, so folding or unfolding (which rebuilds the shell) does not refetch them.
    @ObservationIgnored var titleModels: [String: TitleModel] = [:]

    @ObservationIgnored private let settings: AppSettings
    @ObservationIgnored private let tokens: TokenStore
    @ObservationIgnored private var storedServer: String? { settings.serverURL }

    /// The app's model, for scenes SwiftUI does not create (CarPlay).
    static weak var current: AppModel?

    init(settings: AppSettings = AppSettings(), tokens: TokenStore = KeychainTokenStore()) {
        self.settings = settings
        self.tokens = tokens
        self.accent = settings.accent
        self.evenOutVolume = settings.evenOutVolume
        self.keepSurround = settings.keepSurround
        self.showCastButton = settings.showCastButton
        self.askProfileOnLaunch = settings.askProfileOnLaunch
        self.serverText = settings.serverURL ?? ""
    }

    /// Pages call this with the art of what the viewer is looking at; art without an image is ignored.
    /// Asks once per profile, on whichever device opens first: the server keeps the answer.
    func loadTaste() async {
        guard let client, phase == .ready else { return }
        guard let t = try? await client.taste() else { return }
        taste = t
        if t.needsOnboarding && !showTaste {
            tasteEditing = false
            showTaste = true
        }
    }

    func editTaste() {
        tasteEditing = true
        showTaste = true
    }

    func tasteChanged() {
        tasteToken += 1
        Task { taste = try? await client?.taste() }
    }

    func openDiscover() {
        requestedSection = .search
    }

    func setAmbient(_ art: Art?) {
        guard let art, art.backdrop ?? art.thumb ?? art.poster != nil, art != ambient else { return }
        ambient = art
        if let data = try? JSONEncoder().encode(art) { UserDefaults.standard.set(data, forKey: Self.ambientKey) }
    }

    private static let ambientKey = "tachyon.ambient"

    private static func savedAmbient() -> Art? {
        UserDefaults.standard.data(forKey: ambientKey).flatMap { try? JSONDecoder().decode(Art.self, from: $0) }
    }

    var api: TachyonClient { client! }
    var accentColor: Color { Color(hex: accent.hex) }
    var serverDisplay: String { client?.baseURL.absoluteString ?? settings.serverURL ?? "" }

    // MARK: Launch

    func bootstrap() async {
        guard phase == .launching else { return }
        guard let saved = settings.serverURL, let url = URL(string: saved) else {
            phase = .needsServer
            return
        }
        let token = tokens.token(for: saved)
        let c = TachyonClient(baseURL: url, token: token, profileId: settings.profileId)
        client = c
        guard token != nil else {
            await refreshSetupFlag()
            phase = .needsLogin
            return
        }
        do {
            let me = try await c.me()
            apply(me, keepToken: true, launching: true)
        } catch let e as ApiError where e.isUnauthorized {
            tokens.setToken(nil, for: saved)
            c.token = nil
            await refreshSetupFlag()
            phase = .needsLogin
        } catch {
            #if os(iOS)
            // No connection: keep what is downloaded usable.
            if OfflineLogic.isOffline(error) {
                offlineOnly = true
                phase = .ready
                return
            }
            #endif
            errorMessage = error.localizedDescription
            phase = .needsServer
        }
    }

    /// Back online: sign in again as usual (the downloads tab stays).
    func leaveOfflineMode() async {
        guard offlineOnly else { return }
        offlineOnly = false
        phase = .launching
        await bootstrap()
    }

    // MARK: Server

    func connect(_ text: String) async {
        errorMessage = nil
        guard let url = ServerAddress.normalize(text) else {
            errorMessage = ApiError.invalidServer.message
            return
        }
        busy = true
        defer { busy = false }
        let c = TachyonClient(baseURL: url)
        do {
            setupNeeded = try await c.setupNeeded()
        } catch {
            errorMessage = "Could not reach a Tachyon server at \(url.absoluteString). \(error.localizedDescription)"
            return
        }
        client = c
        settings.serverURL = url.absoluteString
        serversRevision += 1
        serverText = url.absoluteString
        // A saved token for this server may still be good.
        if let token = tokens.token(for: url.absoluteString) {
            c.token = token
            if let me = try? await c.me() {
                apply(me, keepToken: true)
                return
            }
            tokens.setToken(nil, for: url.absoluteString)
            c.token = nil
        }
        phase = .needsLogin
    }

    private func refreshSetupFlag() async {
        setupNeeded = (try? await client?.setupNeeded()) ?? false
    }

    // MARK: Auth

    /// True after a sign-in was refused for want of a two-step code: the sign-in screen shows the
    /// code field, and the next `signIn` sends what's typed there.
    var needsTwoFactorCode = false

    func signIn(username: String, password: String, code: String? = nil) async {
        let code = code?.trimmingCharacters(in: .whitespacesAndNewlines)
        let sent = needsTwoFactorCode && !(code ?? "").isEmpty
        await authenticate { try await self.api.login(username: username, password: password, code: sent ? code : nil) }
    }

    func createAdmin(username: String, password: String) async {
        await authenticate { try await self.api.setup(username: username, password: password) }
    }

    private func authenticate(_ call: () async throws -> LoginResponse) async {
        errorMessage = nil
        busy = true
        defer { busy = false }
        do {
            let resp = try await call()
            needsTwoFactorCode = false
            apply(resp, keepToken: false)
        } catch let e as ApiError where e.needsTwoFactorCode {
            // First time: just show the code field. After a code was sent: it was wrong.
            errorMessage = needsTwoFactorCode ? "That code is not right. Codes change every 30 seconds; try the current one." : nil
            needsTwoFactorCode = true
        } catch let e as ApiError where e.status == 429 {
            errorMessage = "Too many attempts. Wait a few minutes and try again."
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func apply(_ resp: LoginResponse, keepToken: Bool, launching: Bool = false) {
        guard let client else { return }
        if !keepToken, let server = settings.serverURL {
            tokens.setToken(resp.token, for: server)
        }
        if !keepToken, let server = settings.serverURL {
            // A fresh sign-in token is not bound to any profile yet.
            tokens.setToken(nil, for: ProfileUnlocker.boundKey(server: server))
        }
        client.token = resp.token
        user = resp.user
        profiles = resp.profiles
        let bound = settings.serverURL.flatMap { tokens.token(for: ProfileUnlocker.boundKey(server: $0)) }
        let saved = resp.profiles.first { $0.id == settings.profileId }
        lastProfileId = saved?.id
        if let def = ProfileStart.profile(in: resp.profiles, boundProfileId: bound) {
            // the account opens in its default profile (Settings › When Tachyon opens)
            select(def)
        } else if launching && askProfileOnLaunch && !resp.profiles.isEmpty {
            // "Who's watching?" first, as Plex does; adding a profile is there too
            profile = nil
            client.profileId = nil
            phase = .needsProfile
        } else if let saved, ProfileUnlocker.canAutoSelect(saved, boundProfileId: bound) {
            select(saved)
        } else if resp.profiles.count == 1, let only = resp.profiles.first, ProfileUnlocker.canAutoSelect(only, boundProfileId: bound) {
            select(only)
        } else {
            profile = nil
            client.profileId = nil
            phase = .needsProfile
        }
    }

    func select(_ p: Profile) {
        profile = p
        settings.profileId = p.id
        client?.profileId = p.id
        phase = .ready
    }

    /// Picked in "Who's watching?": the profile this device's session is already bound to opens
    /// without its PIN again (as it would have without the picker); returns false when it needs one.
    func pick(_ p: Profile) -> Bool {
        let bound = settings.serverURL.flatMap { tokens.token(for: ProfileUnlocker.boundKey(server: $0)) }
        guard ProfileUnlocker.canAutoSelect(p, boundProfileId: bound) else { return false }
        select(p)
        return true
    }

    /// CarPlay can start the app with no window to show the picker: it carries on as the last profile.
    func pickLastProfileForCarPlay() {
        guard phase == .needsProfile, let id = lastProfileId, let p = profiles.first(where: { $0.id == id }) else { return }
        _ = pick(p)
    }

    /// Adds a profile to the account and switches to it. Returns an error message, or nil.
    func addProfile(named name: String, maxRating: String? = nil) async -> String? {
        guard let client else { return "Not connected to a server." }
        do {
            let resp = try await client.createProfile(name: name.trimmingCharacters(in: .whitespacesAndNewlines), maxRating: maxRating)
            user = resp.user
            profiles = resp.profiles
            if let p = resp.profiles.first(where: { $0.name == name.trimmingCharacters(in: .whitespacesAndNewlines) }) {
                _ = pick(p)
            }
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    /// Renames a profile of the account (not the sign-in name). Returns an error message, or nil.
    func renameProfile(_ id: String, to name: String) async -> String? {
        await editProfile(id, name: name)
    }

    /// Changes a profile's name, colour and/or icon (what is nil stays; "" icon = the letter). Returns an error message, or nil.
    func editProfile(_ id: String, name: String? = nil, color: String? = nil, icon: String? = nil) async -> String? {
        guard let client else { return "Not connected to a server." }
        do {
            let resp = try await client.editProfile(id: id, name: name?.trimmingCharacters(in: .whitespacesAndNewlines), color: color, icon: icon)
            profiles = resp.profiles
            if let p = profile, let fresh = resp.profiles.first(where: { $0.id == p.id }) { profile = fresh }
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    /// Makes a profile the one every app on the account opens in (`nil`: not any more). Returns an error message, or nil.
    func setDefaultProfile(_ id: String?) async -> String? {
        guard let client else { return "Not connected to a server." }
        guard let target = id ?? profiles.first(where: { $0.isDefault == true })?.id else { return nil }
        do {
            let resp = try await client.setDefaultProfile(id: target, on: id != nil)
            profiles = resp.profiles
            if let p = profile, let fresh = resp.profiles.first(where: { $0.id == p.id }) { profile = fresh }
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    func setAskProfileOnLaunch(_ on: Bool) {
        askProfileOnLaunch = on
        settings.askProfileOnLaunch = on
    }

    func switchProfile() {
        music.stop()
        audiobook.stop()
        phase = .needsProfile
    }

    /// Switches to a PIN-protected profile: `POST /auth/profile`, then keeps the returned token in the Keychain.
    /// Returns an error message, or nil on success.
    func unlock(_ p: Profile, pin: String) async -> String? {
        guard let client, let server = settings.serverURL else { return "Not connected to a server." }
        do {
            let resp = try await ProfileUnlocker.unlock(client: client, tokens: tokens, server: server, profile: p, pin: pin)
            user = resp.user
            if !resp.profiles.isEmpty { profiles = resp.profiles }
            select(p)
            return nil
        } catch {
            return PinEntry.message(for: error)
        }
    }

    /// An admin on an unrestricted profile may change PINs without giving the current one.
    var canSkipCurrentPin: Bool { user?.admin == true && profile?.maxRating == nil }

    /// Reloads the profile list (PIN and rating flags) after Settings changed one.
    func refreshAccount() async {
        guard let client else { return }
        do {
            let me = try await client.me()
            user = me.user
            profiles = me.profiles
            if let current = profile, let fresh = me.profiles.first(where: { $0.id == current.id }) { profile = fresh }
        } catch {
            handle(error)
        }
    }

    func signOut() {
        music.stop()
        audiobook.stop()
        if let server = settings.serverURL {
            tokens.setToken(nil, for: server)
            tokens.setToken(nil, for: ProfileUnlocker.boundKey(server: server))
        }
        client?.token = nil
        user = nil
        profile = nil
        profiles = []
        libraries = []
        liveStatus = nil
        requestsStatus = nil
        errorMessage = nil
        phase = .needsLogin
        Task { await refreshSetupFlag() }
    }

    /// "Add a server" / "Use a different server": the connect screen opens. The server in use stays on the list with its
    /// sign-in, so nothing is lost (Remove on the Servers screen is what signs out of one).
    func changeServer() {
        leaveServer()
        phase = .needsServer
    }

    /// Whether the Servers screen (switch, add, remove) shows.
    var showServers = false

    /// Bumped whenever the list changes, so the screens that show it redraw (the list itself is in UserDefaults).
    private var serversRevision = 0
    var knownServers: [String] { _ = serversRevision; return settings.knownServers }
    var currentServer: String? { _ = serversRevision; return settings.serverURL }

    /// Stops what plays and lets go of the server in use, keeping its sign-in and its chosen profile for later.
    private func leaveServer() {
        music.stop()
        audiobook.stop()
        if let server = settings.serverURL {
            settings.rememberServer(server) // a device from before the list: this makes the list real before the address goes
            settings.setProfileId(settings.profileId, for: server)
        }
        settings.serverURL = nil
        settings.profileId = nil
        client = nil
        user = nil
        profile = nil
        profiles = []
        libraries = []
        liveStatus = nil
        requestsStatus = nil
        errorMessage = nil
    }

    /// Opens a server on the list with the sign-in it already has.
    func switchServer(to url: String) async {
        guard url != settings.serverURL else { return }
        leaveServer()
        settings.serverURL = url
        serversRevision += 1
        settings.profileId = settings.profileId(for: url)
        phase = .launching
        await bootstrap()
    }

    /// Removes a server from this device and signs out of it; the others keep their sign-ins.
    func removeServer(_ url: String) {
        let active = url == settings.serverURL
        if active { leaveServer() }
        tokens.setToken(nil, for: url)
        tokens.setToken(nil, for: ProfileUnlocker.boundKey(server: url))
        settings.forgetServer(url)
        serversRevision += 1
        if active { phase = .needsServer }
    }

    /// True when a server on the list has a sign-in kept.
    func isSignedIn(to url: String) -> Bool { tokens.token(for: url) != nil }

    /// Call from any screen when a request fails: a 401 drops back to sign-in.
    func handle(_ error: Error) {
        guard let e = error as? ApiError else { return }
        if e.isUnauthorized {
            signOut()
        } else if e.status == 403, e.code == "pin_required" {
            // The saved profile needs its PIN again.
            phase = .needsProfile
        }
    }

    func setEvenOutVolume(_ on: Bool) {
        evenOutVolume = on
        settings.evenOutVolume = on
    }

    func setKeepSurround(_ on: Bool?) {
        keepSurround = on
        settings.keepSurround = on
    }

    func setShowCastButton(_ on: Bool) {
        showCastButton = on
        settings.showCastButton = on
    }

    func setAccent(_ a: Accent) {
        accent = a
        settings.accent = a
    }

    // MARK: Data

    func loadLibraries() async {
        guard phase == .ready, let client else { return }
        do {
            libraries = try await client.libraries()
        } catch {
            handle(error)
        }
    }

    func libraries(of kind: LibraryKind) -> [Library] {
        libraries.filter { $0.kind == kind }
    }

    /// The library a Shows, Movies or Anime tab shows: the biggest of that kind.
    func mainLibrary(of kind: LibraryKind) -> Library? {
        libraries(of: kind).max { ($0.count, $1.id) < ($1.count, $0.id) }
    }

    /// The other libraries of those kinds (Recordings, a second film library): listed under More
    /// (the Libraries menu on Apple TV) rather than as a switcher inside the tab.
    var otherLibraries: [Library] {
        let main = Set([LibraryKind.shows, .movies, .anime].compactMap { mainLibrary(of: $0)?.id })
        return libraries.filter { [.shows, .movies, .anime].contains($0.kind) && !main.contains($0.id) && $0.count > 0 }
    }

    /// Libraries and Live TV status: decides which sections the navigation shows.
    func loadServerFeatures() async {
        guard phase == .ready, let client else { return }
        do {
            libraries = try await client.libraries()
        } catch {
            handle(error)
        }
        liveStatus = (try? await client.liveStatus()) ?? LiveStatus.disabled
        requestsStatus = (try? await client.requestsStatus()) ?? RequestsStatus.disabled
        await loadYouTubeStatus()
    }

    func loadYouTubeStatus() async {
        guard let client else { return }
        youtubeStatus = (try? await client.youtubeStatus()) ?? YouTubeStatus.disabled
    }

    var liveTVEnabled: Bool { liveStatus?.enabled == true }
    var requestsEnabled: Bool { RequestLogic.visible(requestsStatus) }

    /// Sections shown in navigation: media sections appear only when the server has the library or Live TV.
    var visibleSections: [AppSection] {
        AppSection.allCases.filter { section in
            switch section {
            case .liveTV: return liveTVEnabled
            case .youtube: return youtubeStatus?.visible == true
            case .requests: return requestsEnabled
            case .downloads: return !Metrics.isTV
            case .more: return false
            // TV has My List in its bar and the profile picture for the rest
            case .mine: return !Metrics.isTV
            case .music: return !libraries(of: .music).isEmpty
            case .photos: return !libraries(of: .photos).isEmpty
            case .books: return !libraries(of: .books).isEmpty
            case .courses: return !libraries(of: .courses).isEmpty
            default: return true
            }
        }
    }

    // MARK: Playback entry points

    func playOffline(_ item: OfflineItem) {
        if playing != nil { playbackEnded() }
        music.pause()
        audiobook.pause()
        offlinePlaying = item
    }

    /// `tachyon://` links: the Apple TV top shelf, watch parties and live channels.
    func open(url: URL) {
        if let invite = InviteLink.parse(url.absoluteString) { pendingInvite = invite; return }
        if url.absoluteString.lowercased().hasPrefix("tachyon://pair"), let pair = PairLink.parse(url.absoluteString) { pendingPair = pair; return }
        if url.absoluteString.lowercased().hasPrefix("tachyon://signin"), let link = EmailSignInLink.parse(url.absoluteString) { pendingEmailSignIn = link; return }
        guard let link = TopShelfLink(url: url) else { return }
        pendingLink = link
    }

    /// A sign-in link from an email (`tachyon://signin?...`): a sheet uses it and signs in.
    var pendingEmailSignIn: EmailSignInLink?

    /// The answer `signIn(byEmailLink:)` gives when the account has two-step sign-in and the code is still missing.
    static let emailNeedsCode = "two_factor_required"

    /// Uses a sign-in link on its server (leaving whatever this device was signed in to). Returns an error message, nil when signed in.
    func signIn(byEmailLink link: EmailSignInLink, code: String?) async -> String? {
        guard let url = ServerAddress.normalize(link.server) else { return ApiError.invalidServer.message }
        let c = TachyonClient(baseURL: url)
        do {
            let resp = try await c.emailRedeem(token: link.token, code: code)
            leaveServer()
            client = c
            settings.serverURL = url.absoluteString
            serversRevision += 1
            serverText = url.absoluteString
            needsTwoFactorCode = false
            apply(resp, keepToken: false)
            pendingEmailSignIn = nil
            return nil
        } catch let e as ApiError where e.code == "two_factor_required" {
            return Self.emailNeedsCode
        } catch let e as ApiError where e.status == 401 {
            return "This link has already been used or has expired. Ask for a new one."
        } catch let e as ApiError where e.status == 429 {
            return "Too many attempts. Wait a few minutes and try again."
        } catch let e as ApiError {
            return e.message
        } catch {
            return "Couldn't reach \(url.host ?? url.absoluteString). Check the connection and try again."
        }
    }

    /// The code a TV is showing on its sign-in screen, so an emailed link can sign the TV in as well.
    var tvPairCode: String?

    /// A TV's QR code read by the phone's camera (`tachyon://pair?...`): a sheet asks, then signs the TV in.
    var pendingPair: PairLink?

    /// A phone said yes: this device signs in with the session the server made for it.
    func adoptPaired(_ resp: LoginResponse) { apply(resp, keepToken: false) }

    /// An invite link the app was opened with (or the person chose to use from the clipboard): the Join screen shows it.
    var pendingInvite: InviteLink?

    /// Makes the account an invite offers on the inviting server and opens it, leaving whatever this device was signed in to.
    /// Returns an error message, or nil.
    func join(_ invite: InviteLink, username: String, password: String) async -> String? {
        guard let url = ServerAddress.normalize(invite.server) else { return ApiError.invalidServer.message }
        let c = TachyonClient(baseURL: url)
        do {
            let resp = try await c.inviteSignup(code: invite.code, username: username.trimmingCharacters(in: .whitespaces), password: password)
            leaveServer()
            client = c
            settings.serverURL = url.absoluteString
            serversRevision += 1
            serverText = url.absoluteString
            needsTwoFactorCode = false
            apply(resp, keepToken: false)
            return nil
        } catch let e as ApiError where e.status == 404 {
            return "This invite is invalid, expired or already used. Ask for a new one."
        } catch let e as ApiError where e.status == 409 {
            return "That username is taken. Pick another."
        } catch let e as ApiError where e.status == 429 {
            return "Too many attempts. Wait a few minutes and try again."
        } catch let e as ApiError {
            return e.message
        } catch {
            return "Couldn't reach \(url.host ?? url.absoluteString). If you are away from home, ask whoever invited you whether this server is open to the internet."
        }
    }

    /// Hands the session to the Apple TV top shelf extension, or takes it away after signing out,
    /// and asks tvOS to load the shelf again.
    func syncTopShelf() {
        #if os(tvOS)
        var session: TopShelfSession?
        if phase == .ready, let client, let token = client.token {
            session = TopShelfSession(server: client.baseURL.absoluteString, token: token, profileId: client.profileId)
        }
        TopShelfStore.save(session)
        TVTopShelfContentProvider.topShelfContentDidChange()
        #endif
    }

    func play(_ titleId: String, fileId: String? = nil) {
        playerMinimized = false
        playing = PlayTarget(titleId: titleId, fileId: fileId)
    }

    /// Plays a lesson of a course (the player applies and remembers the course's speed).
    func playLesson(_ lessonId: String, course: CourseCard) {
        playerMinimized = false
        playing = PlayTarget(titleId: lessonId, courseId: course.id, courseSpeed: course.speed)
    }

    func playYouTube(_ videoId: String, restart: Bool = false) {
        if playing != nil { playbackEnded() }
        music.pause()
        audiobook.pause()
        youtubePlaying = YouTubeTarget(videoId: videoId, restart: restart)
    }

    func playLive(_ channelId: String) {
        if playing != nil { playbackEnded() }
        music.pause()
        audiobook.pause()
        livePlaying = LiveTarget(channelId: channelId)
    }

    /// Starts a server play queue (playlist, collection) and plays its first entry.
    func playQueue(_ request: QueueRequest) async {
        guard let client else { return }
        do {
            let q = try await client.createQueue(request)
            guard q.items.indices.contains(q.index) else {
                notice = "Nothing to play."
                return
            }
            playerMinimized = false
            playing = PlayTarget(titleId: q.items[q.index].id, queue: QueueCursor(queue: q))
        } catch {
            handle(error)
            notice = error.localizedDescription
        }
    }

    func playMusic(_ request: MusicQueueRequest) async {
        guard let client else { return }
        if playing != nil { playbackEnded() }
        audiobook.stop()
        await music.start(request, client: client)
        if let e = music.errorMessage { notice = e }
    }

    func openAudiobook(_ detail: BookDetail) async {
        guard let client else { return }
        if playing != nil { playbackEnded() }
        music.pause()
        await audiobook.open(detail, client: client)
        showAudiobook = true
    }

    func playbackEnded() {
        playerMinimized = false
        playing = nil
        refreshToken += 1
    }
}
