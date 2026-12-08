import Foundation

/// Opens the web reader with the app's session: `<server>/read/{id}#handoff=<token>&profile=<id>`.
/// The token rides in the URL fragment, which is never sent to the server or written to its logs.
/// Parsed by web/src/lib/handoff.ts.
public enum Handoff {
    private static let unreserved = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")

    static func encode(_ s: String) -> String {
        s.addingPercentEncoding(withAllowedCharacters: unreserved) ?? s
    }

    public static func fragment(token: String?, profileId: String?) -> String? {
        guard let token, !token.trimmingCharacters(in: .whitespaces).isEmpty else { return nil }
        var f = "handoff=" + encode(token)
        if let profileId, !profileId.isEmpty { f += "&profile=" + encode(profileId) }
        return f
    }

    public static func readerURL(base: URL, bookId: String, token: String?, profileId: String?) -> URL? {
        guard var comps = URLComponents(url: base, resolvingAgainstBaseURL: false) else { return nil }
        var path = comps.path
        while path.hasSuffix("/") { path.removeLast() }
        comps.path = path + "/read/" + bookId
        comps.query = nil
        comps.percentEncodedFragment = fragment(token: token, profileId: profileId)
        return comps.url
    }
}

extension TachyonClient {
    /// The web reader for a book, carrying this client's session in the URL fragment.
    public func readerSessionURL(bookId: String) -> URL? {
        Handoff.readerURL(base: baseURL, bookId: bookId, token: token, profileId: profileId)
    }
}
