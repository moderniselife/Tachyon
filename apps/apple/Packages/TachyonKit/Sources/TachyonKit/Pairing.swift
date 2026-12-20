import Foundation

/// A phone signs in the TV (docs/api.md, "Signing in a TV from a phone"). The TV asks the server for a short
/// code and shows it with a QR code; a signed-in phone approves it and the server makes a session for the TV.

/// A code for a TV to show. `secret` stays on the TV: it is what lets it ask for the answer.
public struct PairStart: Decodable, Sendable {
    public let code: String
    public let secret: String
    public let expiresIn: Int
}

/// The TV asking whether a phone said yes: `pending`, or once `approved` with the sign-in made for this TV.
public struct PairPoll: Decodable, Sendable {
    public let status: String
    public let login: LoginResponse?
}

public struct PairInfo: Decodable, Sendable {
    public let valid: Bool
    public let device: String
}

public struct PairApproved: Decodable, Sendable {
    public let ok: Bool
    public let device: String
}

/// What a TV's sign-in QR code holds, `tachyon://pair?s=<server URL>&c=<code>` (or the web app's `<server>/pair?c=<code>`),
/// or a code typed by hand (no server then).
public struct PairLink: Hashable, Identifiable, Sendable {
    public let code: String
    public let server: String?
    public var id: String { code }

    public init(code: String, server: String?) {
        self.code = code
        self.server = server
    }

    /// Letters and digits only, upper case: "ab2-c3d" is "AB2C3D".
    public static func normalise(_ text: String) -> String {
        String(text.unicodeScalars.filter { $0.isASCII && (CharacterSet.alphanumerics.contains($0)) }.map(Character.init)).uppercased()
    }

    public static func isCode(_ text: String) -> Bool {
        let c = normalise(text)
        return c.count == 6 && c.allSatisfy { "ABCDEFGHJKMNPQRSTUVWXYZ23456789".contains($0) }
    }

    /// The text a TV puts in its QR code.
    public static func link(server: String, code: String) -> String {
        var allowed = CharacterSet.alphanumerics
        allowed.insert(charactersIn: "-._~")
        return "tachyon://pair?s=\(server.addingPercentEncoding(withAllowedCharacters: allowed) ?? server)&c=\(code)"
    }

    /// True when the link is for `here` (or names no server).
    public func isFor(_ here: String?) -> Bool {
        guard let server, let here else { return true }
        func trim(_ s: String) -> String { var s = s.lowercased(); while s.hasSuffix("/") { s.removeLast() }; return s }
        return trim(server) == trim(here)
    }

    /// A scanned link or a typed code; nil when it is neither.
    public static func parse(_ text: String?) -> PairLink? {
        let t = (text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if t.isEmpty { return nil }
        if isCode(t) { return PairLink(code: normalise(t), server: nil) }
        let lower = t.lowercased()
        let params: Substring
        var origin: String?
        if lower.hasPrefix("tachyon://pair") {
            guard let q = t.firstIndex(of: "?") else { return nil }
            params = t[t.index(after: q)...].split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false).first ?? ""
        } else if lower.hasPrefix("http://") || lower.hasPrefix("https://"), let u = URL(string: t), let host = u.host,
                  u.path.trimmingCharacters(in: CharacterSet(charactersIn: "/")).lowercased() == "pair" {
            origin = "\(u.scheme ?? "http")://\(host)\(u.port.map { ":\($0)" } ?? "")"
            params = Substring(u.query ?? "")
        } else {
            return nil
        }
        var map: [String: String] = [:]
        for kv in params.split(separator: "&") {
            guard let eq = kv.firstIndex(of: "="), eq != kv.startIndex else { continue }
            let raw = String(kv[kv.index(after: eq)...]).replacingOccurrences(of: "+", with: " ")
            map[String(kv[..<eq])] = raw.removingPercentEncoding ?? ""
        }
        let code = normalise(map["c"] ?? "")
        guard isCode(code) else { return nil }
        var server = (origin ?? map["s"] ?? "").trimmingCharacters(in: .whitespaces)
        while server.hasSuffix("/") { server.removeLast() }
        // a server that is not http(s) is dropped, not trusted
        let ok = (server.lowercased().hasPrefix("http://") || server.lowercased().hasPrefix("https://")) && URL(string: server)?.host != nil
        return PairLink(code: code, server: ok ? server : nil)
    }
}

public extension TachyonClient {
    /// The TV: a code to show. Make the client with the server's address and no token. `clientName` is what the phone
    /// is asked about ("Sign in Apple TV as ...?") and what the session is called under the person's devices.
    func pairStart(clientName: String) async throws -> PairStart {
        struct Empty: Encodable {}
        return try await post("/auth/pair/start", body: Empty(), headers: ["X-Tachyon-Client": clientName])
    }

    /// The TV: has a phone said yes? Answered once; a 404 means the code ran out.
    func pairPoll(code: String, secret: String) async throws -> PairPoll {
        try await get("/auth/pair/\(Self.segment(code))", query: ["secret": secret])
    }

    /// The phone: who is waiting behind this code (a 404 for a wrong or old code).
    func pairInfo(code: String) async throws -> PairInfo {
        try await get("/auth/pair/\(Self.segment(code))/info")
    }

    /// The phone says yes: the server makes a session of its own for the TV.
    func pairApprove(code: String) async throws -> PairApproved {
        struct Body: Encodable { let code: String }
        return try await post("/auth/pair", body: Body(code: code))
    }
}
