import Foundation

public enum ServerList {
    /// What a server is called in lists: its address without the scheme.
    public static func label(_ url: String) -> String {
        var s = url
        for p in ["https://", "http://"] where s.lowercased().hasPrefix(p) { s.removeFirst(p.count) }
        while s.hasSuffix("/") { s.removeLast() }
        return s
    }
}
