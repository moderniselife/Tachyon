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

    /// Rank first: Netflix lists each season on its own, so one show can be in a chart twice.
    public var id: String { "\(rank)-\(mediaType)-\(tmdbId)" }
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

    /// The YouTube key of the best trailer TMDB has for it.
    func chartTrailer(_ item: ChartItem) async throws -> String {
        let t: TrailerKey = try await get("/charts/trailer/\(item.mediaType)/\(item.tmdbId)")
        return t.key
    }

    /// Collections worth browsing (or found by name); `all` adds franchises with one film here.
    func collections(query: String?, byName: Bool = false, all: Bool = false) async throws -> [CollectionSummary] {
        try await get("/collections", query: ["q": query, "sort": byName ? "name" : nil, "all": all ? "1" : nil])
    }
}
