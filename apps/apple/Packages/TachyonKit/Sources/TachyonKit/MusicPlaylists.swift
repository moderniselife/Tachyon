import Foundation

// MARK: - Music playlists (`/music/playlists`)

/// A playlist in the list: name, size and up to four album covers.
public struct MusicPlaylistCard: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let description: String?
    public let trackCount: Int
    public let durationMs: Int
    public let covers: [String]

    private enum Keys: String, CodingKey { case id, name, description, trackCount, durationMs, covers }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
        description = try c.decodeIfPresent(String.self, forKey: .description)
        trackCount = try c.decodeIfPresent(Int.self, forKey: .trackCount) ?? 0
        durationMs = try c.decodeIfPresent(Int.self, forKey: .durationMs) ?? 0
        covers = try c.decodeIfPresent([String].self, forKey: .covers) ?? []
    }
}

/// One entry of a playlist. `itemId` identifies the entry (a track may appear twice).
public struct MusicPlaylistItem: Decodable, Hashable, Identifiable, Sendable {
    public let track: TrackDto
    public let itemId: String
    public var id: String { itemId }

    private enum Keys: String, CodingKey { case itemId }

    public init(from decoder: Decoder) throws {
        track = try TrackDto(from: decoder)
        itemId = try decoder.container(keyedBy: Keys.self).decode(String.self, forKey: .itemId)
    }
}

public struct MusicPlaylistDetail: Decodable, Hashable, Identifiable, Sendable {
    public let card: MusicPlaylistCard
    public let items: [MusicPlaylistItem]
    /// Set when the playlist came from an import.
    public let importId: String?
    /// Songs still to arrive (imports); they join the playlist by themselves.
    public let waiting: Int

    public var id: String { card.id }

    private enum Keys: String, CodingKey { case items, importId, waiting }

    public init(from decoder: Decoder) throws {
        card = try MusicPlaylistCard(from: decoder)
        let c = try decoder.container(keyedBy: Keys.self)
        items = try c.decodeIfPresent([MusicPlaylistItem].self, forKey: .items) ?? []
        importId = try c.decodeIfPresent(String.self, forKey: .importId)
        waiting = try c.decodeIfPresent(Int.self, forKey: .waiting) ?? 0
    }
}

public enum PlaylistLogic {
    /// The entry ids after moving the one at `from` to `to` (what `PUT /music/playlists/{id}/order` takes).
    public static func moved(_ ids: [String], from: Int, to: Int) -> [String] {
        guard ids.indices.contains(from), ids.indices.contains(to), from != to else { return ids }
        var out = ids
        out.insert(out.remove(at: from), at: to)
        return out
    }

    /// "12 songs", "1 song".
    public static func countText(_ n: Int) -> String { n == 1 ? "1 song" : "\(n) songs" }

    /// The placeholder line for songs still on their way into an imported playlist.
    public static func waitingText(_ n: Int) -> String {
        n == 1 ? "1 song is still on its way" : "\(n) songs are still on their way"
    }

    /// Whether the playlist should be asked about again soon.
    public static func needsRefresh(_ d: MusicPlaylistDetail) -> Bool { d.waiting > 0 }
}

public extension TachyonClient {
    func musicPlaylists() async throws -> [MusicPlaylistCard] {
        struct L: Decodable {
            let items: [MusicPlaylistCard]
            private enum Keys: String, CodingKey { case items }
            init(from decoder: Decoder) throws {
                items = try decoder.container(keyedBy: Keys.self).decodeIfPresent([MusicPlaylistCard].self, forKey: .items) ?? []
            }
        }
        let l: L = try await get("/music/playlists")
        return l.items
    }

    func musicPlaylist(id: String) async throws -> MusicPlaylistDetail {
        try await get("/music/playlists/\(Self.segment(id))")
    }

    @discardableResult
    func createMusicPlaylist(name: String, trackIds: [String] = []) async throws -> MusicPlaylistDetail {
        struct B: Encodable { let name: String; let trackIds: [String] }
        return try await post("/music/playlists", body: B(name: name, trackIds: trackIds))
    }

    func addToMusicPlaylist(id: String, trackIds: [String]) async throws {
        struct B: Encodable { let trackIds: [String] }
        _ = try await send("POST", "/music/playlists/\(Self.segment(id))/tracks", body: try JSONEncoder().encode(B(trackIds: trackIds)))
    }

    func removeFromMusicPlaylist(id: String, itemId: String) async throws {
        _ = try await send("DELETE", "/music/playlists/\(Self.segment(id))/tracks/\(Self.segment(itemId))")
    }

    func reorderMusicPlaylist(id: String, itemIds: [String]) async throws {
        struct B: Encodable { let itemIds: [String] }
        _ = try await send("PUT", "/music/playlists/\(Self.segment(id))/order", body: try JSONEncoder().encode(B(itemIds: itemIds)))
    }

    func renameMusicPlaylist(id: String, name: String) async throws {
        struct B: Encodable { let name: String }
        _ = try await send("PATCH", "/music/playlists/\(Self.segment(id))", body: try JSONEncoder().encode(B(name: name)))
    }

    func deleteMusicPlaylist(id: String) async throws {
        _ = try await send("DELETE", "/music/playlists/\(Self.segment(id))")
    }
}
