import Foundation

// MARK: - Dates

public enum ISODate {
    private static let plain: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f
    }()

    private static let fractional: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    public static func parse(_ s: String?) -> Date? {
        guard let s, !s.isEmpty else { return nil }
        return plain.date(from: s) ?? fractional.date(from: s)
    }

    public static func format(_ d: Date) -> String { plain.string(from: d) }
}

// MARK: - Models

public enum RecordingState: String, Decodable, Hashable, Sendable {
    case scheduled, conflict, recording, recorded, failed, cancelled
    case other

    public init(from decoder: Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = RecordingState(rawValue: raw) ?? .other
    }

    public var label: String {
        switch self {
        case .scheduled: return "Scheduled"
        case .conflict: return "Conflict"
        case .recording: return "Recording"
        case .recorded: return "Recorded"
        case .failed: return "Failed"
        case .cancelled: return "Cancelled"
        case .other: return ""
        }
    }
}

public struct Programme: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let channelId: String
    public let start: String
    public let stop: String
    public let title: String
    public let subtitle: String?
    public let description: String?
    public let episodeNum: String?
    public let categories: [String]
    public let icon: String?
    public let isNew: Bool
    public let isPremiere: Bool
    public let recordingId: String?
    public let recordingState: RecordingState?

    public var startDate: Date? { ISODate.parse(start) }
    public var stopDate: Date? { ISODate.parse(stop) }

    public func isOnAir(at now: Date) -> Bool {
        guard let s = startDate, let e = stopDate else { return false }
        return s <= now && now < e
    }

    /// 0...1 through the programme at `now`.
    public func fraction(at now: Date) -> Double {
        guard let s = startDate, let e = stopDate, e > s else { return 0 }
        return min(1, max(0, now.timeIntervalSince(s) / e.timeIntervalSince(s)))
    }

    public var isRecordingScheduled: Bool {
        guard let st = recordingState else { return false }
        return st == .scheduled || st == .recording || st == .recorded
    }
}

public struct Channel: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let tunerId: String
    public let tunerName: String
    public let number: String
    public let name: String
    public let logo: String?
    public let hd: Bool
    public let groupTitle: String?
    public let enabled: Bool
    public let favourite: Bool
    public let now: Programme?
    public let next: Programme?
    /// Where this feed is for ("Brazil"), when its playlist says.
    public let region: String?
    /// How reliably it starts, once it has been tried.
    public let health: ChannelHealth?
    /// The network it belongs to (Seven, Pluto TV, IPTV.org...), when the server sends one.
    public let network: ChannelNetwork?
    /// What its playlist group says it is ("News", "Kids").
    public let categories: [String]

    private enum Keys: String, CodingKey {
        case id, tunerId, tunerName, number, name, logo, hd, groupTitle, enabled, favourite, now, next, region, health, network, categories
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        tunerId = try c.decodeIfPresent(String.self, forKey: .tunerId) ?? ""
        tunerName = try c.decodeIfPresent(String.self, forKey: .tunerName) ?? ""
        number = try c.decodeIfPresent(String.self, forKey: .number) ?? ""
        name = try c.decode(String.self, forKey: .name)
        logo = try c.decodeIfPresent(String.self, forKey: .logo)
        hd = try c.decodeIfPresent(Bool.self, forKey: .hd) ?? false
        groupTitle = try c.decodeIfPresent(String.self, forKey: .groupTitle)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
        favourite = try c.decodeIfPresent(Bool.self, forKey: .favourite) ?? false
        now = try c.decodeIfPresent(Programme.self, forKey: .now)
        next = try c.decodeIfPresent(Programme.self, forKey: .next)
        region = try c.decodeIfPresent(String.self, forKey: .region)
        health = try? c.decodeIfPresent(ChannelHealth.self, forKey: .health)
        network = try? c.decodeIfPresent(ChannelNetwork.self, forKey: .network)
        categories = (try? c.decodeIfPresent([String].self, forKey: .categories)) ?? []
    }
}

/// The network a channel is on, as the channel carries it.
public struct ChannelNetwork: Decodable, Hashable, Sendable {
    public let id: String
    public let name: String
    /// "#rrggbb"; nil means the viewer's accent colour.
    public let colour: String?
}

/// How reliably a live channel starts: from people playing it and the server's own checks.
public struct ChannelHealth: Decodable, Hashable, Sendable {
    /// 0 (never starts) to 1 (always does).
    public let score: Double
    public let samples: Int
    /// "Works", "Usually works", "Often fails", "Not working".
    public let label: String

    public init(score: Double, samples: Int, label: String) {
        self.score = score
        self.samples = samples
        self.label = label
    }

    /// The hue for the dot: 0 red (10% or below), 1/6 amber, 1/3 green (above 90%).
    public var hue: Double {
        let t = min(max((score - 0.1) / 0.8, 0), 1)
        return t / 3
    }

    /// Where the dot sits on the red → green bar, 0 to 1 (10% and below at red, 90% and above at green).
    public var position: Double { min(max((score - 0.1) / 0.8, 0), 1) }

    /// "Usually works, 82% of starts".
    public var text: String { "\(label), \(Int((score * 100).rounded()))% of starts" }
}

public struct ChannelList: Decodable, Sendable {
    public let items: [Channel]
    /// How many match (a server can have 20,000): more pages when bigger than what came.
    /// Older servers send everything at once and no total.
    public let total: Int?
}

/// A network of channels: Seven, ABC, or a playlist (Pluto TV, IPTV.org).
public struct LiveNetwork: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let colour: String?
    public let channelCount: Int
    public let onNowCount: Int
    /// The logo of its lead channel (`logoChannelId`), when it has one.
    public let logo: String?
    public let logoChannelId: String?
    /// A shelf's worth of its channels with what is on now and next (when asked for with `preview`).
    public let preview: [Channel]
    /// Pictures of what is on now.
    public let thumbs: [String]

    private enum Keys: String, CodingKey {
        case id, name, colour, channelCount, onNowCount, logo, logoChannelId, preview, thumbs
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        colour = try c.decodeIfPresent(String.self, forKey: .colour)
        channelCount = try c.decodeIfPresent(Int.self, forKey: .channelCount) ?? 0
        onNowCount = try c.decodeIfPresent(Int.self, forKey: .onNowCount) ?? 0
        logo = try c.decodeIfPresent(String.self, forKey: .logo)
        logoChannelId = try c.decodeIfPresent(String.self, forKey: .logoChannelId)
        preview = (try? c.decodeIfPresent([Channel].self, forKey: .preview)) ?? []
        thumbs = (try? c.decodeIfPresent([String].self, forKey: .thumbs)) ?? []
    }

    public init(id: String, name: String, colour: String? = nil, channelCount: Int = 0, onNowCount: Int = 0, logo: String? = nil, logoChannelId: String? = nil, preview: [Channel] = [], thumbs: [String] = []) {
        self.id = id
        self.name = name
        self.colour = colour
        self.channelCount = channelCount
        self.onNowCount = onNowCount
        self.logo = logo
        self.logoChannelId = logoChannelId
        self.preview = preview
        self.thumbs = thumbs
    }

    /// "5 channels · 4 on now"
    public var countsLabel: String {
        "\(channelCount.formatted()) \(channelCount == 1 ? "channel" : "channels") \u{00B7} \(onNowCount.formatted()) on now"
    }
}

public struct LiveNetworkList: Decodable, Sendable {
    public let items: [LiveNetwork]
}

/// A category of a network's channels ("News") and how many carry it.
public struct ChannelCategory: Decodable, Hashable, Sendable {
    public let name: String
    public let count: Int
}

/// One network with a page of its channels (`GET /livetv/networks/{id}`).
public struct LiveNetworkPage: Decodable, Sendable {
    public let id: String?
    public let name: String?
    public let colour: String?
    public let logo: String?
    public let logoChannelId: String?
    public let channelCount: Int?
    public let onNowCount: Int?
    public let channels: [Channel]
    /// How many match (more pages when bigger than what came).
    public let total: Int?
    public let categories: [ChannelCategory]?

    private enum Keys: String, CodingKey {
        case id, name, colour, logo, logoChannelId, channelCount, onNowCount, channels, total, categories
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id)
        name = try c.decodeIfPresent(String.self, forKey: .name)
        colour = try c.decodeIfPresent(String.self, forKey: .colour)
        logo = try c.decodeIfPresent(String.self, forKey: .logo)
        logoChannelId = try c.decodeIfPresent(String.self, forKey: .logoChannelId)
        channelCount = try c.decodeIfPresent(Int.self, forKey: .channelCount)
        onNowCount = try c.decodeIfPresent(Int.self, forKey: .onNowCount)
        channels = (try? c.decodeIfPresent([Channel].self, forKey: .channels)) ?? []
        total = try c.decodeIfPresent(Int.self, forKey: .total)
        categories = try c.decodeIfPresent([ChannelCategory].self, forKey: .categories)
    }
}

/// The programme a channel is airing at `now` (the guide's "now" can lag a refresh behind).
public extension Channel {
    func airing(at now: Date) -> Programme? {
        guard let p = self.now, p.isOnAir(at: now) else { return nil }
        return p
    }
}

/// The airing the "on now" hero shows.
public struct FeaturedAiring: Hashable, Sendable {
    public let channel: Channel
    public let programme: Programme

    /// Live sport or a film that has art (one well under way but not nearly over first), else what
    /// a favourite channel or network is showing, else anything with art, else anything on. Same
    /// rule as the web's billboard.
    public static func pick(from channels: [Channel], now: Date, favouriteNetworks: Set<String> = []) -> FeaturedAiring? {
        let live = channels.compactMap { c in c.airing(at: now).map { FeaturedAiring(channel: c, programme: $0) } }
        func art(_ f: FeaturedAiring) -> Bool { !(f.programme.icon ?? "").isEmpty }
        func has(_ f: FeaturedAiring, _ word: String) -> Bool {
            f.programme.categories.contains { $0.range(of: word, options: .caseInsensitive) != nil }
        }
        func sport(_ f: FeaturedAiring) -> Bool { has(f, "sport") }
        func movie(_ f: FeaturedAiring) -> Bool { has(f, "movie") || has(f, "film") }
        func sweet(_ f: FeaturedAiring) -> Int {
            let x = f.programme.fraction(at: now)
            return x >= 0.1 && x <= 0.85 ? 0 : 1
        }
        func best(_ list: [FeaturedAiring], _ key: (FeaturedAiring) -> Int) -> FeaturedAiring? {
            // stable: the first of equals stays first
            list.enumerated().min { a, b in
                let (ka, kb) = (key(a.element), key(b.element))
                return ka != kb ? ka < kb : a.offset < b.offset
            }?.element
        }
        let headline = live.filter { art($0) && (sport($0) || movie($0)) }
        if let p = best(headline, { sweet($0) * 2 + (sport($0) ? 0 : 1) }) { return p }
        let fav = live.filter { $0.channel.favourite || ($0.channel.network.map { favouriteNetworks.contains($0.id) } ?? false) }
        return best(fav) { art($0) ? 0 : 1 } ?? best(live) { art($0) ? 0 : 1 }
    }
}

/// Which channels: a network, one of its categories, and words in the name.
public struct ChannelFilter: Hashable, Sendable {
    public var network: String?
    public var category: String?
    public var query: String

    public init(network: String? = nil, category: String? = nil, query: String = "") {
        self.network = network
        self.category = category
        self.query = query
    }

    var params: [String: String?] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return ["network": network, "category": category, "q": q.isEmpty ? nil : q]
    }
}


public struct LiveTuner: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let tunerCount: Int?
    public let inUse: Int?
    public let recordings: Int?
    public let enabled: Bool?
    public let channels: Int?
}

public struct LiveStatus: Decodable, Hashable, Sendable {
    public let enabled: Bool
    public let canPlay: Bool
    public let canRecord: Bool
    public let tuners: [LiveTuner]

    private enum Keys: String, CodingKey { case enabled, canPlay, canRecord, tuners }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
        canPlay = try c.decodeIfPresent(Bool.self, forKey: .canPlay) ?? false
        canRecord = try c.decodeIfPresent(Bool.self, forKey: .canRecord) ?? false
        tuners = try c.decodeIfPresent([LiveTuner].self, forKey: .tuners) ?? []
    }

    public static let disabled = LiveStatus(enabled: false)

    private init(enabled: Bool) {
        self.enabled = enabled
        canPlay = false
        canRecord = false
        tuners = []
    }
}

public struct GuideChannel: Decodable, Hashable, Sendable {
    public let channelId: String
    public let programmes: [Programme]
}

public struct Guide: Decodable, Hashable, Sendable {
    public let start: String
    public let end: String
    public let channels: [GuideChannel]
}

public struct Recording: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let ruleId: String?
    public let channelId: String?
    public let programmeId: String?
    public let channelName: String
    public let title: String
    public let subtitle: String?
    public let description: String?
    public let episodeNum: String?
    public let icon: String?
    public let isNew: Bool
    public let start: String
    public let stop: String
    public let padBeforeSecs: Int
    public let padAfterSecs: Int
    public let state: RecordingState
    public let detail: String?
    public let filePath: String?
    public let sizeBytes: Int?
    public let titleId: String?
    public let startedAt: String?
    public let finishedAt: String?
    public let createdAt: String

    public var startDate: Date? { ISODate.parse(start) }
    public var stopDate: Date? { ISODate.parse(stop) }
    /// A finished recording that is in the catalog can be played like any title.
    public var isPlayable: Bool { state == .recorded && titleId != nil }
}

public struct RecordingList: Decodable, Sendable {
    public let items: [Recording]
}

public struct RecordingRule: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let kind: String
    public let title: String?
    public let keyword: String?
    public let channelId: String?
    public let newOnly: Bool
    public let padBeforeSecs: Int
    public let padAfterSecs: Int
    public let keepLast: Int?
    public let enabled: Bool
    public let createdAt: String

    public var label: String { title ?? keyword ?? "Rule" }
}

public struct RuleList: Decodable, Sendable {
    public let items: [RecordingRule]
}

public struct LivePlaySession: Decodable, Hashable, Sendable {
    public let id: String
    public let channel: Channel
    public let now: Programme?
    public let next: Programme?
    public let url: String
    public let hlsUrl: String
    public let mime: String?
    public let method: String?
    public let reasons: [String]

    private enum Keys: String, CodingKey { case id, channel, now, next, url, hlsUrl, mime, method, reasons }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        channel = try c.decode(Channel.self, forKey: .channel)
        now = try c.decodeIfPresent(Programme.self, forKey: .now)
        next = try c.decodeIfPresent(Programme.self, forKey: .next)
        url = try c.decode(String.self, forKey: .url)
        hlsUrl = try c.decodeIfPresent(String.self, forKey: .hlsUrl) ?? url
        mime = try c.decodeIfPresent(String.self, forKey: .mime)
        method = try c.decodeIfPresent(String.self, forKey: .method)
        reasons = try c.decodeIfPresent([String].self, forKey: .reasons) ?? []
    }
}

// MARK: - Guide layout

/// Geometry of the guide grid: a time window mapped to points.
public struct GuideLayout: Equatable, Sendable {
    public struct Tick: Equatable, Sendable {
        public let date: Date
        public let x: Double
    }

    public let windowStart: Date
    public let windowEnd: Date
    public let pointsPerMinute: Double
    /// Narrowest cell drawn, so tiny programmes stay tappable.
    public let minCellWidth: Double

    public init(windowStart: Date, windowEnd: Date, pointsPerMinute: Double, minCellWidth: Double = 24) {
        self.windowStart = windowStart
        self.windowEnd = windowEnd
        self.pointsPerMinute = pointsPerMinute
        self.minCellWidth = minCellWidth
    }

    /// A window starting on the half hour at or before `now - hoursBack`.
    public static func window(now: Date, hoursBack: Double = 1, hoursAhead: Double = 6, pointsPerMinute: Double) -> GuideLayout {
        let raw = now.timeIntervalSince1970 - hoursBack * 3600
        let aligned = (raw / 1800).rounded(.down) * 1800
        let start = Date(timeIntervalSince1970: aligned)
        let end = Date(timeIntervalSince1970: aligned + (hoursBack + hoursAhead) * 3600 + 1800)
        return GuideLayout(windowStart: start, windowEnd: end, pointsPerMinute: pointsPerMinute)
    }

    public var totalMinutes: Double { windowEnd.timeIntervalSince(windowStart) / 60 }
    public var totalWidth: Double { totalMinutes * pointsPerMinute }

    /// Horizontal position of `date`, clamped to the window.
    public func x(for date: Date) -> Double {
        let minutes = date.timeIntervalSince(windowStart) / 60
        return min(max(0, minutes), totalMinutes) * pointsPerMinute
    }

    /// Position and width of a programme cell, clipped to the window; nil when it is outside it.
    public func frame(start: Date, stop: Date) -> (x: Double, width: Double)? {
        guard stop > windowStart, start < windowEnd, stop > start else { return nil }
        let x0 = x(for: start)
        let x1 = x(for: stop)
        return (x0, max(minCellWidth, x1 - x0))
    }

    public func nowX(now: Date) -> Double? {
        guard now >= windowStart, now <= windowEnd else { return nil }
        return x(for: now)
    }

    /// Time labels every `stepMinutes`, starting at the window start.
    public func ticks(stepMinutes: Int = 30) -> [Tick] {
        guard stepMinutes > 0 else { return [] }
        var out: [Tick] = []
        var m = 0.0
        while m < totalMinutes {
            let d = windowStart.addingTimeInterval(m * 60)
            out.append(Tick(date: d, x: m * pointsPerMinute))
            m += Double(stepMinutes)
        }
        return out
    }

    /// The programme of a channel row that is on at `date`.
    public func programme(at date: Date, in programmes: [Programme]) -> Programme? {
        programmes.first { p in
            guard let s = p.startDate, let e = p.stopDate else { return false }
            return s <= date && date < e
        }
    }
}

// MARK: - Client

public struct RecordingRequest: Encodable, Sendable {
    public let programmeId: String
}

public struct RuleRequest: Encodable, Sendable {
    public let programmeId: String
    public var kind: String? = "series"
    public var newOnly: Bool?
}

public extension TachyonClient {
    /// `enabled: false` also for servers without Live TV (the routes answer 404).
    func liveStatus() async throws -> LiveStatus {
        do {
            return try await get("/livetv/status")
        } catch let e as ApiError where e.status == 404 {
            return .disabled
        }
    }

    func channels(nowNext: Bool = true) async throws -> [Channel] {
        let r: ChannelList = try await get("/livetv/channels", query: ["nowNext": nowNext ? "true" : nil])
        return r.items
    }

    /// Channels a page at a time with what is on now and next. `total` is how many match (an older
    /// server ignores the page and sends them all: then it is how many came).
    func channels(_ filter: ChannelFilter, offset: Int, limit: Int = 60) async throws -> (items: [Channel], total: Int) {
        var q = filter.params
        q["nowNext"] = "true"
        q["offset"] = String(offset)
        q["limit"] = String(limit)
        let r: ChannelList = try await get("/livetv/channels", query: q)
        return (r.items, r.total ?? offset + r.items.count)
    }

    /// The networks, in order (an older server without them: none).
    /// `preview` also sends that many of each network's channels, for a shelf each.
    func liveNetworks(preview: Int = 0) async throws -> [LiveNetwork] {
        do {
            let r: LiveNetworkList = try await get("/livetv/networks", query: ["preview": preview > 0 ? String(preview) : nil])
            return r.items
        } catch let e as ApiError where e.status == 404 {
            return []
        }
    }

    /// A network's categories, most channels first.
    func channelCategories(network: String) async throws -> [ChannelCategory] {
        let r: LiveNetworkPage = try await get("/livetv/networks/\(Self.segment(network))", query: ["limit": "1"])
        return r.categories ?? []
    }

    /// One network with a page of its channels, optionally one category or words in the name.
    func liveNetwork(id: String, category: String? = nil, query: String = "", offset: Int = 0, limit: Int = 30) async throws -> LiveNetworkPage {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return try await get("/livetv/networks/\(Self.segment(id))", query: [
            "limit": String(limit),
            "offset": String(offset),
            "category": category,
            "q": q.isEmpty ? nil : q,
        ])
    }

    /// A channel's logo. A logo that lives on another address goes through the server (a tuner's
    /// address is often LAN-only); stored art comes at a logo's size.
    func channelLogoURL(channelId: String, logo: String?, width: Int = 320) -> URL? {
        guard let logo, !logo.isEmpty, !channelId.isEmpty else { return nil }
        if logo.hasPrefix("http://") || logo.hasPrefix("https://") {
            return mediaURL("/api/v1/livetv/channels/\(Self.segment(channelId))/logo")
        }
        return mediaURL(logo, width: width)
    }

    func guide(start: Date, end: Date, channelIds: [String] = []) async throws -> Guide {
        try await get("/livetv/guide", query: [
            "start": ISODate.format(start),
            "end": ISODate.format(end),
            "channelIds": channelIds.isEmpty ? nil : channelIds.joined(separator: ","),
        ])
    }

    func playChannel(id: String, profile: PlayProfile? = .apple) async throws -> LivePlaySession {
        try await post("/livetv/channels/\(Self.segment(id))/play", body: PlayRequestBody(profile: profile))
    }

    func stopLive(sessionId: String) async throws {
        try await send("POST", "/livetv/sessions/\(Self.segment(sessionId))/stop", body: Data("{}".utf8))
    }

    func recordings(state: [RecordingState] = []) async throws -> [Recording] {
        let r: RecordingList = try await get("/livetv/recordings", query: ["state": state.isEmpty ? nil : state.map(\.rawValue).joined(separator: ",")])
        return r.items
    }

    func record(programmeId: String) async throws -> Recording {
        try await post("/livetv/recordings", body: RecordingRequest(programmeId: programmeId))
    }

    func deleteRecording(id: String) async throws {
        try await send("DELETE", "/livetv/recordings/\(Self.segment(id))")
    }

    func rules() async throws -> [RecordingRule] {
        let r: RuleList = try await get("/livetv/rules")
        return r.items
    }

    /// "Record series": a series rule for the programme's title.
    func recordSeries(programmeId: String, newOnly: Bool = false) async throws -> RecordingRule {
        try await post("/livetv/rules", body: RuleRequest(programmeId: programmeId, newOnly: newOnly ? true : nil))
    }

    func deleteRule(id: String) async throws {
        try await send("DELETE", "/livetv/rules/\(Self.segment(id))")
    }
}
