import Foundation

/// Picking up where the viewer left off after the server restarted. A restart wipes the playing
/// sessions, so a player that keeps asking for the old one gets nothing. One decision for every
/// player: the player asks `decide` and does what it says. The same numbers and words are in every app
/// (see `session_ended` in docs/api.md).
public enum ResumeAfterRestart {
    /// Shown while the new session starts, in place of "Still starting".
    public static let notice = "Tachyon restarted, picking up where you left off"
    public static let giveUp = "Tachyon restarted and couldn't pick up where you left off. Go back and press play again."

    /// After a restart warning, this many seconds with nothing coming from the player means the session is gone.
    public static let silence: Double = 10
    /// New sessions tried in a row (without a picture in between) before giving up.
    public static let maxTries = 4
    /// Seconds to wait before the n-th new session.
    public static let backoff: [Double] = [0, 2, 5, 10]

    public enum Decision: Equatable, Sendable {
        case wait
        case restart(atMs: Int, delay: Double)
        case giveUp
    }

    /// `endedByServer`: the server said `session_ended` (410). `warned`: a restart warning was shown during
    /// this play. `silent`: seconds with nothing from the player. `tries`: new sessions already tried since the last picture.
    public static func decide(endedByServer: Bool, warned: Bool, silent: Double, tries: Int, positionMs: Int) -> Decision {
        guard endedByServer || (warned && silent >= silence) else { return .wait }
        if tries >= maxTries { return .giveUp }
        return .restart(atMs: max(0, positionMs), delay: backoff[min(max(tries, 0), backoff.count - 1)])
    }

    /// Whether a refused stream request (`status`, `body`) is the server saying the session ended.
    public static func isSessionEnded(status: Int, body: Data?) -> Bool {
        guard status == 410, let body, let env = try? JSONDecoder().decode(ErrorEnvelope.self, from: body) else { return false }
        return env.error?.code == "session_ended"
    }
}

public extension ApiError {
    var isSessionEnded: Bool { code == "session_ended" }
}

public extension TachyonClient {
    /// After a stream stalled or failed: asks the stream's own address whether its session is over
    /// (`410 session_ended`: the server restarted). Anything else, or no answer, gives false.
    func sessionEnded(forStream url: URL) async -> Bool {
        var req = URLRequest(url: url, timeoutInterval: 8)
        req.httpMethod = "GET"
        guard let (data, response) = try? await URLSession.shared.data(for: req), let http = response as? HTTPURLResponse else { return false }
        return ResumeAfterRestart.isSessionEnded(status: http.statusCode, body: data)
    }
}
