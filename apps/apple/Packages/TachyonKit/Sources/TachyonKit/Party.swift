import Foundation

// Watch together: one movie or episode played in step for everyone in the party.

public struct PartyMember: Decodable, Hashable, Sendable {
    public let name: String
    public let host: Bool
    public let you: Bool
    public let positionMs: Int?
    public let buffering: Bool
}

public struct Party: Decodable, Hashable, Sendable {
    public let code: String
    /// "live": a Live TV party (everyone on the same channel; changing channel moves everyone).
    public var kind: String? = nil
    /// Empty for a Live TV party.
    public let titleId: String
    /// A Live TV party's channel.
    public var channelId: String? = nil
    public var isLive: Bool { kind == "live" }
    public let title: String
    public let showTitle: String?
    public let playing: Bool
    public let positionMs: Int
    /// Where the picture is now, worked out by the server when it answered.
    public let positionNowMs: Int
    /// Goes up each time someone plays, pauses, seeks or moves to another title.
    public let version: Int
    public let changedBy: String?
    public let host: Bool
    public let members: [PartyMember]

    public init(code: String, titleId: String, title: String, showTitle: String? = nil, playing: Bool, positionMs: Int, positionNowMs: Int,
                version: Int, changedBy: String? = nil, host: Bool = false, members: [PartyMember] = []) {
        self.code = code; self.titleId = titleId; self.title = title; self.showTitle = showTitle; self.playing = playing
        self.positionMs = positionMs; self.positionNowMs = positionNowMs; self.version = version; self.changedBy = changedBy
        self.host = host; self.members = members
    }

    /// "Show: Episode", or the film's name.
    public var displayTitle: String { showTitle.map { "\($0): \(title)" } ?? title }
}

/// What a player in a party should do after hearing from it (the same rules as the web and Android).
public struct PartyStep: Equatable, Sendable {
    public var open: String?
    public var announce = false
    public var seekMs: Int?
    public var play: Bool?
    public init(open: String? = nil, announce: Bool = false, seekMs: Int? = nil, play: Bool? = nil) {
        self.open = open; self.announce = announce; self.seekMs = seekMs; self.play = play
    }
}

public enum PartySync {
    public static let jumpAfterCommandMs = 1000
    public static let jumpWhileDriftingMs = 3000

    /// `lastVersion`: the version this player last acted on (nil: just joined). `partyTitleBefore`:
    /// the title the party was on when this player last heard from it.
    public static func step(_ p: Party, titleId: String, positionMs: Int, paused: Bool, lastVersion: Int?, partyTitleBefore: String?, halfTripMs: Int = 0) -> PartyStep {
        if p.titleId != titleId {
            if partyTitleBefore == p.titleId && lastVersion == p.version { return PartyStep(announce: true) }
            return PartyStep(open: p.titleId)
        }
        let target = p.positionNowMs + (p.playing ? halfTripMs : 0)
        let drift = abs(positionMs - target)
        let fresh = lastVersion == nil || p.version != lastVersion
        var out = PartyStep()
        if fresh ? drift > jumpAfterCommandMs : (p.playing && drift > jumpWhileDriftingMs) { out.seekMs = target }
        if paused == p.playing { out.play = p.playing }
        return out
    }

    /// The code as typed or read out: letters and digits, upper case.
    public static func normalise(_ code: String) -> String {
        String(code.filter { $0.isLetter || $0.isNumber }).uppercased()
    }
}

/// What a quick look at the server found. The same rules are in every app.
public enum ServerState: Equatable, Sendable {
    case up, slow, down

    /// Anything but a proxy's 502/503/504 means Tachyon itself answered.
    public static func classify(status: Int) -> ServerState {
        status == 502 || status == 503 || status == 504 ? .down : .up
    }

    /// No answer: a timeout is slow, a refused or unreachable connection is down.
    public static func classify(error: Error) -> ServerState {
        (error as? URLError)?.code == .timedOut ? .slow : .down
    }

    public static let slowTitle = "Tachyon is slow to answer"
    public static func slowText(live: Bool, what: String, at: String) -> String {
        live
            ? "The server is busy right now, so \(what) is taking longer than usual. It isn't restarting. We keep trying and carry on by ourselves."
            : "The server is busy right now, so \(what) is taking longer than usual. It isn't restarting. We keep trying and carry on by ourselves from \(at)."
    }
}

public extension TachyonClient {
    /// When the server restarts for an update, if it's about to (unix seconds), from `/server/notice`.
    func restartNotice() async -> Int? {
        await serverNotice()?.restartAt
    }

    /// One look at `/health`: up, slow (no answer in 10 s) or down (refused or unreachable, or a
    /// proxy's 502/503/504, which is what a restart looks like).
    func probeServer() async -> ServerState {
        guard let u = url("/health") else { return .down }
        var r = URLRequest(url: u, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
        r.httpMethod = "GET"
        do {
            let (_, resp) = try await URLSession.shared.data(for: r)
            return ServerState.classify(status: (resp as? HTTPURLResponse)?.statusCode ?? 0)
        } catch {
            return ServerState.classify(error: error)
        }
    }

    /// Is Tachyon there? A refusal has to repeat 1.5 s later before it counts as a restart, and a
    /// timeout is `.slow`, never `.down`: a busy server isn't a restarting one.
    func serverState() async -> ServerState {
        let first = await probeServer()
        guard first == .down else { return first }
        try? await Task.sleep(nanoseconds: 1_500_000_000)
        return await probeServer()
    }

    func createParty(titleId: String, positionMs: Int, playing: Bool) async throws -> Party {
        struct B: Encodable { let titleId: String; let positionMs: Int; let playing: Bool }
        return try await post("/parties", body: B(titleId: titleId, positionMs: max(0, positionMs), playing: playing))
    }
    func party(code: String) async throws -> Party { try await get("/parties/\(PartySync.normalise(code))") }
    func partyBeat(code: String, positionMs: Int, buffering: Bool) async throws -> Party {
        struct B: Encodable { let positionMs: Int; let buffering: Bool }
        return try await post("/parties/\(code)/beat", body: B(positionMs: max(0, positionMs), buffering: buffering))
    }
    func partyControl(code: String, playing: Bool, positionMs: Int, titleId: String? = nil) async throws -> Party {
        struct B: Encodable { let playing: Bool; let positionMs: Int; let titleId: String? }
        return try await post("/parties/\(code)/control", body: B(playing: playing, positionMs: max(0, positionMs), titleId: titleId))
    }
    func createLiveParty(channelId: String) async throws -> Party {
        struct B: Encodable { let channelId: String }
        return try await post("/parties", body: B(channelId: channelId))
    }
    /// A Live TV party: move everyone to `channelId`.
    func partyChannel(code: String, channelId: String) async throws -> Party {
        struct B: Encodable { let channelId: String }
        return try await post("/parties/\(code)/control", body: B(channelId: channelId))
    }
    func leaveParty(code: String) async throws {
        _ = try await send("POST", "/parties/\(code)/leave", body: Data("{}".utf8))
    }
    /// The link a friend opens to join (the web app's /party page).
    func partyLink(code: String) -> URL? { webLink("/party/\(code)") }
    /// The web app's page for a live channel (to share).
    func liveChannelLink(id: String) -> URL? { webLink("/live/\(id)") }
    /// The web page of a film, show, album or book, for the Share button: opens the app on a phone or tablet that has it,
    /// the web app otherwise. An audiobook shares as `.book` with `audiobook: true` (the web app's `/listen/ID`).
    func shareLink(_ kind: TopShelfLink.SharedKind, id: String, audiobook: Bool = false) -> URL? {
        let route = kind == .book && audiobook ? "listen" : kind.rawValue
        guard !id.isEmpty, !id.contains("/"), let u = webLink("/\(route)/\(id)") else { return nil }
        return URL(string: u.absoluteString + "?from=share")
    }
    private func webLink(_ path: String) -> URL? {
        guard var comps = URLComponents(url: baseURL, resolvingAgainstBaseURL: false) else { return nil }
        var base = comps.path
        while base.hasSuffix("/") { base.removeLast() }
        comps.path = base + path
        comps.query = nil
        return comps.url
    }
}
