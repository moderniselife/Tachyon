import Foundation

/// One answer to "when should the server update go in?". `at` is when it would install if decided now (unix seconds).
public struct UpdateChoice: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let label: String
    public let at: Int
    public let votes: Int

    public init(id: String, label: String, at: Int, votes: Int) {
        self.id = id; self.label = label; self.at = at; self.votes = votes
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        at = try c.decodeIfPresent(Int.self, forKey: .at) ?? 0
        votes = try c.decodeIfPresent(Int.self, forKey: .votes) ?? 0
    }
}

/// An update that waits for a decision (`voting`), has one (`decided`) or goes in soon (`urgent`).
public struct UpdateNotice: Codable, Equatable, Sendable {
    public let state: String
    public let closesAt: Int
    public let installAt: Int?
    public let summary: [String]
    public let choices: [UpdateChoice]
    public let decided: String?

    public init(state: String, closesAt: Int, installAt: Int?, summary: [String], choices: [UpdateChoice], decided: String?) {
        self.state = state; self.closesAt = closesAt; self.installAt = installAt
        self.summary = summary; self.choices = choices; self.decided = decided
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "voting"
        closesAt = try c.decodeIfPresent(Int.self, forKey: .closesAt) ?? 0
        installAt = try c.decodeIfPresent(Int.self, forKey: .installAt)
        summary = try c.decodeIfPresent([String].self, forKey: .summary) ?? []
        choices = try c.decodeIfPresent([UpdateChoice].self, forKey: .choices) ?? []
        decided = try c.decodeIfPresent(String.self, forKey: .decided)
    }
}

/// `/server/notice`: the restart that is about to happen and, from a server with update votes, the vote.
/// An older server sends no `update`.
public struct ServerNotice: Decodable, Equatable, Sendable {
    public let restartAt: Int?
    public let update: UpdateNotice?

    public init(restartAt: Int?, update: UpdateNotice?) { self.restartAt = restartAt; self.update = update }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        restartAt = try c.decodeIfPresent(Int.self, forKey: .restartAt)
        update = try c.decodeIfPresent(UpdateNotice.self, forKey: .update)
    }

    enum CodingKeys: String, CodingKey { case restartAt, update }
}

/// `GET /update/poll` and `POST /update/vote`.
public struct UpdatePoll: Decodable, Equatable, Sendable {
    public let update: UpdateNotice?
    public let myVote: String?

    public init(update: UpdateNotice?, myVote: String?) { self.update = update; self.myVote = myVote }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        update = try c.decodeIfPresent(UpdateNotice.self, forKey: .update)
        myVote = try c.decodeIfPresent(String.self, forKey: .myVote)
    }

    enum CodingKeys: String, CodingKey { case update, myVote }
}

/// The words of the update vote in the "restart coming" banner (the same as the web and Android apps).
public enum UpdateVoteLogic {
    /// A clock time in the viewer's own zone: "3:00 AM".
    public static func clock(_ atSecs: Int, timeZone: TimeZone = .current, locale: Locale = .current) -> String {
        let f = DateFormatter()
        f.locale = locale
        f.timeZone = timeZone
        f.dateStyle = .none
        f.timeStyle = .short
        return f.string(from: Date(timeIntervalSince1970: TimeInterval(atSecs))).replacingOccurrences(of: "\u{202F}", with: " ")
    }

    /// What a choice says on its button; tonight and tomorrow carry the viewer's own clock time (the server's 3 am is in the admin's zone).
    public static func choiceText(_ c: UpdateChoice, timeZone: TimeZone = .current, locale: Locale = .current) -> String {
        switch c.id {
        case "night": return "Tonight \u{00B7} \(clock(c.at, timeZone: timeZone, locale: locale))"
        case "tomorrow": return "Tomorrow \u{00B7} \(clock(c.at, timeZone: timeZone, locale: locale))"
        default: return c.label
        }
    }

    /// The button with the number of votes after it, when there are any.
    public static func buttonText(_ c: UpdateChoice, timeZone: TimeZone = .current, locale: Locale = .current) -> String {
        choiceText(c, timeZone: timeZone, locale: locale) + (c.votes > 0 ? " \u{00B7} \(c.votes)" : "")
    }

    /// The line above the choices, or instead of them once decided (or urgent).
    public static func line(_ u: UpdateNotice, now: Int, timeZone: TimeZone = .current, locale: Locale = .current) -> String {
        if u.state == "urgent" {
            let left = max(0, (u.installAt ?? now) - now)
            if left > 0 {
                let when = left < 90 ? "\(left) s" : "\(Int((Double(left) / 60).rounded())) minutes"
                return "An urgent fix is going in, in \(when). You'll carry on right where you are."
            }
            return "An urgent fix is going in. You'll carry on right where you are."
        }
        if u.state == "decided", let at = u.installAt {
            return "The update goes in at \(clock(at, timeZone: timeZone, locale: locale)), or earlier if nobody is watching. You'll get a 30 second warning."
        }
        let mins = max(0, Int((Double(u.closesAt - now) / 60).rounded(.up)))
        return "A server update is waiting. When should it go in? Voting closes in \(mins) min."
    }

    /// Whether there is anything to vote on right now.
    public static func canVote(_ u: UpdateNotice?, now: Int) -> Bool {
        guard let u else { return false }
        return u.state == "voting" && now < u.closesAt && !u.choices.isEmpty
    }

    /// The choice to show as picked: our own vote while it is still one of the choices, else the decided one.
    public static func selected(_ u: UpdateNotice, myVote: String?) -> String? {
        if let v = myVote, u.choices.contains(where: { $0.id == v }) { return v }
        return u.decided
    }
}

public extension TachyonClient {
    /// The restart notice with the update vote, if the server has one (nil when it can't be reached).
    func serverNotice() async -> ServerNotice? {
        try? await get("/server/notice")
    }

    /// The vote and what this account chose (nil when signed out, or nothing waits).
    func updatePoll() async -> UpdatePoll? {
        try? await get("/update/poll")
    }

    /// Vote for `choice`; nil when the vote has closed.
    func voteUpdate(_ choice: String) async -> UpdatePoll? {
        struct Body: Encodable { let choice: String }
        return try? await post("/update/vote", body: Body(choice: choice))
    }
}
