#if os(iOS)
import Foundation
import WatchConnectivity
import TachyonKit

/// Hands the server and sign-in to the Apple Watch app, so the watch never needs typing.
/// Sent as the application context: the watch gets the latest one whenever it next wakes.
@MainActor
final class WatchLink: NSObject, WCSessionDelegate {
    static let shared = WatchLink()
    private var pending: [String: Any]?

    func start() {
        guard WCSession.isSupported() else { return }
        WCSession.default.delegate = self
        WCSession.default.activate()
    }

    /// The signed-in client (nil when signed out or on the way to signing in).
    func send(_ client: TachyonClient?) {
        guard WCSession.isSupported() else { return }
        var context: [String: Any] = ["signedOut": true]
        if let client, let token = client.token {
            context = ["server": client.baseURL.absoluteString, "token": token, "profileId": client.profileId ?? ""]
        }
        let s = WCSession.default
        guard s.activationState == .activated else {
            pending = context
            return
        }
        guard s.isPaired, s.isWatchAppInstalled else { return }
        try? s.updateApplicationContext(context)
    }

    nonisolated func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: Error?) {
        Task { @MainActor in
            guard state == .activated, let p = self.pending else { return }
            self.pending = nil
            if session.isPaired, session.isWatchAppInstalled { try? session.updateApplicationContext(p) }
        }
    }

    nonisolated func sessionDidBecomeInactive(_ session: WCSession) {}

    nonisolated func sessionDidDeactivate(_ session: WCSession) {
        session.activate()
    }

    /// The watch app was installed or uninstalled: send what it needs.
    nonisolated func sessionWatchStateDidChange(_ session: WCSession) {
        Task { @MainActor in
            if let app = AppModel.current { self.send(app.phase == .ready ? app.client : nil) }
        }
    }
}
#endif
