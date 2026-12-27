import Foundation

// "Tune your recommendations": genres to love or avoid, then one title at a time.

/// One title to ask about.
public struct TuneCard: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let year: Int?
    public let art: Art
    public let overview: String?
    public let runtimeMin: Int?
    public let rating: Double?
    /// YouTube video id of its trailer.
    public let trailerKey: String?

    /// "1995 · 170 min · ★ 8.3", leaving out what isn't known.
    public var facts: String {
        [year.map { String($0) },
         runtimeMin.map { "\($0) min" },
         rating.map { "★ " + String(format: "%.1f", $0) }]
            .compactMap { $0 }
            .joined(separator: " · ")
    }
}

public extension GenrePicks {
    /// A genre chip: love, then avoid, then neither.
    func cycled(_ id: String) -> GenrePicks {
        var next = GenrePicks(love: love.filter { $0 != id }, avoid: avoid.filter { $0 != id })
        if love.contains(id) {
            next.avoid.append(id)
        } else if !avoid.contains(id) {
            next.love.append(id)
        }
        return next
    }
}

public extension TachyonClient {
    /// Films and shows to ask about.
    func tuneNext() async throws -> [TuneCard] {
        struct Items: Decodable { let items: [TuneCard] }
        let r: Items = try await get("/taste/next", query: ["count": "10"])
        return r.items
    }

    /// `rating`: love, like, dislike, unseen or skip.
    func rateTitle(id: String, rating: String) async throws {
        _ = try await send("POST", "/taste/rate", body: try JSONEncoder().encode(["titleId": id, "rating": rating]))
    }

    /// Whether Home should offer the rating card.
    func tunePrompt() async throws -> Bool {
        struct Answer: Decodable { let show: Bool }
        let s: Answer = try await get("/taste/prompt")
        return s.show
    }

    /// `action`: shown or never.
    func tunePromptAction(_ action: String) async throws {
        _ = try await send("POST", "/taste/prompt", body: try JSONEncoder().encode(["action": action]))
    }
}
