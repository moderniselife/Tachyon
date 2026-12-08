import Foundation

public enum ServerAddress {
    /// Turns what a person typed ("nas.local:8080", "http://10.0.0.5/", "https://x.y/api/v1") into a base URL.
    public static func normalize(_ input: String) -> URL? {
        var text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { return nil }
        if !text.contains("://") { text = "http://" + text }
        guard var comps = URLComponents(string: text), let host = comps.host, !host.isEmpty else { return nil }
        guard comps.scheme == "http" || comps.scheme == "https" else { return nil }
        var path = comps.path
        if path.hasSuffix("/") { path.removeLast() }
        if path.hasSuffix("/api/v1") { path.removeLast("/api/v1".count) }
        while path.hasSuffix("/") { path.removeLast() }
        comps.path = path
        comps.query = nil
        comps.fragment = nil
        return comps.url
    }
}
