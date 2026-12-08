import SwiftUI
import TachyonKit
import Observation

enum Route: Hashable {
    case title(String)
    case library(Library)
}

struct PlayTarget: Identifiable, Hashable {
    let id = UUID()
    let titleId: String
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
    var playing: PlayTarget?
    /// Bumped when playback ends so screens refresh their progress.
    var refreshToken = 0

    @ObservationIgnored private let settings: AppSettings
    @ObservationIgnored private let tokens: TokenStore

    init(settings: AppSettings = AppSettings(), tokens: TokenStore = KeychainTokenStore()) {
        self.settings = settings
        self.tokens = tokens
        self.accent = settings.accent
        self.serverText = settings.serverURL ?? ""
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
            apply(me, keepToken: true)
        } catch let e as ApiError where e.isUnauthorized {
            tokens.setToken(nil, for: saved)
            c.token = nil
            await refreshSetupFlag()
            phase = .needsLogin
        } catch {
            errorMessage = error.localizedDescription
            phase = .needsServer
        }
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

    func signIn(username: String, password: String) async {
        await authenticate { try await self.api.login(username: username, password: password) }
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
            apply(resp, keepToken: false)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func apply(_ resp: LoginResponse, keepToken: Bool) {
        guard let client else { return }
        if !keepToken, let server = settings.serverURL {
            tokens.setToken(resp.token, for: server)
        }
        client.token = resp.token
        user = resp.user
        profiles = resp.profiles
        let saved = resp.profiles.first { $0.id == settings.profileId }
        if let saved {
            select(saved)
        } else if resp.profiles.count == 1, let only = resp.profiles.first {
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

    func switchProfile() {
        phase = .needsProfile
    }

    func signOut() {
        if let server = settings.serverURL { tokens.setToken(nil, for: server) }
        client?.token = nil
        user = nil
        profile = nil
        profiles = []
        libraries = []
        errorMessage = nil
        phase = .needsLogin
        Task { await refreshSetupFlag() }
    }

    func changeServer() {
        signOut()
        settings.serverURL = nil
        client = nil
        phase = .needsServer
    }

    /// Call from any screen when a request fails: a 401 drops back to sign-in.
    func handle(_ error: Error) {
        if let e = error as? ApiError, e.isUnauthorized { signOut() }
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

    // MARK: Playback entry points

    func play(_ titleId: String) {
        playing = PlayTarget(titleId: titleId)
    }

    func playbackEnded() {
        playing = nil
        refreshToken += 1
    }
}
