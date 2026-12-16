import Foundation

// Taste and Discover: what a profile told us it loves (asked once per profile, on whichever device
// opens first) and the Discover page Search shows before anything is typed.

/// A genre to pick in onboarding, or a chip on Discover.
public struct GenreOption: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    /// A backdrop from a well-liked title in it.
    public let art: String?
}

public struct GenrePicks: Codable, Hashable, Sendable {
    public var love: [String]
    public var avoid: [String]

    public init(love: [String] = [], avoid: [String] = []) {
        self.love = love
        self.avoid = avoid
    }
}

public struct Taste: Decodable, Hashable, Sendable {
    /// Ask: this profile has neither finished nor skipped the onboarding.
    public let needsOnboarding: Bool
    public let onboarded: Bool
    public let skipped: Bool
    public let genres: GenrePicks
    /// Hearted shows and movies.
    public let titles: [TitleCard]
}

public struct TasteUpdate: Encodable, Sendable {
    public var genres: GenrePicks?
    /// The whole set of loved titles (replaces the hearted shows and movies).
    public var titles: [String]?
    public var done: Bool?
    public var skip: Bool?

    public init(genres: GenrePicks? = nil, titles: [String]? = nil, done: Bool? = nil, skip: Bool? = nil) {
        self.genres = genres
        self.titles = titles
        self.done = done
        self.skip = skip
    }
}

/// A suggestion and why it's there.
public struct DiscoverItem: Decodable, Hashable, Identifiable, Sendable {
    public let card: TitleCard
    /// "Because you liked Severance".
    public let reason: String?

    private enum Keys: String, CodingKey { case reason }

    public init(from decoder: Decoder) throws {
        card = try TitleCard(from: decoder)
        reason = try decoder.container(keyedBy: Keys.self).decodeIfPresent(String.self, forKey: .reason)
    }

    public var id: String { card.id }
}

/// Tonight's pick.
public struct DiscoverPick: Decodable, Hashable, Sendable {
    public let card: TitleCard
    public let reason: String
    public let overview: String?
    public let logo: String?

    private enum Keys: String, CodingKey { case reason, overview, logo }

    public init(from decoder: Decoder) throws {
        card = try TitleCard(from: decoder)
        let c = try decoder.container(keyedBy: Keys.self)
        reason = try c.decodeIfPresent(String.self, forKey: .reason) ?? ""
        overview = try c.decodeIfPresent(String.self, forKey: .overview)
        logo = try c.decodeIfPresent(String.self, forKey: .logo)
    }
}

public struct DiscoverRow: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let subtitle: String?
    /// "poster" or "landscape".
    public let style: String
    public let items: [DiscoverItem]

    public var landscape: Bool { style == "landscape" }
}

/// A film or show the server doesn't have, suggested to request (opens its TMDB page).
public struct RequestSuggestion: Decodable, Hashable, Identifiable, Sendable {
    /// "movie" or "tv".
    public let mediaType: String
    public let tmdbId: Int
    public let title: String
    public let year: Int?
    public let poster: String?
    /// Someone here has already asked for it.
    public let requested: Bool

    public var id: String { "\(mediaType)-\(tmdbId)" }

    private enum Keys: String, CodingKey { case mediaType, tmdbId, title, year, poster, requested }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        mediaType = try c.decode(String.self, forKey: .mediaType)
        tmdbId = try c.decode(Int.self, forKey: .tmdbId)
        title = try c.decode(String.self, forKey: .title)
        year = try c.decodeIfPresent(Int.self, forKey: .year)
        poster = try c.decodeIfPresent(String.self, forKey: .poster)
        requested = try c.decodeIfPresent(Bool.self, forKey: .requested) ?? false
    }
}

/// A row of titles to request, shown after the first `after` library rows.
public struct RequestRow: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let subtitle: String?
    public let after: Int
    public let items: [RequestSuggestion]
}

public struct DiscoverPage: Decodable, Hashable, Sendable {
    public let pick: DiscoverPick?
    public let genres: [GenreOption]
    public let rows: [DiscoverRow]
    /// False while there is nothing to go on yet and the page is a shuffle.
    public let personalised: Bool
    /// Search only: films and shows not on the server, to request (none from older servers).
    public let requestRows: [RequestRow]

    private enum Keys: String, CodingKey { case pick, genres, rows, personalised, requestRows }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        pick = try c.decodeIfPresent(DiscoverPick.self, forKey: .pick)
        genres = try c.decodeIfPresent([GenreOption].self, forKey: .genres) ?? []
        rows = try c.decodeIfPresent([DiscoverRow].self, forKey: .rows) ?? []
        personalised = try c.decodeIfPresent(Bool.self, forKey: .personalised) ?? false
        requestRows = try c.decodeIfPresent([RequestRow].self, forKey: .requestRows) ?? []
    }

    /// One entry of the page in order: a library row, or a row to request placed after it.
    public enum Section: Hashable, Identifiable, Sendable {
        case library(DiscoverRow)
        case request(RequestRow)

        public var id: String {
            switch self {
            case .library(let r): return "library-\(r.id)"
            case .request(let r): return "request-\(r.id)"
            }
        }
    }

    /// The library rows with the rows to request placed among them.
    public var sections: [Section] {
        var out: [Section] = requestRows.filter { $0.after == 0 }.map { .request($0) }
        for (i, row) in rows.enumerated() {
            out.append(.library(row))
            out += requestRows.filter { $0.after == i + 1 }.map { .request($0) }
        }
        out += requestRows.filter { $0.after > rows.count }.map { .request($0) }
        return out
    }
}

/// TMDB, IMDb, Rotten Tomatoes and Metacritic, as far as the server has them.
public struct ExternalRatings: Decodable, Hashable, Sendable {
    public let tmdb: Double?
    public let imdb: Double?
    public let rottenTomatoes: Int?
    public let metacritic: Int?

    /// "TMDB 8.4 · RT 92% · IMDb 8.7".
    public var line: String {
        var parts: [String] = []
        if let t = tmdb { parts.append(String(format: "TMDB %.1f", t)) }
        if let r = rottenTomatoes { parts.append("Rotten Tomatoes \(r)%") }
        if let i = imdb { parts.append(String(format: "IMDb %.1f", i)) }
        if let m = metacritic { parts.append("Metacritic \(m)") }
        return parts.joined(separator: " \u{00B7} ")
    }
}

/// Directors, writers and guest stars of an episode, from TMDB.
public struct EpisodeCredits: Decodable, Hashable, Sendable {
    public struct Guest: Decodable, Hashable, Sendable {
        public let name: String
        public let character: String?
    }

    public let directors: [String]
    public let writers: [String]
    public let guestStars: [Guest]

    private enum Keys: String, CodingKey { case directors, writers, guestStars }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        directors = try c.decodeIfPresent([String].self, forKey: .directors) ?? []
        writers = try c.decodeIfPresent([String].self, forKey: .writers) ?? []
        guestStars = try c.decodeIfPresent([Guest].self, forKey: .guestStars) ?? []
    }

    /// "Directed by … · Written by … · Guest starring …".
    public var line: String {
        var parts: [String] = []
        if !directors.isEmpty { parts.append("Directed by " + directors.joined(separator: ", ")) }
        if !writers.isEmpty { parts.append("Written by " + writers.joined(separator: ", ")) }
        if !guestStars.isEmpty { parts.append("Guest starring " + guestStars.prefix(4).map(\.name).joined(separator: ", ")) }
        return parts.joined(separator: " \u{00B7} ")
    }
}

public extension TachyonClient {
    func taste() async throws -> Taste { try await get("/taste") }

    @discardableResult
    func saveTaste(_ update: TasteUpdate) async throws -> Taste {
        try decode(try await send("PUT", "/taste", body: try JSONEncoder().encode(update)))
    }

    func tasteGenres() async throws -> [GenreOption] { try await get("/taste/genres") }

    /// Titles to pick from in onboarding: the library's best-known, or a search.
    func tasteCandidates(kind: Kind, query: String = "") async throws -> [TitleCard] {
        struct Items: Decodable { let items: [TitleCard] }
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let r: Items = try await get("/taste/titles", query: ["kind": kind == .movie ? "movie" : "show", "q": q.isEmpty ? nil : q])
        return r.items
    }

    /// `pick` walks down the list ("Something else"); `genre` narrows the page to a genre chip.
    func discover(pick: Int = 0, genre: String? = nil) async throws -> DiscoverPage {
        try await get("/discover", query: ["pick": pick > 0 ? String(pick) : nil, "genre": genre])
    }

    func notInterested(id: String) async throws {
        try await send("POST", "/titles/\(Self.segment(id))/not-interested", body: Data("{}".utf8))
    }

    /// A Discover card was opened: a signal for what Discover shows next.
    func recordDiscoverOpen(id: String) async {
        let body = try? JSONEncoder().encode(["titleId": id, "kind": "open", "source": "discover"])
        _ = try? await send("POST", "/taste/events", body: body)
    }

    /// A 1-10 rating (two per star), or nil to clear it.
    func setRating(id: String, rating: Int?) async throws {
        if let rating {
            try await send("PUT", "/titles/\(Self.segment(id))/rating", body: try JSONEncoder().encode(["rating": rating]))
        } else {
            try await send("DELETE", "/titles/\(Self.segment(id))/rating")
        }
    }
}
