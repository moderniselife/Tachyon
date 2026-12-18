import Foundation

// MARK: - Music models

public struct ArtistCard: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let albumCount: Int
    public let trackCount: Int
    public let art: Art
    public let meta: String
}

public struct AlbumCard: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let artist: String
    public let artistId: String?
    public let year: Int?
    public let genre: String?
    public let compilation: Bool
    public let trackCount: Int
    public let durationMs: Int
    public let art: Art
    public let meta: String
}

public struct TrackDto: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let artist: String?
    public let albumArtist: String?
    public let artistId: String?
    public let album: String?
    public let albumId: String?
    public let disc: Int?
    public let track: Int?
    public let durationMs: Int?
    public let codec: String?
    public let bitrateKbps: Int?
    public let year: Int?
    public let genre: String?
    /// The album's cover URL.
    public let art: String?
}

public struct Gapless: Decodable, Hashable, Sendable {
    public let encoderDelay: Int?
    public let encoderPadding: Int?
    public let sampleRate: Int?

    /// Seconds of padding at the end of the file (what a web client switches early by).
    public var paddingSeconds: Double? {
        guard let p = encoderPadding, let r = sampleRate, r > 0 else { return nil }
        return Double(p) / Double(r)
    }
}

public struct ReplayGain: Decodable, Hashable, Sendable {
    public let trackGain: Double?
    public let trackPeak: Double?
    public let albumGain: Double?
    public let albumPeak: Double?
}

/// A track in a server-built play queue: a `TrackDto` plus its stream URL.
public struct QueueItem: Decodable, Hashable, Identifiable, Sendable {
    public let track: TrackDto
    public let url: String
    public let mime: String?
    public let method: String?
    public let continuesToNext: Bool
    public let replayGain: ReplayGain?
    public let gapless: Gapless?

    private enum Keys: String, CodingKey { case url, mime, method, continuesToNext, replayGain, gapless }

    public init(from decoder: Decoder) throws {
        track = try TrackDto(from: decoder)
        let c = try decoder.container(keyedBy: Keys.self)
        url = try c.decode(String.self, forKey: .url)
        mime = try c.decodeIfPresent(String.self, forKey: .mime)
        method = try c.decodeIfPresent(String.self, forKey: .method)
        continuesToNext = try c.decodeIfPresent(Bool.self, forKey: .continuesToNext) ?? false
        replayGain = try? c.decodeIfPresent(ReplayGain.self, forKey: .replayGain)
        gapless = try? c.decodeIfPresent(Gapless.self, forKey: .gapless)
    }

    public var id: String { track.id }
    public var title: String { track.title }
    public var artist: String { track.artist ?? track.albumArtist ?? "" }
    public var album: String { track.album ?? "" }
    public var durationMs: Int? { track.durationMs }
}

public struct MusicQueueResponse: Decodable, Hashable, Sendable {
    public let items: [QueueItem]
    public let index: Int
}

public struct AlbumDetail: Decodable, Hashable, Sendable {
    public let album: AlbumCard
    public let tracks: [TrackDto]

    private enum Keys: String, CodingKey { case tracks }

    public init(from decoder: Decoder) throws {
        album = try AlbumCard(from: decoder)
        tracks = try decoder.container(keyedBy: Keys.self).decodeIfPresent([TrackDto].self, forKey: .tracks) ?? []
    }
}

public struct ArtistDetail: Decodable, Hashable, Sendable {
    public let artist: ArtistCard
    public let albums: [AlbumCard]

    private enum Keys: String, CodingKey { case albums }

    public init(from decoder: Decoder) throws {
        artist = try ArtistCard(from: decoder)
        albums = try decoder.container(keyedBy: Keys.self).decodeIfPresent([AlbumCard].self, forKey: .albums) ?? []
    }
}

/// Codecs the client plays directly: the server transcodes the rest.
public struct MusicProfile: Encodable, Hashable, Sendable {
    public var audioCodecs: [String]
    public var maxBitrateKbps: Int?

    public init(audioCodecs: [String], maxBitrateKbps: Int? = nil) {
        self.audioCodecs = audioCodecs
        self.maxBitrateKbps = maxBitrateKbps
    }

    /// What AVPlayer plays natively.
    public static let apple = MusicProfile(audioCodecs: ["mp3", "aac", "alac", "flac", "wav", "aiff", "aif"])
}

public struct MusicQueueRequest: Encodable, Hashable, Sendable {
    public var albumId: String?
    public var artistId: String?
    public var playlistId: String?
    public var trackIds: [String]?
    public var libraryId: String?
    public var shuffle: Bool?
    public var startTrackId: String?
    public var limit: Int?
    public var profile: MusicProfile? = .apple

    public init(albumId: String? = nil, artistId: String? = nil, playlistId: String? = nil, trackIds: [String]? = nil, libraryId: String? = nil,
                shuffle: Bool? = nil, startTrackId: String? = nil, limit: Int? = nil, profile: MusicProfile? = .apple) {
        self.albumId = albumId
        self.artistId = artistId
        self.playlistId = playlistId
        self.trackIds = trackIds
        self.libraryId = libraryId
        self.shuffle = shuffle
        self.startTrackId = startTrackId
        self.limit = limit
        self.profile = profile
    }
}

// MARK: - Queue logic

/// Position in a music queue and what an AVQueuePlayer should be holding. The player keeps the current
/// item and a few after it, so the next track is already buffered when the current one ends (gapless).
public struct MusicQueueState: Equatable, Sendable {
    public private(set) var count: Int
    public private(set) var index: Int
    /// How many items beyond the current one stay enqueued in the player.
    public let lookahead: Int

    public init(count: Int, index: Int = 0, lookahead: Int = 2) {
        self.count = count
        self.index = count == 0 ? 0 : min(max(0, index), count - 1)
        self.lookahead = lookahead
    }

    public var hasNext: Bool { index + 1 < count }
    public var hasPrevious: Bool { index > 0 }

    /// Indices the player should hold: current through current + lookahead.
    public var window: Range<Int> {
        guard count > 0 else { return 0..<0 }
        return index..<min(count, index + lookahead + 1)
    }

    /// Indices to add to the player after `lastEnqueued`, to refill the window.
    public func toEnqueue(after lastEnqueued: Int) -> [Int] {
        guard count > 0 else { return [] }
        let upper = min(count, index + lookahead + 1)
        guard lastEnqueued + 1 < upper else { return [] }
        return Array((lastEnqueued + 1)..<upper)
    }

    /// Moves to the next item. Returns false at the end.
    @discardableResult
    public mutating func advance() -> Bool {
        guard hasNext else { return false }
        index += 1
        return true
    }

    public mutating func jump(to i: Int) {
        guard count > 0 else { return }
        index = min(max(0, i), count - 1)
    }

    public enum PreviousAction: Equatable, Sendable {
        case restartCurrent
        case goBack
    }

    /// After this many seconds, Previous restarts the track instead of going back.
    public static let restartThreshold: Double = 3

    public func previousAction(elapsedSeconds: Double) -> PreviousAction {
        (elapsedSeconds > Self.restartThreshold || !hasPrevious) ? .restartCurrent : .goBack
    }

    public mutating func goBack() {
        if hasPrevious { index -= 1 }
    }
}

// MARK: - Client

public extension TachyonClient {
    func albums(sort: String = "title", cursor: String? = nil, limit: Int = 60) async throws -> Page<AlbumCard> {
        try await get("/music/albums", query: ["sort": sort, "limit": String(limit), "cursor": cursor])
    }

    func artists(cursor: String? = nil, limit: Int = 60) async throws -> Page<ArtistCard> {
        try await get("/music/artists", query: ["limit": String(limit), "cursor": cursor])
    }

    func album(id: String) async throws -> AlbumDetail { try await get("/music/albums/\(Self.segment(id))") }

    func artist(id: String) async throws -> ArtistDetail { try await get("/music/artists/\(Self.segment(id))") }

    func musicQueue(_ request: MusicQueueRequest) async throws -> MusicQueueResponse {
        try await post("/music/queue", body: request)
    }
}

/// `GET /music/search`: the library's artists and albums matching a search (tracks are left out
/// of Search's Music results).
public struct LibraryMusicSearch: Decodable, Hashable, Sendable {
    public let artists: [ArtistCard]
    public let albums: [AlbumCard]

    private enum Keys: String, CodingKey { case artists, albums }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        artists = try c.decodeIfPresent([ArtistCard].self, forKey: .artists) ?? []
        albums = try c.decodeIfPresent([AlbumCard].self, forKey: .albums) ?? []
    }
}

public extension TachyonClient {
    /// The library's music matching `q` (Search with the Music chip on).
    func searchLibraryMusic(_ q: String) async throws -> LibraryMusicSearch {
        try await get("/music/search", query: ["q": q])
    }
}
