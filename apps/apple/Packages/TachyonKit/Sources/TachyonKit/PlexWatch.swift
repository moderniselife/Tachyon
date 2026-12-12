import Foundation

// Plex watch history: a profile links its Plex account (Plex's sign-in page, or a code typed at
// plex.tv/link on TVs); the server then brings watched and in-progress titles across and marks what
// the profile finishes here as watched on Plex.

public struct PlexWatchStatus: Decodable, Hashable, Sendable {
    public let linked: Bool
    public let username: String?
    public let sendToPlex: Bool?
    public let syncing: Bool?
    public let lastSyncAt: String?
    public let error: String?
}

public struct PlexLinkStart: Decodable, Hashable, Sendable {
    /// Plex's sign-in page for this code (phones, tablets, Macs).
    public let url: String
    public let code: String
    /// Where to type `code` (TVs): plex.tv/link.
    public let linkUrl: String
}

public struct PlexLinkPoll: Decodable, Hashable, Sendable {
    /// `pending`, `linked` or `expired`.
    public let status: String
    public let username: String?
}

public extension TachyonClient {
    func plexWatchStatus() async throws -> PlexWatchStatus { try await get("/plex-watch/status") }

    /// `short`: a four-character code for plex.tv/link (TVs).
    func plexLinkStart(short: Bool) async throws -> PlexLinkStart {
        try decode(try await send("POST", "/plex-watch/link/start", query: short ? ["short": "1"] : [:]))
    }

    func plexLinkPoll() async throws -> PlexLinkPoll {
        try decode(try await send("POST", "/plex-watch/link/poll"))
    }

    func plexUnlink() async throws {
        try await send("DELETE", "/plex-watch/link")
    }

    func plexSyncNow() async throws {
        try await send("POST", "/plex-watch/sync")
    }

    func plexWatchPrefs(sendToPlex: Bool) async throws {
        struct B: Encodable { let sendToPlex: Bool }
        try await send("PUT", "/plex-watch/prefs", body: try JSONEncoder().encode(B(sendToPlex: sendToPlex)))
    }
}
