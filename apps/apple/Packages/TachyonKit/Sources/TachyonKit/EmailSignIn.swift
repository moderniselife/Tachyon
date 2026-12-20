import Foundation

/// "Email me a sign-in link" (docs/api.md, "Email sign-in").

/// A sign-in link opened in the app: `tachyon://signin?s=<server URL>&t=<token>` (the web page behind the link in
/// the email has an "Open the Tachyon app instead" button that makes it).
public struct EmailSignInLink: Hashable, Identifiable, Sendable {
    public let server: String
    public let token: String
    public var id: String { token }

    public init(server: String, token: String) {
        self.server = server
        self.token = token
    }

    public static func parse(_ text: String) -> EmailSignInLink? {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard t.lowercased().hasPrefix("tachyon://signin") else { return nil }
        let query = t.split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false).dropFirst().first.map(String.init) ?? ""
        var map: [String: String] = [:]
        for kv in query.split(separator: "#").first.map(String.init)?.split(separator: "&") ?? [] {
            guard let eq = kv.firstIndex(of: "="), eq != kv.startIndex else { continue }
            map[String(kv[..<eq])] = String(kv[kv.index(after: eq)...]).replacingOccurrences(of: "+", with: " ").removingPercentEncoding ?? ""
        }
        var server = (map["s"] ?? "").trimmingCharacters(in: .whitespaces)
        while server.hasSuffix("/") { server.removeLast() }
        let token = (map["t"] ?? "").trimmingCharacters(in: .whitespaces)
        let httpOK = (server.lowercased().hasPrefix("http://") || server.lowercased().hasPrefix("https://")) && URL(string: server)?.host != nil
        let tokenOK = (16...128).contains(token.count) && token.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber) }
        guard httpOK, tokenOK else { return nil }
        return EmailSignInLink(server: server, token: token)
    }
}

/// This account's email (Settings > Email): `GET /me/email`.
public struct MyEmail: Decodable, Equatable, Sendable {
    public let email: String?
    public let confirmed: Bool
    public let pending: String?
    public let signInEnabled: Bool

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        email = try c.decodeIfPresent(String.self, forKey: .email)
        confirmed = try c.decodeIfPresent(Bool.self, forKey: .confirmed) ?? false
        pending = try c.decodeIfPresent(String.self, forKey: .pending)
        signInEnabled = try c.decodeIfPresent(Bool.self, forKey: .signInEnabled) ?? false
    }
    private enum CodingKeys: String, CodingKey { case email, confirmed, pending, signInEnabled }
}

/// The sign-in relay's page for a TV: a phone with no Tachyon app types an email there. The TV's code goes after the "#",
/// which no server is ever sent.
public func relayTvLink(relayUrl: String, code: String) -> String {
    var base = relayUrl
    while base.hasSuffix("/") { base.removeLast() }
    return base + "/tv#c=" + PairLink.normalise(code)
}

public extension TachyonClient {
    /// The relay's address when this server offers email sign-in through one (for a TV's second QR code).
    func emailRelayUrl() async -> String? {
        struct Status: Decodable { let enabled: Bool; let relayUrl: String? }
        guard let s = try? await get("/auth/email") as Status, s.enabled, let r = s.relayUrl, !r.isEmpty else { return nil }
        return r
    }

    func myEmail() async throws -> MyEmail { try await get("/me/email") }

    /// Mails a confirmation link to `email`; it counts once the link is opened.
    func setMyEmail(_ email: String) async throws -> MyEmail {
        struct Body: Encodable { let email: String }
        return try decode(try await send("PUT", "/me/email", body: try JSONEncoder().encode(Body(email: email.trimmingCharacters(in: .whitespaces)))))
    }

    func clearMyEmail() async throws { _ = try await send("DELETE", "/me/email") }

    /// Does this server offer "Email me a sign-in link"? False when it does not answer.
    func emailEnabled() async -> Bool {
        struct Status: Decodable { let enabled: Bool }
        return ((try? await get("/auth/email") as Status)?.enabled) ?? false
    }

    /// Asks the server to mail a sign-in link. `pairCode`: a TV's code, so opening the link signs the TV in as well.
    /// The answer is the same whether or not the address has an account.
    func emailLink(email: String, pairCode: String? = nil) async throws {
        struct Body: Encodable { let email: String; let pairCode: String? }
        struct Reply: Decodable { let ok: Bool }
        _ = try await post("/auth/email/link", body: Body(email: email.trimmingCharacters(in: .whitespaces), pairCode: pairCode)) as Reply
    }

    /// Uses a sign-in link's token (once). `code`: the authenticator code, for an account with two-step sign-in
    /// (the server answers `two_factor_required` until it is sent).
    func emailRedeem(token: String, code: String? = nil) async throws -> LoginResponse {
        struct Body: Encodable { let token: String; let code: String? }
        let c = code?.trimmingCharacters(in: .whitespaces)
        return try await post("/auth/email/redeem", body: Body(token: token, code: (c?.isEmpty ?? true) ? nil : c))
    }
}
