import Foundation

/// How far an import has got: songs ready in the playlist, requested, waiting for the daily
/// limit, not looked up yet, or not found.
public struct ImportProgress: Decodable, Hashable, Sendable {
    public let total: Int
    public let ready: Int
    public let requested: Int
    public let queued: Int
    public let finding: Int
    public let notFound: Int

    private enum Keys: String, CodingKey { case total, ready, requested, queued, finding, notFound }

    public init(total: Int = 0, ready: Int = 0, requested: Int = 0, queued: Int = 0, finding: Int = 0, notFound: Int = 0) {
        self.total = total; self.ready = ready; self.requested = requested
        self.queued = queued; self.finding = finding; self.notFound = notFound
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        total = try c.decodeIfPresent(Int.self, forKey: .total) ?? 0
        ready = try c.decodeIfPresent(Int.self, forKey: .ready) ?? 0
        requested = try c.decodeIfPresent(Int.self, forKey: .requested) ?? 0
        queued = try c.decodeIfPresent(Int.self, forKey: .queued) ?? 0
        finding = try c.decodeIfPresent(Int.self, forKey: .finding) ?? 0
        notFound = try c.decodeIfPresent(Int.self, forKey: .notFound) ?? 0
    }

    public var fraction: Double { total > 0 ? Double(ready) / Double(total) : 0 }
}

public struct ImportUnmatched: Decodable, Hashable, Identifiable, Sendable {
    public let position: Int
    public let title: String
    public let artist: String?
    public let reason: String?
    public let status: String
    public var id: String { "\(position)-\(title)" }

    private enum Keys: String, CodingKey { case position, title, artist, reason, status }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        position = try c.decodeIfPresent(Int.self, forKey: .position) ?? 0
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        artist = try c.decodeIfPresent(String.self, forKey: .artist)
        reason = try c.decodeIfPresent(String.self, forKey: .reason)
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? ""
    }
}

/// A playlist being imported from YouTube (`/music/imports`).
public struct PlaylistImport: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let playlistId: String
    public let title: String?
    /// `off`, `add` (only new songs) or `mirror` (add and remove so it matches).
    public let syncMode: String
    /// `fetching`, `working`, `done` or `failed`.
    public let state: String
    public let error: String?
    public let truncated: Bool
    public let maxTracks: Int
    public let progress: ImportProgress
    public let progressText: String
    public let limitMessage: String?
    public let unmatched: [ImportUnmatched]

    private enum Keys: String, CodingKey {
        case id, playlistId, title, syncMode, state, error, truncated, maxTracks, progress, progressText, limitMessage, unmatched
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        playlistId = try c.decodeIfPresent(String.self, forKey: .playlistId) ?? ""
        title = try c.decodeIfPresent(String.self, forKey: .title)
        syncMode = try c.decodeIfPresent(String.self, forKey: .syncMode) ?? "off"
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "working"
        error = try c.decodeIfPresent(String.self, forKey: .error)
        truncated = try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false
        maxTracks = try c.decodeIfPresent(Int.self, forKey: .maxTracks) ?? 0
        progress = try c.decodeIfPresent(ImportProgress.self, forKey: .progress) ?? ImportProgress()
        progressText = try c.decodeIfPresent(String.self, forKey: .progressText) ?? ""
        limitMessage = try c.decodeIfPresent(String.self, forKey: .limitMessage)
        unmatched = try c.decodeIfPresent([ImportUnmatched].self, forKey: .unmatched) ?? []
    }

    public var isBusy: Bool { state == "fetching" || state == "working" }
}

public struct ImportLimit: Decodable, Hashable, Sendable {
    public let daily: Int
    public let used: Int
    public let remaining: Int

    private enum Keys: String, CodingKey { case daily, used, remaining }

    public init(daily: Int = 0, used: Int = 0, remaining: Int = 0) {
        self.daily = daily; self.used = used; self.remaining = remaining
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        daily = try c.decodeIfPresent(Int.self, forKey: .daily) ?? 0
        used = try c.decodeIfPresent(Int.self, forKey: .used) ?? 0
        remaining = try c.decodeIfPresent(Int.self, forKey: .remaining) ?? 0
    }
}

public struct PlaylistImports: Decodable, Hashable, Sendable {
    public let enabled: Bool
    public let youtube: Bool
    public let limit: ImportLimit
    public let imports: [PlaylistImport]

    private enum Keys: String, CodingKey { case enabled, youtube, limit, imports }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
        youtube = try c.decodeIfPresent(Bool.self, forKey: .youtube) ?? true
        limit = try c.decodeIfPresent(ImportLimit.self, forKey: .limit) ?? ImportLimit()
        imports = try c.decodeIfPresent([PlaylistImport].self, forKey: .imports) ?? []
    }

    public var anyBusy: Bool { imports.contains { $0.isBusy } }
}

public enum ImportLogic {
    public static let syncChoices: [(mode: String, label: String, hint: String)] = [
        ("off", "Don\u{2019}t keep in sync", "Import once."),
        ("add", "Add new songs", "Songs added to the original playlist are added here too."),
        ("mirror", "Add and remove", "The playlist always matches the original. Songs taken out there leave this playlist; your library keeps the files."),
    ]

    public static func status(_ i: PlaylistImport) -> String {
        switch i.state {
        case "fetching": return "Reading the playlist\u{2026}"
        case "failed": return i.error ?? "Couldn\u{2019}t read that playlist."
        case "done": return "Finished"
        default: return "Working on it"
        }
    }

    /// Whether the text looks like a YouTube playlist link worth sending (the server checks it properly).
    public static func looksLikePlaylistLink(_ s: String) -> Bool {
        let t = s.trimmingCharacters(in: .whitespacesAndNewlines)
        return t.range(of: "(^|//|\\.)(music\\.)?(youtube\\.com|youtu\\.be)", options: [.regularExpression, .caseInsensitive]) != nil
            && t.contains("list=")
    }
}

public extension TachyonClient {
    func playlistImports() async throws -> PlaylistImports {
        try await get("/music/imports")
    }

    func importPlaylist(url: String, syncMode: String) async throws -> PlaylistImport {
        struct B: Encodable { let url: String; let syncMode: String }
        return try await post("/music/imports", body: B(url: url, syncMode: syncMode))
    }

    func setImportSync(id: String, syncMode: String) async throws {
        struct B: Encodable { let syncMode: String }
        _ = try await send("PUT", "/music/imports/\(Self.segment(id))", body: try JSONEncoder().encode(B(syncMode: syncMode)))
    }

    func stopImport(id: String) async throws {
        _ = try await send("DELETE", "/music/imports/\(Self.segment(id))")
    }
}
