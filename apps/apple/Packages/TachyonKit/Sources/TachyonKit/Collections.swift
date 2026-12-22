import Foundation

// MARK: - Collections, watchlist, playlists and play queues

public struct CollectionSummary: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let description: String?
    public let kind: String
    public let pinned: Bool
    public let count: Int
    public let art: [Art]
}

public struct PlaylistSummary: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let description: String?
    public let count: Int
    public let durationMs: Int
    public let art: [Art]
}

public struct PlaylistItem: Decodable, Hashable, Identifiable, Sendable {
    public let itemId: String
    public let title: MediaCard
    public var id: String { itemId }
}

public struct PlaylistDetail: Decodable, Hashable, Sendable {
    public let summary: PlaylistSummary
    public let items: [PlaylistItem]

    private enum Keys: String, CodingKey { case items }

    public init(from decoder: Decoder) throws {
        summary = try PlaylistSummary(from: decoder)
        items = try decoder.container(keyedBy: Keys.self).decodeIfPresent([PlaylistItem].self, forKey: .items) ?? []
    }

    public var id: String { summary.id }
}

public struct Marks: Decodable, Hashable, Sendable {
    public let watchlist: [String]
    public let favorites: [String]
    public let ratings: [String: Int]
}

public struct PlayQueue: Decodable, Hashable, Sendable {
    public let id: String
    public let index: Int
    public let count: Int
    public let shuffle: Bool
    public let items: [MediaCard]
}

public struct QueueStep: Decodable, Hashable, Sendable {
    public let index: Int
    public let count: Int
    /// `nil` past the end of the queue.
    public let item: MediaCard?
}

/// Body of `POST /queues`: one source plus optional shuffle and start.
public struct QueueRequest: Encodable, Hashable, Sendable {
    public var playlistId: String?
    public var collectionId: String?
    public var titleId: String?
    public var titleIds: [String]?
    public var shuffle: Bool?
    public var startTitleId: String?
    public var startItemId: String?

    public init(playlistId: String? = nil, collectionId: String? = nil, titleId: String? = nil, titleIds: [String]? = nil,
                shuffle: Bool? = nil, startTitleId: String? = nil, startItemId: String? = nil) {
        self.playlistId = playlistId
        self.collectionId = collectionId
        self.titleId = titleId
        self.titleIds = titleIds
        self.shuffle = shuffle
        self.startTitleId = startTitleId
        self.startItemId = startItemId
    }

    public static func playlist(_ id: String, shuffle: Bool = false, startItemId: String? = nil) -> QueueRequest {
        QueueRequest(playlistId: id, shuffle: shuffle ? true : nil, startItemId: startItemId)
    }

    public static func collection(_ id: String, shuffle: Bool = false) -> QueueRequest {
        QueueRequest(collectionId: id, shuffle: shuffle ? true : nil)
    }
}

/// Where a client is in a server play queue. Applies the answers of `next`, `previous` and `position`.
public struct QueueCursor: Hashable, Sendable {
    public let id: String
    public private(set) var index: Int
    public private(set) var count: Int

    public init(id: String, index: Int, count: Int) {
        self.id = id
        self.index = index
        self.count = count
    }

    public init(queue: PlayQueue) {
        self.init(id: queue.id, index: queue.index, count: queue.count)
    }

    /// Takes a step answer and returns the title id to play next, or nil when the queue is finished.
    public mutating func apply(_ step: QueueStep) -> String? {
        index = step.index
        count = step.count
        return step.item?.id
    }

    public var hasNext: Bool { index + 1 < count }
    public var hasPrevious: Bool { index > 0 }
    public var label: String { "\(index + 1) of \(count)" }
}

public extension TachyonClient {
    func collections() async throws -> [CollectionSummary] { try await get("/collections") }

    func collection(id: String) async throws -> CollectionSummary { try await get("/collections/\(Self.segment(id))") }

    func collectionTitles(id: String, cursor: String? = nil, limit: Int = 60) async throws -> Page<TitleCard> {
        try await get("/collections/\(Self.segment(id))/titles", query: ["limit": String(limit), "cursor": cursor])
    }

    /// What this profile hearted, newest first.
    func favorites(cursor: String? = nil, limit: Int = 60) async throws -> Page<TitleCard> {
        try await get("/favorites", query: ["limit": String(limit), "cursor": cursor])
    }

    /// `kind`: "movie" or "show" for one kind only (the My List tabs); nil for both.
    func watchlist(cursor: String? = nil, limit: Int = 60, kind: String? = nil) async throws -> Page<TitleCard> {
        try await get("/watchlist", query: ["limit": String(limit), "cursor": cursor, "kind": kind])
    }

    func setWatchlist(id: String, on: Bool) async throws {
        try await send(on ? "PUT" : "DELETE", "/titles/\(Self.segment(id))/watchlist", body: on ? Data("{}".utf8) : nil)
    }

    /// The title page opened: the server prepares the file Play would start (one round trip to a
    /// slow source), so pressing Play a few seconds later starts at once.
    func warm(id: String) async throws {
        try await send("POST", "/titles/\(Self.segment(id))/warm")
    }

    func setFavorite(id: String, on: Bool) async throws {
        try await send(on ? "PUT" : "DELETE", "/titles/\(Self.segment(id))/favorite", body: on ? Data("{}".utf8) : nil)
    }

    /// Marks the copies of a movie, episode, season or show as the wrong language (hidden until a
    /// copy in the right language arrives) and asks for the English version. Returns the server's
    /// one-line summary.
    func markWrongLanguage(id: String, request: Bool = true) async throws -> WrongLanguageResult {
        try await post("/titles/\(Self.segment(id))/wrong-language", body: ["request": request])
    }

    func marks() async throws -> Marks { try await get("/marks") }

    func playlists() async throws -> [PlaylistSummary] { try await get("/playlists") }

    func playlist(id: String) async throws -> PlaylistDetail { try await get("/playlists/\(Self.segment(id))") }

    func createQueue(_ request: QueueRequest) async throws -> PlayQueue { try await post("/queues", body: request) }

    func queueNext(id: String) async throws -> QueueStep {
        try decode(try await send("POST", "/queues/\(Self.segment(id))/next", body: Data("{}".utf8)))
    }

    func queuePrevious(id: String) async throws -> QueueStep {
        try decode(try await send("POST", "/queues/\(Self.segment(id))/previous", body: Data("{}".utf8)))
    }
}

public struct WrongLanguageResult: Decodable, Sendable {
    public struct Request: Decodable, Sendable {
        public let made: Bool
        public let status: String?
        public let why: String?
    }
    public let marked: Int
    public let hidden: Bool
    public let request: Request?

    /// What happened, in a sentence.
    public func summary(_ label: String) -> String {
        var s = marked == 0 ? "Nothing in \(label) was available to mark." : "Marked \(label) as the wrong language\(hidden ? " and hid it" : "")."
        if let r = request {
            if r.made { s += r.status == "pending" ? " The English version was requested and is waiting for approval." : " The English version was requested." }
            else { s += " " + (r.why ?? "It could not be requested.") }
        }
        return s
    }
}
