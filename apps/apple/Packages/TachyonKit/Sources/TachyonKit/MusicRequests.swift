import Foundation

/// An album on MusicBrainz, with whether the library has it and whether you asked for it.
public struct MusicAlbum: Decodable, Hashable, Identifiable, Sendable {
    public let mbid: String
    public let title: String
    public let artist: String
    public let year: Int?
    public let type: String
    public let studio: Bool
    public let cover: String
    public let inLibrary: Bool
    public let requested: String?
    public var id: String { mbid }

    private enum Keys: String, CodingKey { case mbid, title, artist, year, type, studio, cover, inLibrary, requested }

    public init(mbid: String, title: String, artist: String = "", year: Int? = nil, type: String = "Album", studio: Bool = true, cover: String = "", inLibrary: Bool = false, requested: String? = nil) {
        self.mbid = mbid
        self.title = title
        self.artist = artist
        self.year = year
        self.type = type
        self.studio = studio
        self.cover = cover
        self.inLibrary = inLibrary
        self.requested = requested
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        mbid = try c.decode(String.self, forKey: .mbid)
        title = try c.decode(String.self, forKey: .title)
        artist = try c.decodeIfPresent(String.self, forKey: .artist) ?? ""
        year = try c.decodeIfPresent(Int.self, forKey: .year)
        type = try c.decodeIfPresent(String.self, forKey: .type) ?? ""
        studio = try c.decodeIfPresent(Bool.self, forKey: .studio) ?? false
        cover = try c.decodeIfPresent(String.self, forKey: .cover) ?? ""
        inLibrary = try c.decodeIfPresent(Bool.self, forKey: .inLibrary) ?? false
        requested = try c.decodeIfPresent(String.self, forKey: .requested)
    }

    /// "Radiohead · 1997 · Album".
    public var meta: String {
        [artist.isEmpty ? nil : artist, year.map(String.init), type == "EP" ? "EP" : (studio ? "Album" : (type.isEmpty ? nil : type))]
            .compactMap { $0 }.joined(separator: " \u{00B7} ")
    }
}

public struct MusicArtist: Decodable, Hashable, Identifiable, Sendable {
    public let mbid: String
    public let name: String
    public let disambiguation: String?
    public let country: String?
    public let requested: String?
    public var id: String { mbid }
}

public struct MusicSearchResult: Decodable, Hashable, Sendable {
    public let artists: [MusicArtist]
    public let albums: [MusicAlbum]
}

public struct ArtistAlbums: Decodable, Hashable, Sendable {
    public let albums: [MusicAlbum]
    public let requested: String?
}

public struct MusicRequest: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let kind: String
    public let mbid: String
    public let title: String
    public let artist: String?
    public let year: Int?
    public let cover: String?
    public let watch: Bool
    public let parentId: String?
    public let status: String
    public let detail: String?
    public let progress: RequestProgress?
    public let userName: String?
}

public struct MusicRequestList: Decodable, Hashable, Sendable {
    public let requests: [MusicRequest]
    public let canManage: Bool
}

public struct MusicRequested: Decodable, Hashable, Sendable {
    public let id: String?
    public let status: String
    public let title: String?
    public let albums: Int?
}

public enum MusicLogic {
    public static func statusLabel(_ s: String) -> String {
        switch s {
        case "pending": return "Waiting for approval"
        case "approved": return "Approved"
        case "searching": return "Looking for it"
        case "sent": return "Downloading"
        case "available": return "In your library"
        case "declined": return "Declined"
        case "failed": return "Couldn\u{2019}t find it"
        default: return s
        }
    }

    /// Your own list: albums and artists, not the albums an artist request brought along.
    public static func own(_ all: [MusicRequest]) -> [MusicRequest] {
        all.filter { $0.parentId == nil || $0.kind == "album" }
    }
}

/// A song on an artist's or album's page: `id` is a MusicBrainz recording id or `dz:<id>`.
public struct MusicSong: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let artist: String
    public let album: String?
    public let seconds: Int?
    public let cover: String?
    public let position: Int?
    public let inLibrary: Bool
    public let requested: String?

    private enum Keys: String, CodingKey { case id, title, artist, album, seconds, cover, position, inLibrary, requested }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        title = try c.decode(String.self, forKey: .title)
        artist = try c.decodeIfPresent(String.self, forKey: .artist) ?? ""
        album = try c.decodeIfPresent(String.self, forKey: .album)
        seconds = try c.decodeIfPresent(Int.self, forKey: .seconds)
        cover = try c.decodeIfPresent(String.self, forKey: .cover)
        position = try c.decodeIfPresent(Int.self, forKey: .position)
        inLibrary = try c.decodeIfPresent(Bool.self, forKey: .inLibrary) ?? false
        requested = try c.decodeIfPresent(String.self, forKey: .requested)
    }

    /// "Discovery · 5:20" (the album only where asked for).
    public func meta(withAlbum: Bool) -> String {
        let time = seconds.map { String(format: "%d:%02d", $0 / 60, $0 % 60) }
        return [withAlbum ? album : nil, time].compactMap { $0 }.joined(separator: " \u{00B7} ")
    }
}

/// An artist's page for music to request.
public struct MusicArtistPage: Decodable, Hashable, Sendable {
    public struct Artist: Decodable, Hashable, Sendable {
        public let mbid: String
        public let name: String
        public let image: String?
        public let disambiguation: String?
        public let country: String?
    }
    public let artist: Artist
    public let requested: String?
    public let songs: [MusicSong]
    public let albums: [MusicAlbum]
    public let otherAlbums: [MusicAlbum]
    public let singles: [MusicAlbum]

    private enum Keys: String, CodingKey { case artist, requested, songs, albums, otherAlbums, singles }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        artist = try c.decode(Artist.self, forKey: .artist)
        requested = try c.decodeIfPresent(String.self, forKey: .requested)
        songs = try c.decodeIfPresent([MusicSong].self, forKey: .songs) ?? []
        albums = try c.decodeIfPresent([MusicAlbum].self, forKey: .albums) ?? []
        otherAlbums = try c.decodeIfPresent([MusicAlbum].self, forKey: .otherAlbums) ?? []
        singles = try c.decodeIfPresent([MusicAlbum].self, forKey: .singles) ?? []
    }
}

/// An album's page for music to request.
public struct MusicAlbumPage: Decodable, Hashable, Sendable {
    public let album: MusicAlbum
    public let songs: [MusicSong]
}

public extension TachyonClient {
    func musicArtistPage(_ mbid: String) async throws -> MusicArtistPage {
        try await get("/music/catalog/artists/\(Self.segment(mbid))")
    }

    func musicAlbumPage(_ mbid: String) async throws -> MusicAlbumPage {
        try await get("/music/catalog/albums/\(Self.segment(mbid))")
    }

    func musicSearch(_ q: String) async throws -> MusicSearchResult {
        try await get("/music/catalog/search", query: ["q": q])
    }

    func artistAlbums(_ mbid: String) async throws -> ArtistAlbums {
        try await get("/music/catalog/artists/\(Self.segment(mbid))/albums")
    }

    func musicRequests(all: Bool = false) async throws -> MusicRequestList {
        try await get("/music/requests", query: ["scope": all ? "all" : nil])
    }

    func requestMusic(kind: String, mbid: String, watch: Bool = false) async throws -> MusicRequested {
        struct B: Encodable { let kind: String; let mbid: String; let watch: Bool }
        return try await post("/music/requests", body: B(kind: kind, mbid: mbid, watch: watch))
    }

    /// `approve`, `decline` or `remove`.
    func musicRequestAction(id: String, action: String) async throws {
        if action == "remove" {
            _ = try await send("DELETE", "/music/requests/\(Self.segment(id))")
        } else {
            _ = try await send("POST", "/music/requests/\(Self.segment(id))/\(action)", body: Data("{}".utf8))
        }
    }
}

// MARK: - Books (audiobooks and e-books)

/// A book on Open Library, with whether a books library has it in the asked form.
public struct BookHit: Decodable, Hashable, Identifiable, Sendable {
    public let work: String
    public let title: String
    public let author: String?
    public let year: Int?
    public let cover: String?
    public let inLibrary: Bool
    public let requested: String?
    public var id: String { work }

    /// "Frank Herbert · 1965".
    public var meta: String { [author, year.map(String.init)].compactMap { $0 }.joined(separator: " \u{00B7} ") }
}

public struct BookSearchResult: Decodable, Hashable, Sendable {
    public let books: [BookHit]
}

public struct BookRequest: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let kind: String
    public let work: String
    public let title: String
    public let author: String?
    public let year: Int?
    public let cover: String?
    public let status: String
    public let detail: String?
    public let progress: RequestProgress?
    public let userName: String?
}

public struct BookRequestList: Decodable, Hashable, Sendable {
    public let requests: [BookRequest]
    public let canManage: Bool
}

public enum BookLogic {
    public static func kindLabel(_ k: String) -> String { k == "audiobook" ? "Audiobook" : "E-book" }
}

public extension TachyonClient {
    /// `kind`: `audiobook` or `ebook`.
    func bookSearch(_ q: String, kind: String) async throws -> BookSearchResult {
        try await get("/books/catalog/search", query: ["q": q, "kind": kind])
    }

    func bookRequests(all: Bool = false) async throws -> BookRequestList {
        try await get("/books/requests", query: ["scope": all ? "all" : nil])
    }

    func requestBook(kind: String, work: String) async throws -> MusicRequested {
        struct B: Encodable { let kind: String; let work: String }
        return try await post("/books/requests", body: B(kind: kind, work: work))
    }

    /// `approve`, `decline` or `remove`.
    func bookRequestAction(id: String, action: String) async throws {
        if action == "remove" {
            _ = try await send("DELETE", "/books/requests/\(Self.segment(id))")
        } else {
            _ = try await send("POST", "/books/requests/\(Self.segment(id))/\(action)", body: Data("{}".utf8))
        }
    }
}

// MARK: - Picks (music and books libraries)

public struct PickRow<Item: Decodable & Hashable & Sendable & Identifiable>: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let title: String
    public let items: [Item]
}

public struct SuggestedArtist: Decodable, Hashable, Sendable, Identifiable {
    public let mbid: String
    public let name: String
    public var id: String { mbid }
}

/// Tonight's pick on a picks page: one item and why it's there.
public struct PicksHero<Item: Decodable & Hashable & Sendable>: Decodable, Hashable, Sendable {
    public let item: Item
    public let reason: String
}

/// A genre chip on a picks page: pass `id` back as `genre`.
public struct PicksGenre: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
}

/// Shown instead of rows when there's nothing yet: what's missing and what to do.
public struct PicksEmpty: Decodable, Hashable, Sendable {
    public let title: String
    public let message: String
    public let canRequest: Bool
}

/// `/music/discover`: rows of album picks, and artists like yours that the library doesn't have.
/// Everything after `suggestedArtists` is optional: older servers don't send it.
/// Something to request on Music or Books Discover: an artist (`id` its MusicBrainz id) or a
/// book (`id` its Open Library work), with a picture.
public struct PickRequest: Decodable, Hashable, Identifiable, Sendable {
    /// "artist" or "book".
    public let kind: String
    public let id: String
    public let title: String
    public let subtitle: String?
    public let image: String?
    /// This profile already asked for it: the request's status (pending, approved, searching,
    /// sent, available, failed). Older servers leave it out.
    public let requested: String?
}

/// A row of things to request, shown after the first `after` library rows.
public struct PickRequestRow: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let after: Int
    public let items: [PickRequest]
}

public struct MusicPicks: Decodable, Hashable, Sendable {
    public let rows: [PickRow<AlbumCard>]
    /// Artists to request, with pictures, among the rows (nil from older servers).
    public let requestRows: [PickRequestRow]?
    public let suggestedArtists: [SuggestedArtist]
    public let suggestedTitle: String?
    public let genres: [PicksGenre]?
    public let pick: PicksHero<AlbumCard>?
    public let empty: PicksEmpty?
    public let canRequest: Bool?
}

/// `/books/discover`: rows of book picks, and books by your authors that no library has.
public struct BookPicks: Decodable, Hashable, Sendable {
    public let rows: [PickRow<BookCard>]
    /// Books to request, with covers, among the rows (nil from older servers).
    public let requestRows: [PickRequestRow]?
    public let suggestedBooks: [BookHit]
    public let suggestedTitle: String?
    public let genres: [PicksGenre]?
    public let pick: PicksHero<BookCard>?
    public let empty: PicksEmpty?
    public let canRequest: Bool?
}

public extension TachyonClient {
    /// `genre` narrows to a chip, `pick` walks down "Something else".
    func musicPicks(genre: String? = nil, pick: Int = 0) async throws -> MusicPicks {
        try await get("/music/discover", query: ["genre": genre, "pick": pick > 0 ? String(pick) : nil])
    }
    /// `kind` ("audiobook" or "ebook") narrows the picks to one form; nil is both.
    func bookPicks(kind: String? = nil, genre: String? = nil, pick: Int = 0) async throws -> BookPicks {
        try await get("/books/discover", query: ["kind": kind, "genre": genre, "pick": pick > 0 ? String(pick) : nil])
    }
}
