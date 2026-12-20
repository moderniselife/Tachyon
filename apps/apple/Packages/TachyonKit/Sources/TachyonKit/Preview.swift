import Foundation

// A full page for something the library doesn't have (`GET /tmdb/{movie|tv}/{id}`): what TMDB
// knows about it, shaped like a library title's detail. Also the "facts" block (`TitleFacts`) that
// the library's own title detail carries.

/// Status, networks, studios, languages and countries, IMDb and TMDB ids. Everything is optional
/// or empty when unknown (and the whole block is missing on an older server).
public struct TitleFacts: Decodable, Hashable, Sendable {
    public let tagline: String?
    public let status: String?
    public let networks: [String]
    public let studios: [String]
    /// ISO code, e.g. `en`.
    public let originalLanguage: String?
    public let spokenLanguages: [String]
    /// ISO region codes, e.g. `US`.
    public let countries: [String]
    public let imdbId: String?
    public let tmdbId: Int?

    private enum Keys: String, CodingKey {
        case tagline, status, networks, studios, originalLanguage, spokenLanguages, countries, imdbId, tmdbId
    }

    public init(tagline: String? = nil, status: String? = nil, networks: [String] = [], studios: [String] = [],
                originalLanguage: String? = nil, spokenLanguages: [String] = [], countries: [String] = [],
                imdbId: String? = nil, tmdbId: Int? = nil) {
        self.tagline = tagline
        self.status = status
        self.networks = networks
        self.studios = studios
        self.originalLanguage = originalLanguage
        self.spokenLanguages = spokenLanguages
        self.countries = countries
        self.imdbId = imdbId
        self.tmdbId = tmdbId
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        tagline = Self.text(try? c.decodeIfPresent(String.self, forKey: .tagline))
        status = Self.text(try? c.decodeIfPresent(String.self, forKey: .status))
        networks = ((try? c.decodeIfPresent([String].self, forKey: .networks)) ?? nil) ?? []
        studios = ((try? c.decodeIfPresent([String].self, forKey: .studios)) ?? nil) ?? []
        originalLanguage = Self.text(try? c.decodeIfPresent(String.self, forKey: .originalLanguage))
        spokenLanguages = ((try? c.decodeIfPresent([String].self, forKey: .spokenLanguages)) ?? nil) ?? []
        countries = ((try? c.decodeIfPresent([String].self, forKey: .countries)) ?? nil) ?? []
        imdbId = Self.text(try? c.decodeIfPresent(String.self, forKey: .imdbId))
        tmdbId = ((try? c.decodeIfPresent(Int.self, forKey: .tmdbId)) ?? nil)
    }

    /// An empty string counts as nothing.
    private static func text(_ s: String?) -> String? {
        guard let v = s, !v.isEmpty else { return nil }
        return v
    }

    /// One line in the About block.
    public struct Row: Hashable, Sendable, Identifiable {
        public let label: String
        public let value: String
        public var id: String { label }
    }

    /// The About block: only what is known, in words ("English", "United States").
    public func aboutRows(locale: Locale = .current) -> [Row] {
        var rows: [Row] = []
        if let s = status { rows.append(Row(label: "Status", value: s)) }
        if !networks.isEmpty { rows.append(Row(label: networks.count == 1 ? "Network" : "Networks", value: networks.joined(separator: ", "))) }
        if !studios.isEmpty { rows.append(Row(label: studios.count == 1 ? "Studio" : "Studios", value: studios.joined(separator: ", "))) }
        if let l = originalLanguage { rows.append(Row(label: "Original language", value: Self.languageName(l, locale: locale))) }
        let spoken = spokenLanguages.filter { $0 != originalLanguage }
        if !spoken.isEmpty {
            rows.append(Row(label: spoken.count == 1 ? "Language" : "Languages",
                            value: spoken.map { Self.languageName($0, locale: locale) }.joined(separator: ", ")))
        }
        if !countries.isEmpty {
            rows.append(Row(label: countries.count == 1 ? "Country" : "Countries",
                            value: countries.map { Self.countryName($0, locale: locale) }.joined(separator: ", ")))
        }
        if let i = imdbId { rows.append(Row(label: "IMDb", value: i)) }
        return rows
    }

    /// "English" from `en`; the code itself, upper-cased, when the system doesn't know it.
    public static func languageName(_ code: String, locale: Locale = .current) -> String {
        locale.localizedString(forLanguageCode: code) ?? code.uppercased()
    }

    /// "United States" from `US`; the code itself when the system doesn't know it.
    public static func countryName(_ code: String, locale: Locale = .current) -> String {
        locale.localizedString(forRegionCode: code) ?? code.uppercased()
    }
}

public struct TmdbPerson: Decodable, Hashable, Sendable, Identifiable {
    public let name: String
    public let photo: String?
    public let character: String?
    public let job: String?

    public var id: String { "\(name)|\(character ?? job ?? "")" }

    /// What goes under the name: the role played, or the job.
    public var subtitle: String? {
        if let c = character, !c.isEmpty { return c }
        if let j = job, !j.isEmpty { return j }
        return nil
    }
}

public struct TmdbTrailer: Decodable, Hashable, Sendable {
    /// YouTube video id.
    public let key: String
    public let name: String?
    public let type: String?
}

public struct TmdbSeason: Decodable, Hashable, Sendable, Identifiable {
    public let number: Int
    public let name: String?
    public let overview: String?
    public let airDate: String?
    public let episodeCount: Int?
    public let poster: String?

    public var id: Int { number }

    public var title: String {
        if let n = name, !n.isEmpty { return n }
        return "Season \(number)"
    }
}

public struct TmdbMore: Decodable, Hashable, Sendable, Identifiable {
    public let mediaType: String
    public let tmdbId: Int
    public let title: String
    public let year: Int?
    public let poster: String?
    /// Set when the library has it (and this account can open it).
    public let titleId: String?

    public var id: String { "\(mediaType)-\(tmdbId)" }
}

/// `GET /tmdb/{movie|tv}/{id}`. Every key but the ids may be missing.
public struct TmdbTitle: Decodable, Hashable, Sendable {
    /// `movie` or `tv`.
    public let mediaType: String
    public let tmdbId: Int
    /// Set when the library does have it and this account can open it: use the normal title page.
    public let titleId: String?
    public let title: String
    public let originalTitle: String?
    public let year: Int?
    public let overview: String?
    public let genres: [String]
    public let runtimeMs: Int?
    public let firstAired: String?
    public let lastAired: String?
    public let seasonCount: Int?
    public let episodeCount: Int?
    /// TMDB's score, 0 to 10.
    public let rating: Double?
    /// `{COUNTRY: rating}`, e.g. `{"US": "PG-13"}`.
    public let certifications: [String: String]
    public let keywords: [String]
    public let poster: String?
    public let backdrop: String?
    public let logo: String?
    public let cast: [TmdbPerson]
    public let crew: [TmdbPerson]
    public let trailers: [TmdbTrailer]
    public let facts: TitleFacts
    public let seasons: [TmdbSeason]
    public let moreLikeThis: [TmdbMore]

    private enum Keys: String, CodingKey {
        case mediaType, tmdbId, titleId, title, originalTitle, year, overview, genres, runtimeMs, firstAired, lastAired
        case seasonCount, episodeCount, rating, certifications, keywords, poster, backdrop, logo, cast, crew
        case trailers, facts, seasons, moreLikeThis
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        mediaType = try c.decodeIfPresent(String.self, forKey: .mediaType) ?? "movie"
        tmdbId = try c.decode(Int.self, forKey: .tmdbId)
        titleId = try c.decodeIfPresent(String.self, forKey: .titleId)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        originalTitle = try c.decodeIfPresent(String.self, forKey: .originalTitle)
        year = try c.decodeIfPresent(Int.self, forKey: .year)
        overview = try c.decodeIfPresent(String.self, forKey: .overview)
        genres = try c.decodeIfPresent([String].self, forKey: .genres) ?? []
        runtimeMs = try c.decodeIfPresent(Int.self, forKey: .runtimeMs)
        firstAired = try c.decodeIfPresent(String.self, forKey: .firstAired)
        lastAired = try c.decodeIfPresent(String.self, forKey: .lastAired)
        seasonCount = try c.decodeIfPresent(Int.self, forKey: .seasonCount)
        episodeCount = try c.decodeIfPresent(Int.self, forKey: .episodeCount)
        rating = try c.decodeIfPresent(Double.self, forKey: .rating)
        certifications = ((try? c.decodeIfPresent([String: String].self, forKey: .certifications)) ?? nil) ?? [:]
        keywords = try c.decodeIfPresent([String].self, forKey: .keywords) ?? []
        poster = try c.decodeIfPresent(String.self, forKey: .poster)
        backdrop = try c.decodeIfPresent(String.self, forKey: .backdrop)
        logo = try c.decodeIfPresent(String.self, forKey: .logo)
        cast = try c.decodeIfPresent([TmdbPerson].self, forKey: .cast) ?? []
        crew = try c.decodeIfPresent([TmdbPerson].self, forKey: .crew) ?? []
        trailers = try c.decodeIfPresent([TmdbTrailer].self, forKey: .trailers) ?? []
        facts = (try? c.decodeIfPresent(TitleFacts.self, forKey: .facts)) ?? TitleFacts(tmdbId: tmdbId)
        seasons = try c.decodeIfPresent([TmdbSeason].self, forKey: .seasons) ?? []
        moreLikeThis = try c.decodeIfPresent([TmdbMore].self, forKey: .moreLikeThis) ?? []
    }

    public var isShow: Bool { mediaType == "tv" }

    /// The rating for this person's country when there is one, else the US one, else any.
    public func certification(region: String?) -> String? {
        Certification.pick(certifications, region: region)
    }

    /// "2021 · 15 · 2h 11m · ★ 8.1" (a show: the years it ran instead of the run time).
    public func metaLine(region: String?) -> String {
        var parts: [String] = []
        if isShow {
            if let a = Format.year(of: firstAired) ?? year {
                if let b = Format.year(of: lastAired), b != a { parts.append("\(a)\u{2013}\(b)") } else { parts.append(String(a)) }
            }
        } else if let y = year {
            parts.append(String(y))
        }
        if let cert = certification(region: region) { parts.append(cert) }
        if let r = runtimeMs, r > 0 { parts.append(Format.duration(ms: r)) }
        if isShow, let n = seasonCount, n > 0 { parts.append(n == 1 ? "1 season" : "\(n) seasons") }
        if let r = rating, r > 0 { parts.append(String(format: "\u{2605} %.1f", r)) }
        return parts.joined(separator: " \u{00B7} ")
    }

    /// The best trailer's YouTube key: an official trailer before a teaser or clip.
    public var trailerKey: String? {
        (trailers.first { $0.type == "Trailer" } ?? trailers.first)?.key
    }

    /// As a chart item, for what the list and trailer calls take.
    public func chartItem(requested: String? = nil, wanted: Bool? = nil) -> ChartItem {
        ChartItem(rank: 0, mediaType: mediaType, tmdbId: tmdbId, title: title, year: year, overview: overview,
                  poster: poster, backdrop: backdrop, titleId: titleId, requested: requested, wanted: wanted)
    }
}

/// One episode of a show, as a request names it.
public struct EpisodeRef: Codable, Hashable, Sendable {
    public let season: Int
    public let episode: Int

    public init(season: Int, episode: Int) {
        self.season = season
        self.episode = episode
    }
}

/// Who has asked for a title (`GET /requests/for/{media}/{id}`): just whether it was this person.
struct TitleRequestsResponse: Decodable {
    struct Item: Decodable {
        let mine: Bool
        let status: String?
        let seasons: [Int]?
        let episodes: [EpisodeRef]?
    }
    let items: [Item]
}

public enum TmdbRequests {
    /// `mine`, `others` or nil from the answers of `requestsFor`.
    public static func requested(mine: [Bool]) -> String? {
        if mine.isEmpty { return nil }
        return mine.contains(true) ? "mine" : "others"
    }
}

public extension TmdbRequests {
    /// A request's status in words: the same on every screen that shows one.
    static func statusLabel(_ status: String) -> String {
        switch status {
        case "pending": return "Waiting for approval"
        case "approved": return "Approved"
        case "searching": return "Searching"
        case "sent", "processing": return "Downloading"
        case "partial": return "Partly available"
        case "available": return "Ready to watch"
        case "declined": return "Declined"
        case "failed": return "Not found yet"
        default: return status.prefix(1).uppercased() + status.dropFirst()
        }
    }
}

public extension TachyonClient {
    /// What TMDB knows about a movie or show, for a page about something the library doesn't have.
    func tmdbTitle(mediaType: String, tmdbId: Int) async throws -> TmdbTitle {
        try await get("/tmdb/\(Self.segment(mediaType))/\(tmdbId)")
    }

    /// A show's seasons and their aired episodes by TMDB id, with what is already requested
    /// (the same shape as `missing(titleId:)`).
    func showSeasons(tmdbId: Int) async throws -> MissingReport {
        try await get("/requests/shows/\(tmdbId)/seasons")
    }

    /// `mine`, `others` or nil: whether anyone has asked for this title.
    func requestedBy(mediaType: String, tmdbId: Int) async throws -> String? {
        let r: TitleRequestsResponse = try await get("/requests/for/\(Self.segment(mediaType))/\(tmdbId)")
        return TmdbRequests.requested(mine: r.items.map(\.mine))
    }

    /// The real status of the open request for the whole film or show (yours first), or nil.
    func requestStatus(mediaType: String, tmdbId: Int) async throws -> String? {
        let r: TitleRequestsResponse = try await get("/requests/for/\(Self.segment(mediaType))/\(tmdbId)")
        let whole = r.items.filter { $0.status != "declined" && $0.seasons == nil && ($0.episodes ?? []).isEmpty }
        return (whole.first(where: \.mine) ?? whole.first)?.status
    }
}

/// Which age rating to show out of the per-country list: this country's, else the US one, else any.
public enum Certification {
    public static func pick(_ certifications: [String: String], region: String?) -> String? {
        for key in [region?.uppercased(), "US"] {
            if let k = key, let v = certifications[k], !v.isEmpty { return v }
        }
        return certifications.sorted { $0.key < $1.key }.first { !$0.value.isEmpty }?.value
    }
}
