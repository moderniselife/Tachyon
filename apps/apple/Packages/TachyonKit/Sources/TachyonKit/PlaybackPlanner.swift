import Foundation

/// Decides what AVPlayer can actually be pointed at for a play session.
public enum PlaybackPlan: Equatable, Sendable {
    case play(url: URL, isHLS: Bool)
    case unsupported(message: String)
}

public enum PlaybackPlanner {
    /// Containers AVPlayer opens directly.
    static let directContainers: Set<String> = ["mp4", "m4v", "mov"]

    public static func plan(session: PlaySession, client: TachyonClient) -> PlaybackPlan {
        if let hls = session.hlsUrl, let url = client.mediaURL(hls) {
            return .play(url: url, isHLS: true)
        }
        let container = session.container.lowercased()
        if container == "mkv" || (!directContainers.contains(container) && container != "other") {
            return .unsupported(message: "This file is a \(container.uppercased()) container, which Apple devices cannot play directly, and the server did not offer a converted stream. Ask the server to enable remuxing (HLS) for Apple devices.")
        }
        if container == "other", !session.mime.lowercased().contains("mp4"), !session.mime.lowercased().contains("quicktime") {
            return .unsupported(message: "This file format (\(session.mime.isEmpty ? "unknown" : session.mime)) cannot be played on this device and the server did not offer a converted stream.")
        }
        guard let url = client.mediaURL(session.url) else {
            return .unsupported(message: "The server returned an invalid stream address.")
        }
        let isHLS = url.path.hasSuffix(".m3u8")
        return .play(url: url, isHLS: isHLS)
    }
}
