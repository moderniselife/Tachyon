import Foundation

// YouTube through Tachyon: the server finds the videos (yt-dlp) and plays them as HLS. A profile
// signs in with cookies exported from a browser, or uses the account the admin set for everyone.

public struct YouTubeStatus: Decodable, Hashable, Sendable {
    public let enabled: Bool
    /// The profile can browse and play now.
    public let available: Bool
    public let restricted: Bool
    public let signedIn: Bool
    /// `profile`, `server` or none.
    public let account: String?
    public let needsSignIn: Bool
    public let markWatched: Bool
    public let error: String?

    private enum Keys: String, CodingKey { case enabled, available, restricted, signedIn, account, needsSignIn, markWatched, error }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
        available = try c.decodeIfPresent(Bool.self, forKey: .available) ?? false
        restricted = try c.decodeIfPresent(Bool.self, forKey: .restricted) ?? false
        signedIn = try c.decodeIfPresent(Bool.self, forKey: .signedIn) ?? false
        account = try c.decodeIfPresent(String.self, forKey: .account)
        needsSignIn = try c.decodeIfPresent(Bool.self, forKey: .needsSignIn) ?? false
        markWatched = try c.decodeIfPresent(Bool.self, forKey: .markWatched) ?? false
        error = try c.decodeIfPresent(String.self, forKey: .error)
    }

    public static let disabled = YouTubeStatus()
    private init() {
        enabled = false; available = false; restricted = false; signedIn = false
        account = nil; needsSignIn = false; markWatched = false; error = nil
    }

    /// Shown in the navigation: on for this server and this profile.
    public var visible: Bool { enabled && !restricted }
}

public struct YouTubeItem: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let channel: String?
    public let channelId: String?
    public let duration: Double?
    public let thumbnail: String
    public let viewCount: Int?
    public let timestamp: Int?
    public let live: Bool
    public let positionS: Double?
    public let finished: Bool

    private enum Keys: String, CodingKey { case id, title, channel, channelId, duration, thumbnail, viewCount, timestamp, live, positionS, finished }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        channel = try c.decodeIfPresent(String.self, forKey: .channel)
        channelId = try c.decodeIfPresent(String.self, forKey: .channelId)
        duration = try c.decodeIfPresent(Double.self, forKey: .duration)
        thumbnail = try c.decodeIfPresent(String.self, forKey: .thumbnail) ?? "https://i.ytimg.com/vi/\(id)/mqdefault.jpg"
        viewCount = try c.decodeIfPresent(Int.self, forKey: .viewCount)
        timestamp = try c.decodeIfPresent(Int.self, forKey: .timestamp)
        live = try c.decodeIfPresent(Bool.self, forKey: .live) ?? false
        positionS = try c.decodeIfPresent(Double.self, forKey: .positionS)
        finished = try c.decodeIfPresent(Bool.self, forKey: .finished) ?? false
    }

    /// 0...1 through the video, for the progress bar.
    public var progress: Double {
        if finished { return 1 }
        guard let p = positionS, let d = duration, d > 0 else { return 0 }
        return min(1, p / d)
    }

    /// "Channel · 1.2M views · 3 days ago".
    public var meta: String {
        [channel, YouTubeFormat.views(viewCount), YouTubeFormat.ago(timestamp)].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

public struct YouTubeSection: Decodable, Hashable, Sendable {
    public let items: [YouTubeItem]
    public let error: String?
    public let code: String?
}

public struct YouTubeHome: Decodable, Hashable, Sendable {
    public let `continue`: [YouTubeItem]
    public let subscriptions: YouTubeSection
    public let recommended: YouTubeSection
    /// `youtube` (the account's own picks) or `tachyon` (built from what the profile watches).
    public let recommendedBy: String?
    public let account: String?
}

public struct YouTubeList: Decodable, Hashable, Sendable {
    public let items: [YouTubeItem]
}

public struct YouTubeChannel: Decodable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let avatar: String?
    public let banner: String?
    public let subscribers: Int?
}

public struct YouTubeChannelPage: Decodable, Hashable, Sendable {
    public let channel: YouTubeChannel?
    public let title: String?
    public let items: [YouTubeItem]
}

public struct YouTubeVideo: Decodable, Hashable, Sendable {
    public let id: String
    public let title: String
    public let channel: String?
    public let channelId: String?
    public let duration: Double?
    public let description: String?
    public let thumbnail: String?
    public let viewCount: Int?
    public let uploadDate: String?
    public let live: Bool
}

public struct YouTubePlay: Decodable, Hashable, Sendable {
    /// The session, for stopping it.
    public let id: String
    public let hlsUrl: String
    public let live: Bool
    public let startMs: Int
    public let durationMs: Int?
    public let video: YouTubeVideo
}

public enum YouTubeFeed: String, CaseIterable, Sendable {
    case subscriptions
    case watchLater = "watch-later"
    case liked
    case history

    public var label: String {
        switch self {
        case .subscriptions: return "Subscriptions"
        case .watchLater: return "Watch later"
        case .liked: return "Liked"
        case .history: return "History"
        }
    }
}

public enum YouTubeFormat {
    public static func duration(_ s: Double?) -> String? {
        guard let s, s > 0 else { return nil }
        let t = Int(s.rounded())
        let (h, m, sec) = (t / 3600, (t % 3600) / 60, t % 60)
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, sec) : String(format: "%d:%02d", m, sec)
    }

    public static func views(_ n: Int?) -> String? {
        guard let n else { return nil }
        let d = Double(n)
        func short(_ v: Double, _ unit: String) -> String {
            v >= 10 ? "\(Int(v))\(unit) views" : String(format: "%.1f\(unit) views", v)
        }
        if n >= 1_000_000_000 { return short(d / 1e9, "B") }
        if n >= 1_000_000 { return short(d / 1e6, "M") }
        if n >= 1_000 { return short(d / 1e3, "K") }
        return n == 1 ? "1 view" : "\(n) views"
    }

    public static func ago(_ ts: Int?, now: Date = Date()) -> String? {
        guard let ts else { return nil }
        let d = max(0, now.timeIntervalSince1970 - Double(ts))
        func unit(_ n: Int, _ w: String) -> String { "\(n) \(w)\(n == 1 ? "" : "s") ago" }
        if d < 3600 { return unit(max(1, Int(d / 60)), "minute") }
        if d < 86400 { return unit(Int(d / 3600), "hour") }
        if d < 86400 * 30 { return unit(Int(d / 86400), "day") }
        if d < 86400 * 365 { return unit(Int(d / (86400 * 30)), "month") }
        return unit(Int(d / (86400 * 365)), "year")
    }
}

public extension TachyonClient {
    func youtubeStatus() async throws -> YouTubeStatus { try await get("/youtube/status") }

    func youtubeHome() async throws -> YouTubeHome { try await get("/youtube/home") }

    func youtubeFeed(_ feed: YouTubeFeed) async throws -> [YouTubeItem] {
        let l: YouTubeList = try await get("/youtube/feed/\(feed.rawValue)", query: ["limit": "60"])
        return l.items
    }

    func youtubeSearch(_ q: String) async throws -> [YouTubeItem] {
        let l: YouTubeList = try await get("/youtube/search", query: ["q": q, "limit": "40"])
        return l.items
    }

    func youtubeChannel(_ id: String) async throws -> YouTubeChannelPage {
        try await get("/youtube/channel/\(id)", query: ["limit": "60"])
    }

    /// Starts a video (where the profile left off, unless `restart`). `maxHeight` caps the picture.
    /// `startS`: carry on from here (after a server restart), instead of where the profile got to.
    func youtubePlay(_ id: String, restart: Bool = false, maxHeight: Int? = nil, startS: Double? = nil) async throws -> YouTubePlay {
        struct B: Encodable { let restart: Bool; let maxHeight: Int?; let startS: Double? }
        return try decode(try await send("POST", "/youtube/videos/\(id)/play", body: try JSONEncoder().encode(B(restart: restart, maxHeight: maxHeight, startS: startS))))
    }

    func youtubeProgress(_ id: String, positionS: Double, durationS: Double?) async throws {
        struct B: Encodable { let positionS: Double; let durationS: Double? }
        try await send("POST", "/youtube/videos/\(id)/progress", body: try JSONEncoder().encode(B(positionS: positionS, durationS: durationS)))
    }

    /// "Not interested" in a video, or in a whole channel: Tachyon's recommendations leave it out.
    func youtubeNotInterested(videoId: String? = nil, channelId: String? = nil) async throws {
        struct B: Encodable { let videoId: String?; let channelId: String? }
        try await send("POST", "/youtube/not-interested", body: try JSONEncoder().encode(B(videoId: videoId, channelId: channelId)))
    }

    func youtubeStop(session: String) async throws {
        try await send("POST", "/youtube/sessions/\(session)/stop")
    }

    /// Signs this profile in with cookies (a cookies.txt file's text, or a Cookie-Editor JSON export).
    func youtubeSignIn(cookies: String) async throws -> YouTubeStatus {
        struct B: Encodable { let cookies: String }
        return try decode(try await send("POST", "/youtube/link", body: try JSONEncoder().encode(B(cookies: cookies))))
    }

    func youtubeSignOut() async throws -> YouTubeStatus {
        try decode(try await send("DELETE", "/youtube/link"))
    }

    func youtubeMarkWatched(_ on: Bool) async throws -> YouTubeStatus {
        struct B: Encodable { let markWatched: Bool }
        return try decode(try await send("PUT", "/youtube/link", body: try JSONEncoder().encode(B(markWatched: on))))
    }
}
