import Foundation

/// An invite to a server: `https://<landing>/join#s=<server URL>&c=<code>&n=<server name>` (the link an admin
/// sends), or the `tachyon://join?s=..&c=..&n=..` the landing page opens the app with.
public struct InviteLink: Hashable, Identifiable, Sendable {
    public let server: String
    public let code: String
    public let name: String
    public var id: String { server + "|" + code }

    /// The server's address to show: host and port only (no scheme, credentials, path or code).
    public var address: String {
        var s = server
        if let r = s.range(of: "://") { s = String(s[r.upperBound...]) }
        if let e = s.firstIndex(where: { "/?#".contains($0) }) { s = String(s[..<e]) }
        if let at = s.lastIndex(of: "@") { s = String(s[s.index(after: at)...]) }
        return s
    }

    /// ONE place to change when the landing domain is settled (also the `applinks:` entry in
    /// Signing/Tachyon-iOS.entitlements; see landing/README.md).
    public static let landingHost = "join.tachyon.mojolayers.com"

    public init(server: String, code: String, name: String) {
        self.server = server
        self.code = code
        self.name = name
    }

    /// The invite in a link or in text from the clipboard; nil when it isn't one.
    public static func parse(_ text: String?) -> InviteLink? {
        let t = (text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let params: Substring
        let lower = t.lowercased()
        if lower.hasPrefix("tachyon://join") {
            guard let q = t.firstIndex(of: "?") else { return nil }
            params = t[t.index(after: q)...].split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false).first ?? ""
        } else if lower.hasPrefix("https://\(landingHost)/"), let h = t.firstIndex(of: "#") {
            params = t[t.index(after: h)...]
        } else {
            return nil
        }
        var map: [String: String] = [:]
        for kv in params.split(separator: "&") {
            guard let eq = kv.firstIndex(of: "="), eq != kv.startIndex else { continue }
            let key = String(kv[..<eq])
            let raw = String(kv[kv.index(after: eq)...]).replacingOccurrences(of: "+", with: " ")
            map[key] = raw.removingPercentEncoding ?? ""
        }
        var server = (map["s"] ?? "").trimmingCharacters(in: .whitespaces)
        while server.hasSuffix("/") { server.removeLast() }
        let code = (map["c"] ?? "").trimmingCharacters(in: .whitespaces).uppercased()
        let slashes = server.lowercased().hasPrefix("https://") || server.lowercased().hasPrefix("http://")
        guard slashes, URL(string: server)?.host != nil,
              (4...32).contains(code.count), code.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber) }) else { return nil }
        let name = (map["n"] ?? "").trimmingCharacters(in: .whitespaces)
        return InviteLink(server: server, code: code, name: name.isEmpty ? "a Tachyon server" : name)
    }
}

/// What `GET /auth/invite/{code}` says about a usable invite.
public struct InviteInfo: Decodable, Sendable {
    public let valid: Bool
    public let serverName: String?
}
