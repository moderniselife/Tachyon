import Foundation

/// The words viewers see when a title or channel can't be played. They match the "Playback errors"
/// list in docs/api.md exactly; the server sends the same text as `error.message`, and these are the
/// defaults for when no message arrived.
public enum PlaybackErrorText {
    public static let channelUnavailable = "This channel isn't available right now"
    public static let titleMissing = "This title isn't in the library any more"
    public static let streamStopped = "This stream was stopped by the server"
    /// Shown (with the spinner) when nothing has started playing after `slowSourceSeconds`.
    public static let slowSource = "The source is slow, still trying\u{2026}"
    public static let slowSourceSeconds: Double = 10

    /// The "Playback failed" text: plain words first, then a blank line and the technical code (shown small and grey).
    public static func streamFailed(domain: String?, code: Int?) -> String {
        let plain: String
        if domain == NSURLErrorDomain, code == -1013 || code == -1012 {
            plain = "Tachyon couldn't open this video. Try again; if it keeps happening, sign out and back in."
        } else if domain == NSURLErrorDomain, code != nil {
            plain = "The connection to Tachyon dropped. Check your connection and try again."
        } else {
            plain = "This version may be too heavy for your connection. Try again to use a lighter one."
        }
        guard let code else { return plain }
        return plain + "\n\n" + (domain ?? "Error") + " " + String(code)
    }
}

/// What an error from a play request or a progress report means for the viewer.
public enum PlaybackErrorKind: Equatable, Sendable {
    case channelUnavailable(String)
    case titleMissing(String)
    /// An admin stopped this stream; the text is their message (or the default when it was blank).
    case streamStopped(String)
    /// Any other error: show its own message as before.
    case other
}

public extension ApiError {
    /// Codes this app doesn't know map to `.other`, so newer servers never break older apps.
    var playbackKind: PlaybackErrorKind {
        func text(_ fallback: String) -> String {
            let m = message.trimmingCharacters(in: .whitespacesAndNewlines)
            return m.isEmpty ? fallback : m
        }
        switch code {
        case "channel_unavailable": return .channelUnavailable(text(PlaybackErrorText.channelUnavailable))
        case "title_missing": return .titleMissing(text(PlaybackErrorText.titleMissing))
        case "stream_stopped": return .streamStopped(text(PlaybackErrorText.streamStopped))
        default: return .other
        }
    }

    var isStreamStopped: Bool { code == "stream_stopped" }
}

public extension TachyonClient {
    /// After a stream's player failed: asks the stream's own address why. An admin-stopped stream answers
    /// `410 stream_stopped` with their message (a player alone only sees "failed"); anything else gives nil.
    func stoppedMessage(forStream url: URL) async -> String? {
        var req = URLRequest(url: url, timeoutInterval: 8)
        req.httpMethod = "GET"
        guard let (data, response) = try? await URLSession.shared.data(for: req),
              let http = response as? HTTPURLResponse, http.statusCode == 410 else { return nil }
        guard let env = try? JSONDecoder().decode(ErrorEnvelope.self, from: data), let e = env.error, e.code == "stream_stopped" else { return nil }
        let m = (e.message ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        return m.isEmpty ? PlaybackErrorText.streamStopped : m
    }
}
