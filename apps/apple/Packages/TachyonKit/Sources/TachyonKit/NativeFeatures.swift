import Foundation

// MARK: - Chapters and loudness (PlaySession.chapters / PlaySession.loudness)

public struct Chapter: Decodable, Hashable, Sendable {
    public let startMs: Int
    public let endMs: Int?
    public let title: String?

    public init(startMs: Int, endMs: Int? = nil, title: String? = nil) {
        self.startMs = startMs
        self.endMs = endMs
        self.title = title
    }
}

public struct Loudness: Decodable, Hashable, Sendable {
    public let integratedLufs: Double
    public let truePeakDb: Double
    public let gainDb: Double

    public init(integratedLufs: Double, truePeakDb: Double, gainDb: Double) {
        self.integratedLufs = integratedLufs
        self.truePeakDb = truePeakDb
        self.gainDb = gainDb
    }
}

/// Same rules as web/src/lib/chapters.ts.
public enum ChapterLogic {
    /// Index of the chapter playing at `ms`, or nil.
    public static func index(at ms: Int, in chapters: [Chapter]) -> Int? {
        for i in chapters.indices.reversed() where chapters[i].startMs <= ms { return i }
        return nil
    }

    /// A chapter's name, numbered when it has none.
    public static func name(_ c: Chapter, index i: Int) -> String {
        let t = (c.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        return t.isEmpty ? "Chapter \(i + 1)" : t
    }

    /// Name of the chapter at `ms` for the scrub tooltip, or nil without chapters.
    public static func label(at ms: Int, in chapters: [Chapter]) -> String? {
        guard let i = index(at: ms, in: chapters) else { return nil }
        return name(chapters[i], index: i)
    }

    /// Tick positions (0...1 of the duration) for chapter starts, skipping the first at 0.
    public static func ticks(_ chapters: [Chapter], durationMs: Int) -> [Double] {
        guard !chapters.isEmpty, durationMs > 0 else { return [] }
        return chapters.map { Double($0.startMs) / Double(durationMs) }.filter { $0 > 0.005 && $0 < 0.995 }
    }
}

/// The volume factor (0...1) that levels a title: loud titles are turned down, quiet ones are left alone.
public enum LoudnessLogic {
    public static func factor(_ l: Loudness?, enabled: Bool) -> Float {
        guard enabled, let l, l.gainDb < 0 else { return 1 }
        return Float(min(1, max(0.05, pow(10, l.gainDb / 20))))
    }
}

// MARK: - Subtitle search

public struct SubtitleHit: Decodable, Hashable, Identifiable, Sendable {
    public let osFileId: Int
    public let language: String
    public let release: String
    public let downloads: Int
    public let hearingImpaired: Bool
    public let machineTranslated: Bool
    public let aiTranslated: Bool
    public let trusted: Bool
    public let fps: Double?
    /// "OpenSubtitles", "SubDL", "Gestdown" or "SubSource"; nil from older servers.
    public let provider: String?

    public var id: Int { osFileId }

    public init(osFileId: Int, language: String = "", release: String = "", downloads: Int = 0, hearingImpaired: Bool = false,
                machineTranslated: Bool = false, aiTranslated: Bool = false, trusted: Bool = false, fps: Double? = nil, provider: String? = nil) {
        self.osFileId = osFileId
        self.language = language
        self.release = release
        self.downloads = downloads
        self.hearingImpaired = hearingImpaired
        self.machineTranslated = machineTranslated
        self.aiTranslated = aiTranslated
        self.trusted = trusted
        self.fps = fps
        self.provider = provider
    }

    private enum Keys: String, CodingKey {
        case osFileId, language, release, downloads, hearingImpaired, machineTranslated, aiTranslated, trusted, fps, provider
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        osFileId = try c.decode(Int.self, forKey: .osFileId)
        language = try c.decodeIfPresent(String.self, forKey: .language) ?? ""
        release = try c.decodeIfPresent(String.self, forKey: .release) ?? ""
        downloads = try c.decodeIfPresent(Int.self, forKey: .downloads) ?? 0
        hearingImpaired = try c.decodeIfPresent(Bool.self, forKey: .hearingImpaired) ?? false
        machineTranslated = try c.decodeIfPresent(Bool.self, forKey: .machineTranslated) ?? false
        aiTranslated = try c.decodeIfPresent(Bool.self, forKey: .aiTranslated) ?? false
        trusted = try c.decodeIfPresent(Bool.self, forKey: .trusted) ?? false
        fps = try c.decodeIfPresent(Double.self, forKey: .fps)
        provider = try c.decodeIfPresent(String.self, forKey: .provider)
    }
}

public struct SubtitleSearchResponse: Decodable, Sendable {
    public let items: [SubtitleHit]
}

public struct SubtitlesStatus: Decodable, Sendable {
    public let enabled: Bool
}

public struct SubtitlePreferences: Decodable, Sendable {
    public let subtitleLanguage: String?
    /// Subtitles on for everything in `subtitleLanguage`, fetched from a subtitle provider when missing.
    public let autoSubtitles: Bool?
    /// Grown-ups only: children's titles in the history don't count and none are suggested.
    public let noKids: Bool?

    public init(subtitleLanguage: String?, autoSubtitles: Bool?, noKids: Bool? = nil) {
        self.subtitleLanguage = subtitleLanguage
        self.autoSubtitles = autoSubtitles
        self.noKids = noKids
    }
}

/// `POST /titles/{id}/subtitles/download` result.
public struct SubtitleDownload: Decodable, Sendable {
    public let remaining: Int?

    private enum Keys: String, CodingKey { case remaining }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        remaining = try? c.decodeIfPresent(Int.self, forKey: .remaining)
    }
}

/// Same rules as web/src/lib/subtitles.ts.
public enum SubtitleLogic {
    public static let languages: [(code: String, name: String)] = [
        ("en", "English"), ("es", "Spanish"), ("fr", "French"), ("de", "German"), ("it", "Italian"), ("pt", "Portuguese"),
        ("nl", "Dutch"), ("sv", "Swedish"), ("ru", "Russian"), ("ja", "Japanese"), ("ko", "Korean"), ("zh", "Chinese"),
    ]

    /// The language to search first: the profile's preferred subtitle language, else the device language, else English.
    public static func defaultLanguage(preferred: String?, device: String?) -> String {
        let p = (preferred ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if !p.isEmpty { return p }
        var d = (device ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if let cut = d.firstIndex(where: { $0 == "-" || $0 == "_" }) { d = String(d[d.startIndex..<cut]) }
        return (2...3).contains(d.count) ? d : "en"
    }

    /// The language list with `code` first when it is not one of the usual ones.
    public static func options(including code: String) -> [(code: String, name: String)] {
        if languages.contains(where: { $0.code == code }) { return languages }
        var out: [(code: String, name: String)] = [(code: code, name: code.uppercased())]
        out.append(contentsOf: languages)
        return out
    }

    public static func languageName(_ code: String) -> String {
        languages.first(where: { $0.code == code })?.name ?? code.uppercased()
    }

    /// Badges for a result, trusted first; machine and AI translations are flagged.
    public static func badges(_ h: SubtitleHit) -> [String] {
        var out: [String] = []
        if h.trusted { out.append("Trusted uploader") }
        if h.hearingImpaired { out.append("Hearing impaired") }
        if h.machineTranslated { out.append("Machine translated") }
        if h.aiTranslated { out.append("AI translated") }
        return out
    }

    public static func title(_ h: SubtitleHit) -> String {
        let t = h.release.trimmingCharacters(in: .whitespacesAndNewlines)
        return t.isEmpty ? "Unnamed release" : t
    }

    /// Where it came from, then `1 download`, `12,400 downloads` (left out when the provider
    /// gives no count), then the frame rate when the uploader gave one.
    public static func meta(_ h: SubtitleHit) -> String {
        let digits = String(h.downloads)
        var grouped = ""
        for (i, ch) in digits.reversed().enumerated() {
            if i > 0, i % 3 == 0 { grouped.append(",") }
            grouped.append(ch)
        }
        var parts: [String] = []
        if let provider = h.provider { parts.append(provider) }
        if h.provider == nil || h.downloads > 0 {
            parts.append("\(String(grouped.reversed())) download\(h.downloads == 1 ? "" : "s")")
        }
        if let fps = h.fps, fps > 0 {
            var s = String(format: "%.3f", fps)
            while s.hasSuffix("0") { s.removeLast() }
            if s.hasSuffix(".") { s.removeLast() }
            parts.append("\(s) fps")
        }
        return parts.joined(separator: " \u{00B7} ")
    }

    /// OpenSubtitles tracks the server adds to a session: index from 2000, title `OS <release>`.
    public static func isOpenSubtitlesTrack(_ t: SubtitleTrack) -> Bool {
        (t.index ?? 0) >= 2000 && (t.title ?? "").hasPrefix("OS ")
    }

    /// The track a download added: an OpenSubtitles track not in the session before (the newest, if several).
    public static func pickDownloaded(before: [Int], after: [SubtitleTrack]) -> SubtitleTrack? {
        let known = Set(before)
        return after.last(where: { isOpenSubtitlesTrack($0) && !known.contains($0.index ?? -1) })
    }

    /// Text for a failed search or download. A 503 is the day's download quota running out.
    public static func errorMessage(_ error: Error) -> String {
        if let e = error as? ApiError {
            if e.status == 503 { return e.message.isEmpty ? "The daily subtitle download limit is used up. Try again tomorrow." : e.message }
            if e.status == 404 { return "Subtitle search is not set up on this server." }
        }
        return error.localizedDescription
    }
}

// MARK: - Requests (Seerr)

public struct RequestsStatus: Decodable, Hashable, Sendable {
    public let enabled: Bool
    public let canRequest: Bool
    /// Music can be requested (Tachyon's own requests are set up).
    public let music: Bool
    /// Audiobooks and e-books can be requested.
    public let books: Bool

    public init(enabled: Bool, canRequest: Bool, music: Bool = false, books: Bool = false) {
        self.enabled = enabled
        self.canRequest = canRequest
        self.music = music
        self.books = books
    }

    private enum Keys: String, CodingKey { case enabled, canRequest, music, books }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
        canRequest = try c.decodeIfPresent(Bool.self, forKey: .canRequest) ?? false
        music = try c.decodeIfPresent(Bool.self, forKey: .music) ?? false
        books = try c.decodeIfPresent(Bool.self, forKey: .books) ?? false
    }

    public static let disabled = RequestsStatus(enabled: false, canRequest: false)
}

public struct RequestHit: Decodable, Hashable, Identifiable, Sendable {
    /// "movie" or "tv".
    public let mediaType: String
    public let tmdbId: Int
    public let title: String
    public let year: Int?
    public let overview: String?
    public let poster: String?
    /// Seerr's view: none, pending, processing, partial, available.
    public let status: String
    /// Set when this library already has the title.
    public let titleId: String?

    public var id: String { "\(mediaType)-\(tmdbId)" }

    public init(mediaType: String, tmdbId: Int, title: String, year: Int? = nil, overview: String? = nil, poster: String? = nil, status: String = "none", titleId: String? = nil) {
        self.mediaType = mediaType
        self.tmdbId = tmdbId
        self.title = title
        self.year = year
        self.overview = overview
        self.poster = poster
        self.status = status
        self.titleId = titleId
    }

    private enum Keys: String, CodingKey { case mediaType, tmdbId, title, year, overview, poster, status, titleId }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        mediaType = try c.decodeIfPresent(String.self, forKey: .mediaType) ?? "movie"
        tmdbId = try c.decode(Int.self, forKey: .tmdbId)
        title = try c.decode(String.self, forKey: .title)
        year = try c.decodeIfPresent(Int.self, forKey: .year)
        overview = try c.decodeIfPresent(String.self, forKey: .overview)
        poster = try c.decodeIfPresent(String.self, forKey: .poster)
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? "none"
        titleId = try c.decodeIfPresent(String.self, forKey: .titleId)
    }
}

public struct RequestSearchResponse: Decodable, Sendable {
    public let items: [RequestHit]
}

public struct MediaRequest: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let user: String
    public let mediaType: String
    public let tmdbId: Int
    public let title: String
    public let year: Int?
    public let poster: String?
    public let seasons: [Int]?
    /// pending, approved, declined, failed, available.
    public let status: String
    public let createdAt: String
    public let titleId: String?
    /// Where its download is (older servers send none).
    public let progress: RequestProgress?

    private enum Keys: String, CodingKey { case id, user, mediaType, tmdbId, title, year, poster, seasons, status, createdAt, titleId, progress }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        user = try c.decodeIfPresent(String.self, forKey: .user) ?? ""
        mediaType = try c.decodeIfPresent(String.self, forKey: .mediaType) ?? "movie"
        tmdbId = try c.decodeIfPresent(Int.self, forKey: .tmdbId) ?? 0
        title = try c.decode(String.self, forKey: .title)
        year = try c.decodeIfPresent(Int.self, forKey: .year)
        poster = try c.decodeIfPresent(String.self, forKey: .poster)
        seasons = try c.decodeIfPresent([Int].self, forKey: .seasons)
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? "pending"
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
        titleId = try c.decodeIfPresent(String.self, forKey: .titleId)
        progress = try? c.decodeIfPresent(RequestProgress.self, forKey: .progress)
    }
}

/// How far a request's download is: the server's `progress` on films and shows, music and books.
/// Every field but `state` and `label` may be missing (no SchroDrive progress feed, older server).
public struct RequestProgress: Decodable, Hashable, Sendable {
    /// waiting, searching, failed, sent, queued, downloading, copying, available.
    public let state: String
    /// Ready to show: "Queued at Real-Debrid", "Downloading", "Ready at Real-Debrid, adding it to the library".
    public let label: String
    /// 0 to 100.
    public let percent: Double?
    public let speedBps: Double?
    public let etaSecs: Double?
    /// A series: episodes the request covers that the library has.
    public let episodesDone: Int?
    public let episodesTotal: Int?

    private enum Keys: String, CodingKey { case state, label, percent, speedBps, etaSecs, episodes }
    private enum EpisodeKeys: String, CodingKey { case done, total }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "sent"
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        percent = try c.decodeIfPresent(Double.self, forKey: .percent)
        speedBps = try c.decodeIfPresent(Double.self, forKey: .speedBps)
        etaSecs = try c.decodeIfPresent(Double.self, forKey: .etaSecs)
        if let e = try? c.nestedContainer(keyedBy: EpisodeKeys.self, forKey: .episodes) {
            episodesDone = try e.decodeIfPresent(Int.self, forKey: .done)
            episodesTotal = try e.decodeIfPresent(Int.self, forKey: .total)
        } else {
            episodesDone = nil
            episodesTotal = nil
        }
    }

    public init(state: String, label: String, percent: Double? = nil, speedBps: Double? = nil, etaSecs: Double? = nil, episodesDone: Int? = nil, episodesTotal: Int? = nil) {
        self.state = state
        self.label = label
        self.percent = percent
        self.speedBps = speedBps
        self.etaSecs = etaSecs
        self.episodesDone = episodesDone
        self.episodesTotal = episodesTotal
    }
}

public enum RequestProgressLogic {
    /// States that are on their way to the drive: a list showing one keeps refreshing.
    public static func isMoving(_ p: RequestProgress?) -> Bool {
        guard let p else { return false }
        return ["sent", "queued", "downloading", "copying"].contains(p.state)
    }

    /// "2 min left", "1 h 15 min left".
    public static func eta(_ secs: Double) -> String {
        if secs < 60 { return "under a minute left" }
        let min = Int((secs / 60).rounded())
        if min < 60 { return "\(min) min left" }
        return min % 60 == 0 ? "\(min / 60) h left" : "\(min / 60) h \(min % 60) min left"
    }

    public static func speed(_ bps: Double) -> String {
        let mb = bps / 1_000_000
        if mb >= 1 { return String(format: mb >= 10 ? "%.0f MB/s" : "%.1f MB/s", mb) }
        return "\(max(1, Int((bps / 1000).rounded()))) KB/s"
    }

    /// "Downloading \u{00B7} 40% \u{00B7} 20 MB/s \u{00B7} 2 min left".
    public static func line(_ p: RequestProgress) -> String {
        var bits = [p.label]
        if p.state == "downloading" || p.state == "queued" {
            if p.state == "downloading", let pc = p.percent { bits.append("\(Int(pc.rounded()))%") }
            if let s = p.speedBps, s > 0 { bits.append(speed(s)) }
            if let e = p.etaSecs { bits.append(eta(e)) }
        }
        return bits.joined(separator: " \u{00B7} ")
    }

    /// "3 of 10 episodes in", for a series whose total is known.
    public static func episodes(_ p: RequestProgress) -> String? {
        guard let d = p.episodesDone, let t = p.episodesTotal, t > 0 else { return nil }
        return "\(d) of \(t) episodes in"
    }

    /// 0...1 for a bar, or nil when no percentage is known.
    public static func fraction(_ p: RequestProgress) -> Double? {
        p.percent.map { min(1, max(0, $0 / 100)) }
    }
}

public struct MediaRequestsResponse: Decodable, Sendable {
    public let items: [MediaRequest]
}

public struct CreatedRequest: Decodable, Sendable {
    public let id: String
    public let title: String
    public let status: String
}

public enum RequestLogic {
    /// Labels for Seerr's status (search hits) and the request status (your requests).
    public static func statusLabel(_ status: String) -> String {
        switch status {
        case "none": return "Not requested"
        case "pending": return "Requested"
        case "processing": return "Downloading"
        case "partial": return "Partly available"
        case "available": return "Available"
        case "approved": return "Approved"
        case "declined": return "Declined"
        case "failed": return "Failed"
        default: return status.prefix(1).uppercased() + String(status.dropFirst())
        }
    }

    public static func kindLabel(_ mediaType: String) -> String { mediaType == "tv" ? "Series" : "Film" }

    /// `2019 · Series`
    public static func meta(year: Int?, mediaType: String) -> String {
        ((year.map { [String($0)] } ?? []) + [kindLabel(mediaType)]).joined(separator: " \u{00B7} ")
    }

    /// Whether a search hit can still be requested by this profile.
    public static func canRequest(_ h: RequestHit, allowed: Bool) -> Bool {
        allowed && h.titleId == nil && h.status == "none"
    }

    public static func requestLabel(_ h: RequestHit) -> String { h.mediaType == "tv" ? "Request all seasons" : "Request" }

    /// The Requests section exists only when the server says it is on.
    public static func visible(_ s: RequestsStatus?) -> Bool { s?.enabled == true }
}

// MARK: - Missing and upcoming seasons (`GET /titles/{id}/missing`)

public struct MissingReport: Decodable, Sendable {
    public struct Season: Decodable, Sendable, Identifiable {
        public let number: Int
        public let name: String?
        /// Aired episodes.
        public let episodeCount: Int
        public let haveCount: Int
        public let wholeSeasonMissing: Bool
        /// The aired episodes the library doesn't have (all of them, for a show it doesn't have at all).
        public let missing: [MissingEpisode]?
        public var id: Int { number }
    }

    /// An aired episode the library has no file for.
    public struct MissingEpisode: Decodable, Sendable, Identifiable {
        public let episode: Int
        public let name: String?
        public let airDate: String?
        /// An absolute image URL.
        public let still: String?
        public var id: Int { episode }
    }

    /// A season with nothing out yet: listed by TMDB (`announced`), or the next one of a show still running.
    public struct Upcoming: Decodable, Sendable, Identifiable {
        public let number: Int
        public let name: String?
        public let airDate: String?
        public let announced: Bool
        public var id: Int { number }
    }

    public struct Requested: Decodable, Sendable {
        public let all: Bool
        public let seasons: [Int]
        /// Single episodes asked for (empty on a server that doesn't list them).
        public let episodes: [EpisodeRef]

        private enum Keys: String, CodingKey { case all, seasons, episodes }

        public init(all: Bool, seasons: [Int], episodes: [EpisodeRef] = []) {
            self.all = all
            self.seasons = seasons
            self.episodes = episodes
        }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: Keys.self)
            all = try c.decodeIfPresent(Bool.self, forKey: .all) ?? false
            seasons = try c.decodeIfPresent([Int].self, forKey: .seasons) ?? []
            episodes = ((try? c.decodeIfPresent([EpisodeRef].self, forKey: .episodes)) ?? nil) ?? []
        }
    }

    public let tmdbId: Int
    public let seasons: [Season]
    public let upcomingSeasons: [Upcoming]
    public let requested: Requested

    private enum Keys: String, CodingKey { case tmdbId, seasons, upcomingSeasons, requested }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        tmdbId = try c.decode(Int.self, forKey: .tmdbId)
        seasons = try c.decodeIfPresent([Season].self, forKey: .seasons) ?? []
        upcomingSeasons = try c.decodeIfPresent([Upcoming].self, forKey: .upcomingSeasons) ?? []
        requested = try c.decodeIfPresent(Requested.self, forKey: .requested) ?? Requested(all: false, seasons: [])
    }

    public func isRequested(_ season: Int) -> Bool { requested.all || requested.seasons.contains(season) }

    /// An episode is covered by a request for the whole show, its season, or itself.
    public func isRequested(season: Int, episode: Int) -> Bool {
        isRequested(season) || requested.episodes.contains(EpisodeRef(season: season, episode: episode))
    }

    /// The aired episodes listed for a season.
    public func episodes(ofSeason number: Int) -> [MissingEpisode] {
        seasons.first { $0.number == number }?.missing ?? []
    }
}

public extension TachyonClient {
    func missing(titleId: String) async throws -> MissingReport {
        try await get("/titles/\(Self.segment(titleId))/missing")
    }
}

// MARK: - Sign-in backdrop (`GET /auth/backdrop`, public)

public extension TachyonClient {
    /// Posters from the server's library for the sign-in screens; empty when the server has none,
    /// is older, or has the backdrop switched off.
    func backdropPosters(width: Int = 360) async -> [URL] {
        struct Answer: Decodable { let posters: [String] }
        guard let a: Answer = try? await get("/auth/backdrop") else { return [] }
        return a.posters.compactMap { mediaURL("\($0)?w=\(width)") }
    }
}
