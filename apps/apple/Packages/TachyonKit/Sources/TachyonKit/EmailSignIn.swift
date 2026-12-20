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

public extension TachyonClient {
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
