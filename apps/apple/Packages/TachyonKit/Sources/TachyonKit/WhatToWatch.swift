import Foundation

// "Not sure what to watch?" (docs/api.md "What to watch"): a few answers in, picks with a reason out.
// Fields a server could leave out are read with decodeIfPresent, so older servers keep working
// (one without the route answers 404, which the screen shows as a plain "couldn't load" message).

/// One suggestion: a card, why it is suggested, how long it is, and what it is about.
public struct WhatPick: Decodable, Hashable, Identifiable, Sendable {
    public let card: TitleCard
    public let reason: String
    /// "1 h 24 min", "8 episodes · 7 h".
    public let detail: String?
    public let overview: String?

    private enum Keys: String, CodingKey { case reason, detail, overview }

    public init(card: TitleCard, reason: String, detail: String? = nil, overview: String? = nil) {
        self.card = card
        self.reason = reason
        self.detail = detail
        self.overview = overview
    }

    public init(from decoder: Decoder) throws {
        card = try TitleCard(from: decoder)
        let c = try decoder.container(keyedBy: Keys.self)
        reason = try c.decodeIfPresent(String.self, forKey: .reason) ?? ""
        detail = try c.decodeIfPresent(String.self, forKey: .detail)
        overview = try c.decodeIfPresent(String.self, forKey: .overview)
    }

    public var id: String { card.id }
}

public struct WhatToWatch: Decodable, Hashable, Sendable {
    /// Best first; the first is the big pick and "Something else" moves down the list.
    public let picks: [WhatPick]
    /// "time" and/or "mood": answers set aside because nothing fit them.
    public let loosened: [String]
    /// Ones you started and forgot, Rewatch comfort, Hidden gems you never opened.
    public let shelves: [DiscoverRow]
    public let personalised: Bool

    private enum Keys: String, CodingKey { case picks, loosened, shelves, personalised }

    public init(picks: [WhatPick] = [], loosened: [String] = [], shelves: [DiscoverRow] = [], personalised: Bool = false) {
        self.picks = picks
        self.loosened = loosened
        self.shelves = shelves
        self.personalised = personalised
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        picks = try c.decodeIfPresent([WhatPick].self, forKey: .picks) ?? []
        loosened = try c.decodeIfPresent([String].self, forKey: .loosened) ?? []
        shelves = try c.decodeIfPresent([DiscoverRow].self, forKey: .shelves) ?? []
        personalised = try c.decodeIfPresent(Bool.self, forKey: .personalised) ?? false
    }

    /// "Nothing fit that exactly, so I set aside the time." (nil when nothing was set aside).
    public var loosenedNote: String? {
        let time = loosened.contains("time"), mood = loosened.contains("mood")
        switch (time, mood) {
        case (true, true): return "Nothing fit that exactly, so I set aside the time and the mood."
        case (true, false): return "Nothing fit that exactly, so I set aside the time."
        case (false, true): return "Nothing fit that exactly, so I set aside the mood."
        default: return nil
        }
    }
}

/// What the person has answered so far, as the query the server takes.
public struct WhatAnswers: Equatable, Sendable {
    /// `movie`, `show` or nil for either.
    public var kind: String?
    public var mood: String?
    public var time: String?
    /// `solo`, `partner` or `family`.
    public var audience: String?
    /// "More like this" and "Not this" title ids.
    public var like: [String] = []
    public var exclude: [String] = []

    public init(kind: String? = nil, mood: String? = nil, time: String? = nil, audience: String? = nil, like: [String] = [], exclude: [String] = []) {
        self.kind = kind
        self.mood = mood
        self.time = time
        self.audience = audience
        self.like = like
        self.exclude = exclude
    }

    public var query: [String: String?] {
        [
            "kind": kind,
            "mood": mood,
            "time": time,
            "audience": audience,
            "like": like.isEmpty ? nil : like.joined(separator: ","),
            "exclude": exclude.isEmpty ? nil : exclude.joined(separator: ","),
        ]
    }
}

public extension TachyonClient {
    func whatToWatch(_ answers: WhatAnswers = WhatAnswers()) async throws -> WhatToWatch {
        try await get("/what-to-watch", query: answers.query)
    }
}
