import Foundation

// AI dubbing: the server turns a film's speech into another language while someone watches and
// offers it as extra audio in the stream. These are the calls and the words the apps use.

/// One language a profile may be dubbed into (`GET /ai/dub/languages`).
public struct DubLanguage: Decodable, Hashable, Sendable, Identifiable {
    public let code: String
    public let name: String
    public let voice: String?
    public var id: String { code }

    public init(code: String, name: String, voice: String? = nil) {
        self.code = code
        self.name = name
        self.voice = voice
    }
}

/// How the dub is mixed: `duck` (the original quietly underneath) or `voice` (voices only).
public struct DubMixChoice: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }

    /// Used when an older answer lists none.
    public static let standard = [
        DubMixChoice(id: "duck", name: "With the original sound underneath"),
        DubMixChoice(id: "voice", name: "Voices only"),
    ]
}

public struct DubLanguages: Decodable, Sendable {
    public let enabled: Bool
    public let languages: [DubLanguage]
    public let mixes: [DubMixChoice]
    public let preferredLanguage: String?
    public let preferredMix: String?
    /// The owner keeps dubbing from children's profiles and this is one.
    public let kidsBlocked: Bool

    private enum Keys: String, CodingKey { case enabled, languages, mixes, preferred, kidsBlocked }
    private enum Preferred: String, CodingKey { case language, mix }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
        languages = (try? c.decodeIfPresent([DubLanguage].self, forKey: .languages)) ?? []
        let m = (try? c.decodeIfPresent([DubMixChoice].self, forKey: .mixes)) ?? []
        mixes = m.isEmpty ? DubMixChoice.standard : m
        kidsBlocked = try c.decodeIfPresent(Bool.self, forKey: .kidsBlocked) ?? false
        if let p = try? c.nestedContainer(keyedBy: Preferred.self, forKey: .preferred) {
            preferredLanguage = try p.decodeIfPresent(String.self, forKey: .language)
            preferredMix = try p.decodeIfPresent(String.self, forKey: .mix)
        } else {
            preferredLanguage = nil
            preferredMix = nil
        }
    }

    public init(enabled: Bool, languages: [DubLanguage], mixes: [DubMixChoice] = DubMixChoice.standard,
                preferredLanguage: String? = nil, preferredMix: String? = nil, kidsBlocked: Bool = false) {
        self.enabled = enabled
        self.languages = languages
        self.mixes = mixes
        self.preferredLanguage = preferredLanguage
        self.preferredMix = preferredMix
        self.kidsBlocked = kidsBlocked
    }

    /// Whether the apps show the dub picker at all.
    public var offered: Bool { enabled && !kidsBlocked && !languages.isEmpty }
}

/// How far a dub is (`POST /ai/dub/start`, `GET /ai/dub/{session}/status`).
public struct DubStatus: Decodable, Hashable, Sendable {
    /// idle, preparing, ready, stopped (the monthly limit), failed, off.
    public let state: String
    public let leadSecs: Double?
    public let etaSecs: Double?
    public let error: String?
    public let language: String?
    public let mix: String?

    public init(state: String, leadSecs: Double? = nil, etaSecs: Double? = nil, error: String? = nil,
                language: String? = nil, mix: String? = nil) {
        self.state = state
        self.leadSecs = leadSecs
        self.etaSecs = etaSecs
        self.error = error
        self.language = language
        self.mix = mix
    }

    private enum Keys: String, CodingKey { case state, leadSecs, etaSecs, error, language, mix }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "idle"
        leadSecs = try? c.decodeIfPresent(Double.self, forKey: .leadSecs)
        etaSecs = try? c.decodeIfPresent(Double.self, forKey: .etaSecs)
        error = try? c.decodeIfPresent(String.self, forKey: .error)
        language = try? c.decodeIfPresent(String.self, forKey: .language)
        mix = try? c.decodeIfPresent(String.self, forKey: .mix)
    }
}

/// The profile's saved dub choice (`GET /preferences`).
public struct DubPreferences: Decodable, Sendable {
    public let dubLanguage: String?
    public let dubMix: String?
}

private struct AiStatusAnswer: Decodable {
    struct Features: Decodable { let dubbing: Bool? }
    let features: Features?
}

extension TachyonClient {
    /// `GET /ai/status`: is dubbing switched on and set up on this server. False on older servers.
    public func dubbingOn() async -> Bool {
        let s: AiStatusAnswer? = try? await get("/ai/status")
        return s?.features?.dubbing ?? false
    }

    /// `GET /ai/dub/languages`
    public func dubLanguages() async throws -> DubLanguages {
        try await get("/ai/dub/languages")
    }

    private struct StartBody: Encodable {
        let session: String
        let language: String
        let mix: String?
        let positionMs: Int?
    }

    /// `POST /ai/dub/start`: start (or join) the dub of a play session.
    public func startDub(session: String, language: String, mix: String?, positionMs: Int?) async throws -> DubStatus {
        try decode(try await send("POST", "/ai/dub/start", body: try JSONEncoder().encode(
            StartBody(session: session, language: language, mix: mix, positionMs: positionMs))))
    }

    /// `GET /ai/dub/{session}/status`
    public func dubStatus(session: String) async throws -> DubStatus {
        try await get("/ai/dub/\(Self.segment(session))/status")
    }

    /// `GET /preferences`: the saved dub language and mix.
    public func dubPreferences() async throws -> DubPreferences {
        try await get("/preferences")
    }

    /// `PUT /preferences`: `language` "" clears the saved dub language; nil leaves it as it is.
    @discardableResult
    public func setDubPreferences(language: String? = nil, mix: String? = nil) async throws -> DubPreferences {
        var body: [String: Any] = [:]
        if let language { body["dubLanguage"] = language.isEmpty ? NSNull() : language }
        if let mix { body["dubMix"] = mix }
        return try decode(try await send("PUT", "/preferences", body: try JSONSerialization.data(withJSONObject: body)))
    }
}

/// The words and the choices around a dub, free of any player so they can be tested.
public enum DubLogic {
    /// The session's own dub tracks (the server lists them as generated "ai-dub").
    public static func dubTracks(_ tracks: [PlayTrack]) -> [PlayTrack] {
        tracks.filter { $0.type == .audio && $0.generated == "ai-dub" }
    }

    /// The language the session's dub is in, if it offers one.
    public static func sessionDubLanguage(_ tracks: [PlayTrack]) -> String? {
        dubTracks(tracks).first?.language
    }

    /// "ar-EG" -> "ar"
    public static func baseLanguage(_ code: String) -> String {
        let base = String(code.lowercased().split(whereSeparator: { $0 == "-" || $0 == "_" }).first ?? "")
        return threeToTwo[base] ?? base
    }

    /// Files tag audio with three-letter codes ("eng"); the dub languages are two-letter.
    private static let threeToTwo: [String: String] = [
        "eng": "en", "spa": "es", "fra": "fr", "fre": "fr", "deu": "de", "ger": "de", "ita": "it",
        "por": "pt", "jpn": "ja", "kor": "ko", "zho": "zh", "chi": "zh", "ara": "ar", "rus": "ru",
        "hin": "hi", "tur": "tr", "nld": "nl", "dut": "nl", "pol": "pl", "swe": "sv", "nor": "no",
        "dan": "da", "fin": "fi", "ell": "el", "gre": "el", "heb": "he", "tha": "th", "vie": "vi",
        "ind": "id", "ukr": "uk", "ces": "cs", "cze": "cs", "hun": "hu", "ron": "ro", "rum": "ro",
    ]

    public static func sameLanguage(_ a: String, _ b: String) -> Bool {
        a.lowercased().replacingOccurrences(of: "_", with: "-") == b.lowercased().replacingOccurrences(of: "_", with: "-")
    }

    /// Whether one of the file's own audio tracks already speaks the dub's language (then there is
    /// nothing to switch to by itself).
    public static func fileSpeaks(_ language: String, tracks: [PlayTrack]) -> Bool {
        tracks.contains { $0.type == .audio && $0.generated == nil
            && ($0.language.map { baseLanguage($0) == baseLanguage(language) } ?? false) }
    }

    /// The player lists the stream's audio by name: "Arabic (Egyptian) (dub)" and "... (dub, voice only)".
    public static func isDubOption(_ name: String) -> Bool { name.contains("(dub") }

    public static func mix(ofOption name: String) -> String { name.contains("voice only") ? "voice" : "duck" }

    /// Which option to switch to for a dub in `mix`, or the original sound when `mix` is nil
    /// (the first one that is not a dub).
    public static func pickOption(names: [String], mix: String?) -> Int? {
        guard let mix else { return names.firstIndex { !isDubOption($0) } }
        return names.firstIndex { isDubOption($0) && self.mix(ofOption: $0) == mix }
    }

    /// The one plain line under the picker; nil when there is nothing to say. `wasReady`: it had
    /// been playing dubbed already (so preparing again means catching up after a jump).
    public static func stateLine(_ s: DubStatus?, wasReady: Bool = false) -> String? {
        guard let s else { return nil }
        switch s.state {
        case "ready", "off":
            return nil
        case "stopped":
            return "Monthly AI limit reached. You're hearing the original sound."
        case "failed":
            let e = (s.error ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            return e.isEmpty ? "The dub ran into a problem. You're hearing the original sound." : e
        default:
            if wasReady { return "Catching up" }
            if let eta = s.etaSecs, eta >= 1 { return "Dub starting, about \(Int(eta.rounded())) s" }
            return "Dub starting"
        }
    }

    /// A short word for a language code when the server's list isn't to hand ("ar-EG").
    public static func name(of code: String, in languages: [DubLanguage]) -> String {
        languages.first { sameLanguage($0.code, code) }?.name ?? code
    }
}
