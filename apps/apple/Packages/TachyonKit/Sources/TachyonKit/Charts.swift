import Foundation

// Top 10 on Netflix and Popular on the other streaming services: in the library (titleId) or
// not (request it, watch its trailer).

public struct ChartItem: Decodable, Hashable, Identifiable, Sendable {
    public let rank: Int
    /// `movie` or `tv`.
    public let mediaType: String
    public let tmdbId: Int
    public let title: String
    public let year: Int?
    public let overview: String?
    public let poster: String?
    public let backdrop: String?
    public let titleId: String?
    public let season: String?
    /// Not here but requested: by this account (`mine`) or someone else (`others`).
    public let requested: String?
    /// On this profile's list, waiting for it to arrive.
    public let wanted: Bool?

    /// Rank first: Netflix lists each season on its own, so one show can be in a chart twice.
    public var id: String { "\(rank)-\(mediaType)-\(tmdbId)" }

    public init(rank: Int, mediaType: String, tmdbId: Int, title: String, year: Int? = nil, overview: String? = nil,
                poster: String? = nil, backdrop: String? = nil, titleId: String? = nil, season: String? = nil,
                requested: String? = nil, wanted: Bool? = nil) {
        self.rank = rank
        self.mediaType = mediaType
        self.tmdbId = tmdbId
        self.title = title
        self.year = year
        self.overview = overview
        self.poster = poster
        self.backdrop = backdrop
        self.titleId = titleId
        self.season = season
        self.requested = requested
        self.wanted = wanted
    }
}

/// Something on the profile's list that the library doesn't have yet.
public struct WantedItem: Decodable, Hashable, Identifiable, Sendable {
    public let mediaType: String
    public let tmdbId: Int
    public let title: String
    public let year: Int?
    public let poster: String?

    public var id: String { "\(mediaType)-\(tmdbId)" }

    /// As a chart item.
    public var chartItem: ChartItem {
        ChartItem(rank: 0, mediaType: mediaType, tmdbId: tmdbId, title: title, year: year, poster: poster, wanted: true)
    }
}

struct WantedResponse: Decodable { let items: [WantedItem] }

/// Where a title that isn't in the library stands for this person, and what the sheet offers
/// (the same words as the web app's lib/chartRequest.ts).
public struct ChartRequestState: Equatable, Sendable {
    public enum Requested: String, Sendable { case mine, others, none }
    public let requested: Requested
    /// On this profile's list: they're told when it arrives.
    public let onList: Bool
    public let primary: String
    /// The main button does nothing more.
    public let primaryDone: Bool
    public let status: String

    /// `created`: what Request just answered (`watching`: someone else had asked, so it went on
    /// the list); `listed`: what the list button just did, if anything.
    public init(_ item: ChartItem, created: String? = nil, listed: Bool? = nil, requestStatus: String? = nil) {
        let where_ = (requestStatus ?? (created == "watching" ? nil : created)).map { TmdbRequests.statusLabel($0) }
        let r: Requested
        if item.requested == "mine" || (created != nil && created != "watching") { r = .mine }
        else if item.requested == "others" || created == "watching" { r = .others }
        else { r = .none }
        requested = r
        let on = listed ?? (item.wanted == true || created == "watching")
        onList = on
        switch r {
        case .mine:
            primary = "Requested"; primaryDone = true; status = where_ ?? "Requested: you'll be told when it's ready"
        case .others where on:
            primary = "Requested · You'll be told"; primaryDone = true; status = where_.map { "Requested by someone else: \($0)" } ?? "Requested by someone else: you'll be told when it's ready"
        case .others:
            primary = "Requested · Notify me"; primaryDone = false; status = "Requested by someone else"
        case .none:
            primary = item.mediaType == "tv" ? "Request all seasons" : "Request"; primaryDone = false
            status = on ? "On your list: you'll be told when it's here" : "Not in your library yet"
        }
    }

    /// The little badge on a chart poster that isn't in the library.
    public static func badge(_ item: ChartItem) -> String {
        if item.requested != nil { return "Requested" }
        if item.wanted == true { return "On your list" }
        return "Not here yet"
    }
}

public struct Chart: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let service: String?
    /// `official`, `popular` or `custom`.
    public let kind: String
    public let week: String?
    public let items: [ChartItem]
    /// Titles like the #1 that the library already has.
    public let related: [ChartItem]?
}

public struct ChartRegion: Decodable, Hashable, Identifiable, Sendable {
    public let code: String
    public let name: String
    public var id: String { code }
}

public struct ChartsResponse: Decodable, Sendable {
    public let charts: [Chart]
    public let region: String?
    public let regions: [ChartRegion]?
}

public struct TrailerKey: Decodable, Sendable {
    public let key: String
}

public extension TachyonClient {
    func charts() async throws -> [Chart] {
        let r: ChartsResponse = try await get("/charts")
        return r.charts
    }

    /// A country's charts (the server's own when nil), with the countries there are.
    func chartsPage(region: String?) async throws -> ChartsResponse {
        try await get("/charts", query: ["region": region])
    }

    /// What this profile put on its list that isn't here yet.
    func wanted() async throws -> [WantedItem] {
        let r: WantedResponse = try await get("/wanted")
        return r.items
    }

    /// Puts a title on (or takes it off) the profile's list; not here yet, the server tells them when it arrives.
    func setWanted(_ item: ChartItem, on: Bool) async throws {
        let path = "/wanted/\(item.mediaType)/\(item.tmdbId)"
        if on {
            struct B: Encodable { let title: String; let year: Int?; let poster: String? }
            try await send("PUT", path, body: try JSONEncoder().encode(B(title: item.title, year: item.year, poster: item.poster)))
        } else {
            try await send("DELETE", path)
        }
    }

    /// The YouTube key of the best trailer TMDB has for it.
    func chartTrailer(_ item: ChartItem) async throws -> String {
        let t: TrailerKey = try await get("/charts/trailer/\(item.mediaType)/\(item.tmdbId)")
        return t.key
    }

    /// The YouTube key of a trailer for a movie or show in the library (TMDB's, else one found on YouTube).
    func titleTrailer(id: String) async throws -> String {
        let t: TrailerKey = try await get("/titles/\(id)/trailer")
        return t.key
    }

    /// Collections worth browsing (or found by name); `all` adds franchises with one film here.
    func collections(query: String?, byName: Bool = false, all: Bool = false) async throws -> [CollectionSummary] {
        try await get("/collections", query: ["q": query, "sort": byName ? "name" : nil, "all": all ? "1" : nil])
    }
}
