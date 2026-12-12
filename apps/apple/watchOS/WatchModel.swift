import SwiftUI
import TachyonKit
import WatchConnectivity
import Observation

/// The watch's connection to the server. The iPhone app sends its server and sign-in over
/// WatchConnectivity whenever it signs in (or out), so the watch normally needs no typing;
/// signing in on the watch itself is the fallback.
@MainActor
@Observable
final class WatchModel: NSObject, WCSessionDelegate {
    var client: TachyonClient?
    var musicLibrary: Library?
    var errorMessage: String?
    var busy = false
    var showNowPlaying = false
    let music = MusicController()
    let audiobook = AudiobookController()

    @ObservationIgnored private let tokens = KeychainTokenStore(service: "app.tachyon.watch.token")
    @ObservationIgnored private let defaults = UserDefaults.standard

    override init() {
        super.init()
        restore()
        if WCSession.isSupported() {
            WCSession.default.delegate = self
            WCSession.default.activate()
        }
    }

    var isPlaying: Bool { music.isPlaying || audiobook.isPlaying }
    var hasSomethingPlaying: Bool { music.current != nil || audiobook.detail != nil }

    // MARK: Sign-in

    private func restore() {
        guard let server = defaults.string(forKey: "server"), let url = URL(string: server),
              let token = tokens.token(for: server) else { return }
        client = TachyonClient(baseURL: url, token: token, profileId: defaults.string(forKey: "profileId"))
        Task { await loadLibraries() }
    }

    private func save(server: String, token: String, profileId: String?) {
        guard let url = URL(string: server) else { return }
        if let old = defaults.string(forKey: "server"), old != server { tokens.setToken(nil, for: old) }
        defaults.set(server, forKey: "server")
        defaults.set(profileId, forKey: "profileId")
        tokens.setToken(token, for: server)
        if client?.baseURL != url || client?.token != token || client?.profileId != profileId {
            client = TachyonClient(baseURL: url, token: token, profileId: profileId)
            Task { await loadLibraries() }
        }
    }

    func signIn(server: String, username: String, password: String) async {
        errorMessage = nil
        guard let url = ServerAddress.normalize(server) else {
            errorMessage = "That doesn't look like a server address."
            return
        }
        busy = true
        defer { busy = false }
        do {
            let r = try await TachyonClient(baseURL: url).login(username: username, password: password)
            save(server: url.absoluteString, token: r.token, profileId: nil)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func signOut() {
        music.stop()
        audiobook.stop()
        if let server = defaults.string(forKey: "server") { tokens.setToken(nil, for: server) }
        defaults.removeObject(forKey: "server")
        defaults.removeObject(forKey: "profileId")
        client = nil
        musicLibrary = nil
    }

    private func loadLibraries() async {
        guard let client else { return }
        musicLibrary = (try? await client.libraries())?.first { $0.kind == .music }
    }

    // MARK: Playback

    func playMusic(_ request: MusicQueueRequest) async {
        guard let client else { return }
        audiobook.stop()
        await music.start(request, client: client)
        if let e = music.errorMessage { errorMessage = e } else { showNowPlaying = true }
    }

    func playBook(id: String) async {
        guard let client else { return }
        do {
            let d = try await client.book(id: id)
            music.stop()
            await audiobook.open(d, client: client)
            if let e = audiobook.errorMessage { errorMessage = e } else { showNowPlaying = true }
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    // MARK: WatchConnectivity

    private func apply(_ context: [String: Any]) {
        if let server = context["server"] as? String, let token = context["token"] as? String {
            let profile = (context["profileId"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            save(server: server, token: token, profileId: profile)
        } else if context["signedOut"] as? Bool == true, client != nil {
            signOut()
        }
    }

    nonisolated func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: Error?) {
        let context = session.receivedApplicationContext
        Task { @MainActor in self.apply(context) }
    }

    nonisolated func session(_ session: WCSession, didReceiveApplicationContext context: [String: Any]) {
        Task { @MainActor in self.apply(context) }
    }
}
