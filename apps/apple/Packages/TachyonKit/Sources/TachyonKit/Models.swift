import Foundation

// Codable models mirroring docs/api.md (Tachyon client API v1). Every shape is decode-only
// except where the app sends a body.

// MARK: - Enums (with a lenient fallback so a new server value never breaks a whole screen)

public enum Kind: String, Decodable, Hashable, Sendable {
    case movie, show, season, episode
    case other

    public init(from decoder: Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = Kind(rawValue: raw) ?? .other
    }
}

public enum Badge: String, Decodable, Hashable, Sendable {
    case bingeReady = "binge-ready"
    case newEpisode = "new-episode"
    case newSeries = "new-series"
    case returning
    case ended
    case other

    public init(from decoder: Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = Badge(rawValue: raw) ?? .other
    }

    /// Text shown on the badge pill.
    public var label: String {
        switch self {
        case .bingeReady: return "Binge ready"
        case .newEpisode: return "New episode"
        case .newSeries: return "New series"
        case .returning: return "Returning"
        case .ended: return "Ended"
        case .other: return ""
        }
    }
}

public enum LibraryKind: String, Decodable, Hashable, Sendable {
    case movies, shows, anime, music, photos, books, live, courses
    case other

    public init(from decoder: Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = LibraryKind(rawValue: raw) ?? .other
    }
}

public enum LibraryFilter: String, CaseIterable, Sendable, Identifiable {
    case all, unwatched
    case inProgress = "in-progress"
    case bingeReady = "binge-ready"
    case returning

    public var id: String { rawValue }
    public var label: String {
        switch self {
        case .all: return "All"
        case .unwatched: return "Unwatched"
        case .inProgress: return "In progress"
        case .bingeReady: return "Binge ready"
        case .returning: return "Returning"
        }
    }
}

public enum LibrarySort: String, CaseIterable, Sendable, Identifiable {
    case added, title, year, released, rating, watched

    public var id: String { rawValue }
    public var label: String {
        switch self {
        case .added: return "Recently added"
        case .title: return "Title"
        case .year: return "Year"
        case .released: return "Release date"
        case .rating: return "Top rated"
        case .watched: return "Most watched"
        }
    }
}

// MARK: - Shared shapes

public struct Art: Codable, Hashable, Sendable {
    public let poster: String?
    public let backdrop: String?
    public let thumb: String?
    public let bg: String
    public let ink: String
    /// Where to keep in view when the backdrop is cropped (faces, else the busiest part); absent
    /// on older servers and until the server has looked: centre the crop then.
    public let backdropFocus: Focus?

    public init(poster: String?, backdrop: String?, thumb: String?, bg: String, ink: String, backdropFocus: Focus? = nil) {
        self.poster = poster
        self.backdrop = backdrop
        self.thumb = thumb
        self.bg = bg
        self.ink = ink
        self.backdropFocus = backdropFocus
    }
}

/// A point on a picture: `x` and `y` from 0 (left, top) to 1 (right, bottom).
public struct Focus: Codable, Hashable, Sendable {
    public let x: Double
    public let y: Double

    public init(x: Double, y: Double) {
        self.x = x
        self.y = y
    }
}

/// Where a picture that fills its frame (aspect fill) should sit so a point on it stays in view:
/// a tall frame crops the sides of a wide picture, a wide one its top and bottom.
public enum CropFocus {
    /// One axis: 0...1 (0 = the picture's start edge on the frame's, 1 = its end edge) centring
    /// `focus` in the window showing `visible` (0...1) of the picture, as far as the edges allow.
    private static func axis(_ focus: Double, visible: Double) -> Double {
        if visible >= 1 { return 0.5 }
        let offset = min(max(focus - visible / 2, 0), 1 - visible)
        return offset / (1 - visible)
    }

    /// The (x, y) position, each 0...1 (0.5 = centred), for a picture of `imageAspect`
    /// (width / height) filling a frame of `boxAspect`. Unknown sizes: centred.
    public static func position(_ focus: Focus, imageAspect: Double, boxAspect: Double) -> (x: Double, y: Double) {
        guard imageAspect > 0, boxAspect > 0 else { return (0.5, 0.5) }
        let fx = min(max(focus.x, 0), 1)
        let fy = min(max(focus.y, 0), 1)
        if boxAspect < imageAspect { return (axis(fx, visible: boxAspect / imageAspect), 0.5) }
        return (0.5, axis(fy, visible: imageAspect / boxAspect))
    }

    /// How far to move a centred, aspect-filled picture of `image` points in a `box` of points so
    /// `focus` is kept in view: (dx, dy). Zero without a focus or when nothing is cropped.
    public static func offset(_ focus: Focus?, image: (width: Double, height: Double), box: (width: Double, height: Double)) -> (dx: Double, dy: Double) {
        guard let focus, image.width > 0, image.height > 0, box.width > 0, box.height > 0 else { return (0, 0) }
        let scale = max(box.width / image.width, box.height / image.height)
        let overflowX = max(0, image.width * scale - box.width)
        let overflowY = max(0, image.height * scale - box.height)
        let p = position(focus, imageAspect: image.width / image.height, boxAspect: box.width / box.height)
        return ((0.5 - p.x) * overflowX, (0.5 - p.y) * overflowY)
    }
}

public protocol Card {
    var id: String { get }
    var kind: Kind { get }
    var title: String { get }
    var year: Int? { get }
    var badge: Badge? { get }
    var art: Art { get }
    var meta: String { get }
    var progress: Double? { get }
    var playable: Bool { get }
}

public struct TitleCard: Card, Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let kind: Kind
    public let title: String
    public let year: Int?
    public let badge: Badge?
    public let art: Art
    public let meta: String
    public let progress: Double?
    public let playable: Bool
    /// Season number, on season cards only.
    public let number: Int?
}

public struct EpisodeCard: Card, Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let kind: Kind
    public let title: String
    public let year: Int?
    public let badge: Badge?
    public let art: Art
    public let meta: String
    public let progress: Double?
    public let playable: Bool
    public let number: Int?
    public let showId: String
    public let showTitle: String
    public let seasonNumber: Int?
    public let episodeNumber: Int?
    public let absoluteNumber: Int?
    public let code: String
    public let durationMs: Int?
    public let positionMs: Int?
    public let watched: Bool
    public let ready: Bool
    public let overview: String?
    /// The overview with its formatting (bold, lists, links); nil on an older server or when plain.
    public let overviewRich: [RichBlock]?
    /// TMDB's audience score for the episode, out of 10.
    public let rating: Double?
    /// Directors, writers and guest stars, from TMDB.
    public let credits: EpisodeCredits?
    /// Set on a play session's `next` card when the server skipped ahead ("Episode 6 isn't available...").
    public let note: String?

    private enum CodingKeys: String, CodingKey {
        case id, kind, title, year, badge, art, meta, progress, playable, number, showId, showTitle
        case seasonNumber, episodeNumber, absoluteNumber, code, durationMs, positionMs, watched, ready
        case overview, overviewRich, rating, credits, note
    }

    // Written out (rather than synthesized) only so a malformed `overviewRich` is dropped instead of
    // failing the card, and with it the page or play session it's in.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = try c.decode(Kind.self, forKey: .kind)
        title = try c.decode(String.self, forKey: .title)
        year = try c.decodeIfPresent(Int.self, forKey: .year)
        badge = try c.decodeIfPresent(Badge.self, forKey: .badge)
        art = try c.decode(Art.self, forKey: .art)
        meta = try c.decode(String.self, forKey: .meta)
        progress = try c.decodeIfPresent(Double.self, forKey: .progress)
        playable = try c.decode(Bool.self, forKey: .playable)
        number = try c.decodeIfPresent(Int.self, forKey: .number)
        showId = try c.decode(String.self, forKey: .showId)
        showTitle = try c.decode(String.self, forKey: .showTitle)
        seasonNumber = try c.decodeIfPresent(Int.self, forKey: .seasonNumber)
        episodeNumber = try c.decodeIfPresent(Int.self, forKey: .episodeNumber)
        absoluteNumber = try c.decodeIfPresent(Int.self, forKey: .absoluteNumber)
        code = try c.decode(String.self, forKey: .code)
        durationMs = try c.decodeIfPresent(Int.self, forKey: .durationMs)
        positionMs = try c.decodeIfPresent(Int.self, forKey: .positionMs)
        watched = try c.decode(Bool.self, forKey: .watched)
        ready = try c.decode(Bool.self, forKey: .ready)
        overview = try c.decodeIfPresent(String.self, forKey: .overview)
        overviewRich = (try? c.decodeIfPresent([RichBlock].self, forKey: .overviewRich)) ?? nil
        rating = try c.decodeIfPresent(Double.self, forKey: .rating)
        credits = try c.decodeIfPresent(EpisodeCredits.self, forKey: .credits)
        note = try c.decodeIfPresent(String.self, forKey: .note)
    }
}

/// A row item or play-session title: an `EpisodeCard` when it carries `showId`, else a `TitleCard`.
public enum MediaCard: Decodable, Hashable, Identifiable, Sendable {
    case title(TitleCard)
    case episode(EpisodeCard)

    private enum Probe: String, CodingKey { case showId }

    public init(from decoder: Decoder) throws {
        let probe = try decoder.container(keyedBy: Probe.self)
        if probe.contains(.showId) {
            self = .episode(try EpisodeCard(from: decoder))
        } else {
            self = .title(try TitleCard(from: decoder))
        }
    }

    public var id: String { asCard.id }
    public var kind: Kind { asCard.kind }
    public var title: String { asCard.title }
    public var year: Int? { asCard.year }
    public var badge: Badge? { asCard.badge }
    public var art: Art { asCard.art }
    public var meta: String { asCard.meta }
    public var progress: Double? { asCard.progress }
    public var playable: Bool { asCard.playable }

    public var episode: EpisodeCard? {
        if case .episode(let e) = self { return e }
        return nil
    }

    private var asCard: any Card {
        switch self {
        case .title(let t): return t
        case .episode(let e): return e
        }
    }

    /// The id to open when a card is activated: episodes open their show.
    public var destinationId: String { episode?.showId ?? id }
}

public struct Hero: Decodable, Hashable, Sendable {
    public let card: TitleCard
    public let overview: String?
    public let label: String
    public let next: EpisodeCard?

    private enum Keys: String, CodingKey { case overview, label, next }

    public init(from decoder: Decoder) throws {
        card = try TitleCard(from: decoder)
        let c = try decoder.container(keyedBy: Keys.self)
        overview = try c.decodeIfPresent(String.self, forKey: .overview)
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        next = try c.decodeIfPresent(EpisodeCard.self, forKey: .next)
    }

    public var id: String { card.id }
}

public struct Row: Decodable, Hashable, Identifiable, Sendable {
    public enum Style: String, Decodable, Sendable {
        case landscape, poster
        public init(from decoder: Decoder) throws {
            let raw = try decoder.singleValueContainer().decode(String.self)
            self = Style(rawValue: raw) ?? .poster
        }
    }

    public let id: String
    public let title: String
    public let style: Style
    public let items: [MediaCard]
}

public struct HomeData: Decodable, Hashable, Sendable {
    public let hero: Hero?
    public let rows: [Row]
    /// Top 10 and Popular on the streaming services (shown under Continue watching).
    public let charts: [Chart]?
    /// Row id → its line, category, card labels and a title to request (Categories.swift).
    public let about: [String: RowAbout]?
    /// "In the mood for something…" tiles, after the row they name.
    public let moods: Moods?
    /// "Watch in one weekend", shown big after the mood tiles.
    public let band: Band?
}

public struct Library: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let kind: LibraryKind
    public let count: Int
    public let countLabel: String
}

public struct TitleDetail: Decodable, Hashable, Sendable {
    public let card: TitleCard
    public let overview: String?
    /// The overview with its formatting (bold, lists, links); nil on an older server or when plain.
    public let overviewRich: [RichBlock]?
    public let genres: [String]
    public let runtimeMs: Int?
    public let firstAired: String?
    public let lastAired: String?
    public let seasonCount: Int?
    public let episodeCount: Int?
    public let readyCount: Int?
    public let tags: [String]
    public let next: EpisodeCard?
    public let seasons: [TitleCard]
    public let inWatchlist: Bool
    /// Watched by this profile: a film or episode played, a show or season with every episode.
    public let watched: Bool
    public let favorite: Bool
    public let userRating: Int?
    public let rating: Double?
    /// TMDB, IMDb, Rotten Tomatoes and Metacritic, as far as the server has them.
    public let ratings: ExternalRatings?
    /// Every available copy of a movie or episode, best first; empty when the server has no version list.
    public let versions: [Version]
    /// Status, networks, studios, languages, countries and IMDb id; nil on an older server.
    public let facts: TitleFacts?
    /// Age rating per country (PG-13, TV-MA...); empty on an older server or when there is none.
    public let certifications: [String: String]

    private enum Keys: String, CodingKey {
        case overview, overviewRich, genres, runtimeMs, firstAired, lastAired, seasonCount, episodeCount, readyCount, tags, next, seasons
        case inWatchlist, watched, favorite, userRating, rating, ratings, versions, facts, certifications
    }

    public init(from decoder: Decoder) throws {
        card = try TitleCard(from: decoder)
        let c = try decoder.container(keyedBy: Keys.self)
        overview = try c.decodeIfPresent(String.self, forKey: .overview)
        overviewRich = (try? c.decodeIfPresent([RichBlock].self, forKey: .overviewRich)) ?? nil
        genres = try c.decodeIfPresent([String].self, forKey: .genres) ?? []
        runtimeMs = try c.decodeIfPresent(Int.self, forKey: .runtimeMs)
        firstAired = try c.decodeIfPresent(String.self, forKey: .firstAired)
        lastAired = try c.decodeIfPresent(String.self, forKey: .lastAired)
        seasonCount = try c.decodeIfPresent(Int.self, forKey: .seasonCount)
        episodeCount = try c.decodeIfPresent(Int.self, forKey: .episodeCount)
        readyCount = try c.decodeIfPresent(Int.self, forKey: .readyCount)
        tags = try c.decodeIfPresent([String].self, forKey: .tags) ?? []
        next = try c.decodeIfPresent(EpisodeCard.self, forKey: .next)
        seasons = try c.decodeIfPresent([TitleCard].self, forKey: .seasons) ?? []
        inWatchlist = try c.decodeIfPresent(Bool.self, forKey: .inWatchlist) ?? false
        watched = try c.decodeIfPresent(Bool.self, forKey: .watched) ?? false
        favorite = try c.decodeIfPresent(Bool.self, forKey: .favorite) ?? false
        userRating = try c.decodeIfPresent(Int.self, forKey: .userRating)
        rating = try c.decodeIfPresent(Double.self, forKey: .rating)
        ratings = (try? c.decodeIfPresent(ExternalRatings.self, forKey: .ratings)) ?? nil
        versions = ((try? c.decodeIfPresent([Version].self, forKey: .versions)) ?? nil) ?? []
        facts = (try? c.decodeIfPresent(TitleFacts.self, forKey: .facts)) ?? nil
        certifications = ((try? c.decodeIfPresent([String: String].self, forKey: .certifications)) ?? nil) ?? [:]
    }

    /// The age rating to show: this person's country's, else the US one, else any.
    public func certification(region: String?) -> String? {
        Certification.pick(certifications, region: region)
    }

    public var id: String { card.id }
    public var title: String { card.title }
    public var kind: Kind { card.kind }
    public var art: Art { card.art }
    public var badge: Badge? { card.badge }
    public var year: Int? { card.year }
}

// MARK: - Playback

public struct PlayTrack: Decodable, Hashable, Sendable {
    public enum TrackType: String, Decodable, Sendable {
        case video, audio, subtitle
        case other
        public init(from decoder: Decoder) throws {
            let raw = try decoder.singleValueContainer().decode(String.self)
            self = TrackType(rawValue: raw) ?? .other
        }
    }

    public let index: Int
    public let type: TrackType
    public let codec: String
    public let language: String?
    public let title: String?
    public let `default`: Bool
    /// "ai-dub" for a track the server makes by dubbing; absent for the file's own tracks and on older servers.
    public let generated: String?
    /// For a generated track: "pending", "ready"...
    public let state: String?
}

public struct VideoInfo: Decodable, Hashable, Sendable {
    public let codec: String
    public let width: Int?
    public let height: Int?
    public let bitrateKbps: Int?
}

/// Optional external subtitle the server may offer next to an HLS stream. Every field is optional
/// because the contract does not pin the shape down yet.
public struct SubtitleTrack: Decodable, Hashable, Sendable {
    public let index: Int?
    public let language: String?
    public let title: String?
    public let codec: String?
    public let url: String?
    public let `default`: Bool?
    public let external: Bool?
    public let forced: Bool?

    /// "English", "English (Forced)", or "Track 2".
    public var displayName: String {
        var base = title ?? ""
        if base.isEmpty, let l = language, !l.isEmpty {
            base = Locale.current.localizedString(forLanguageCode: l) ?? l.uppercased()
        }
        if base.isEmpty { base = "Track \(index ?? 0)" }
        if forced == true, !base.lowercased().contains("forced") { base += " (Forced)" }
        return base
    }
}

public struct PlaySession: Decodable, Hashable, Sendable {
    public let id: String
    public let title: MediaCard
    public let url: String
    public let mime: String
    public let container: String
    public let startMs: Int
    public let durationMs: Int?
    public let ready: Bool
    public let tracks: [PlayTrack]
    public let video: VideoInfo?
    public let sourceLabel: String
    public let next: EpisodeCard?
    /// "direct", "remux", "transcode": absent on servers that only direct-play.
    public let method: String?
    /// HLS playlist for remuxed or transcoded playback: absent when the stream is direct.
    public let hlsUrl: String?
    public let subtitles: [SubtitleTrack]?
    /// Why the file is not played directly; empty for direct play.
    public let reasons: [String]
    /// One plain sentence about what is being converted and why; nil when nothing is.
    public let note: String?
    /// Present when intro/credits were detected.
    public let markers: Markers?
    /// Present when scrub thumbnails exist.
    public let trickplay: TrickplayManifest?
    /// The file being played (one of `versions`).
    public let fileId: String?
    /// All versions of the title when there is more than one.
    public let versions: [Version]
    /// Chapters of the file being played, in order.
    public let chapters: [Chapter]
    /// Measured loudness and the levelling gain, once the server has measured the file.
    public let loudness: Loudness?
    /// The picture quality that plays and what else is on offer; nil from an older server or for a file sent as it is.
    public let quality: PlayQuality?

    private enum Keys: String, CodingKey {
        case id, title, url, mime, container, startMs, durationMs, ready, tracks, video, sourceLabel, next
        case method, hlsUrl, subtitles, reasons, note, markers, trickplay, fileId, versions, chapters, loudness, quality
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        title = try c.decode(MediaCard.self, forKey: .title)
        url = try c.decode(String.self, forKey: .url)
        mime = try c.decodeIfPresent(String.self, forKey: .mime) ?? ""
        container = try c.decodeIfPresent(String.self, forKey: .container) ?? "other"
        startMs = try c.decodeIfPresent(Int.self, forKey: .startMs) ?? 0
        durationMs = try c.decodeIfPresent(Int.self, forKey: .durationMs)
        ready = try c.decodeIfPresent(Bool.self, forKey: .ready) ?? false
        tracks = try c.decodeIfPresent([PlayTrack].self, forKey: .tracks) ?? []
        video = try c.decodeIfPresent(VideoInfo.self, forKey: .video)
        sourceLabel = try c.decodeIfPresent(String.self, forKey: .sourceLabel) ?? ""
        next = try c.decodeIfPresent(EpisodeCard.self, forKey: .next)
        method = try c.decodeIfPresent(String.self, forKey: .method)
        hlsUrl = try c.decodeIfPresent(String.self, forKey: .hlsUrl)
        // Lenient: a malformed subtitle list must not stop playback.
        subtitles = (try? c.decodeIfPresent([SubtitleTrack].self, forKey: .subtitles)) ?? nil
        reasons = (try? c.decodeIfPresent([String].self, forKey: .reasons)) ?? []
        note = (try? c.decodeIfPresent(String.self, forKey: .note)) ?? nil
        markers = (try? c.decodeIfPresent(Markers.self, forKey: .markers)) ?? nil
        trickplay = (try? c.decodeIfPresent(TrickplayManifest.self, forKey: .trickplay)) ?? nil
        fileId = try? c.decodeIfPresent(String.self, forKey: .fileId)
        versions = ((try? c.decodeIfPresent([Version].self, forKey: .versions)) ?? nil) ?? []
        chapters = ((try? c.decodeIfPresent([Chapter].self, forKey: .chapters)) ?? nil) ?? []
        loudness = (try? c.decodeIfPresent(Loudness.self, forKey: .loudness)) ?? nil
        quality = (try? c.decodeIfPresent(PlayQuality.self, forKey: .quality)) ?? nil
    }
}

/// The note over a video that just started: what the server skipped to get here, and what it converts and why. The same
/// conversion is told once, not again at every episode or after every change of track.
public struct StartNotes: Sendable {
    private var told: String?

    public init() {}

    public mutating func text(episode: String?, conversion: String?) -> String? {
        var parts: [String] = []
        if let episode, !episode.isEmpty { parts.append(episode) }
        if let conversion, !conversion.isEmpty, conversion != told {
            told = conversion
            parts.append(conversion)
        }
        return parts.isEmpty ? nil : parts.joined(separator: " ")
    }
}

/// Capability profile sent as `{profile: {...}}` so the server picks a stream AVPlayer can play.
public struct PlayProfile: Encodable, Hashable, Sendable {
    public var containers: [String]
    public var videoCodecs: [String]
    public var audioCodecs: [String]
    public var hls: Bool
    public var maxWidth: Int?
    public var maxHeight: Int?
    public var maxBitrateKbps: Int?
    public var hdr: Bool
    public var subtitleFormats: [String]
    /// 10-bit, 4:2:2 and 4:4:4 H.264 must be converted: AVPlayer decodes only the ordinary kind.
    public var hardwareH264Only = true
    /// 2 asks for stereo: the server mixes surround down itself with the voices at full level (AVPlayer's own
    /// downmix of 5.1 makes them about 8 dB quieter). nil keeps surround as it is.
    public var maxAudioChannels: Int?

    private enum CodingKeys: String, CodingKey {
        case containers, videoCodecs, audioCodecs, hls, maxWidth, maxHeight, maxBitrateKbps, hdr, hardwareH264Only, maxAudioChannels
        case subtitleFormats = "subtitles"
    }

    public init(
        containers: [String] = ["mp4", "mov"],
        videoCodecs: [String] = ["h264", "hevc"],
        audioCodecs: [String] = ["aac", "ac3", "eac3"],
        hls: Bool = true,
        maxWidth: Int? = nil,
        maxHeight: Int? = nil,
        maxBitrateKbps: Int? = nil,
        hdr: Bool = true,
        subtitleFormats: [String] = ["vtt", "webvtt"],
        maxAudioChannels: Int? = nil
    ) {
        self.maxAudioChannels = maxAudioChannels
        self.containers = containers
        self.videoCodecs = videoCodecs
        self.audioCodecs = audioCodecs
        self.hls = hls
        self.maxWidth = maxWidth
        self.maxHeight = maxHeight
        self.maxBitrateKbps = maxBitrateKbps
        self.hdr = hdr
        self.subtitleFormats = subtitleFormats
    }

    /// What AVPlayer on Apple devices can direct-play.
    /// Stereo unless "Keep surround sound" is on in Settings (read from the preferences, so every caller agrees).
    public static var apple: PlayProfile { PlayProfile(maxAudioChannels: AppSettings.preferredAudioChannels()) }
}

public struct PlayRequestBody: Encodable, Sendable {
    public let profile: PlayProfile?
    public let audioIndex: Int?
    public let subtitleIndex: Int?
    public let startMs: Int?
    /// Play exactly this version (a `Version.fileId`) instead of the best one.
    public let fileId: String?
    /// "auto", "original", "high", "medium" or "low"; nil is the original.
    public let quality: String?
    /// Set when following the server's advice to step down (its cause).
    public let qualityReason: String?
    public init(profile: PlayProfile?, audioIndex: Int? = nil, subtitleIndex: Int? = nil, startMs: Int? = nil, fileId: String? = nil, quality: String? = nil, qualityReason: String? = nil) {
        self.quality = quality
        self.qualityReason = qualityReason
        self.profile = profile
        self.audioIndex = audioIndex
        self.subtitleIndex = subtitleIndex
        self.startMs = startMs
        self.fileId = fileId
    }
}

public struct ServerStatus: Decodable, Hashable, Sendable {
    public struct Source: Decodable, Hashable, Sendable {
        public let name: String
        public let online: Bool
        public let latencyMs: Int?
    }

    public let version: String
    public let indexedBytes: Int?
    public let totalBytes: Int?
    public let sources: [Source]
    public let medianStartMs: Int?
}

// MARK: - Paging and auth

public struct Page<T: Decodable & Sendable>: Decodable, Sendable {
    public let items: [T]
    public let nextCursor: String?

    public init(items: [T], nextCursor: String?) {
        self.items = items
        self.nextCursor = nextCursor
    }
}

public struct SearchResponse: Decodable, Sendable {
    public let items: [TitleCard]
    /// Matches left out of `items` only because they sit in a category this profile hid. Older servers don't send it.
    public let hidden: [TitleCard]

    private enum CodingKeys: String, CodingKey { case items, hidden }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        items = try c.decode([TitleCard].self, forKey: .items)
        hidden = try c.decodeIfPresent([TitleCard].self, forKey: .hidden) ?? []
    }
}

public struct User: Decodable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let admin: Bool?
}

public struct Profile: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let color: String?
    /// An emoji shown instead of the first letter of the name, when the profile picked one.
    public let icon: String?
    public let hasPin: Bool?
    public let maxRating: String?
    /// The account's apps open in this profile without asking who's watching.
    public let isDefault: Bool?

    /// What goes in the profile's circle: its icon, else the first letter of its name.
    public var mark: String {
        if let icon, !icon.isEmpty { return icon }
        return String(name.prefix(1)).uppercased()
    }

    /// True when switching to this profile needs a PIN.
    public var needsPin: Bool { hasPin == true }
}

/// The colours and icons a profile can pick: the same fixed sets the server accepts.
public enum ProfileLook {
    public static let colors = ["#7C9CFF", "#5EEAD4", "#F0B35A", "#F472B6", "#A78BFA", "#F87171", "#4ADE80", "#38BDF8"]
    public static let icons: [(icon: String, label: String)] = [
        ("\u{1F98A}", "Fox"), ("\u{1F43C}", "Panda"), ("\u{1F680}", "Rocket"), ("\u{1F319}", "Moon"),
        ("\u{1F525}", "Fire"), ("\u{1F33F}", "Herb"), ("\u{2B50}", "Star"), ("\u{1F3A7}", "Headphones"),
    ]
}

public struct LoginResponse: Decodable, Hashable, Sendable {
    public let token: String
    public let user: User
    public let profiles: [Profile]
}

public struct SetupStatus: Decodable, Sendable {
    public let needed: Bool
}
