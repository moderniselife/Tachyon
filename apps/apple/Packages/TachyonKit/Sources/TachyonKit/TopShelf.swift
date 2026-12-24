import Foundation
import Security

/// What the Apple TV top shelf extension needs to show the signed-in person's rows.
public struct TopShelfSession: Codable, Equatable, Sendable {
    public let server: String
    public let token: String
    public let profileId: String?

    public init(server: String, token: String, profileId: String?) {
        self.server = server
        self.token = token
        self.profileId = profileId
    }
}

/// Keeps the session in a Keychain group the app and its top shelf extension both belong to.
/// The group comes from the `TachyonSharedKeychainGroup` Info.plist key, so it carries the team prefix.
public enum TopShelfStore {
    static let service = "app.tachyon.topshelf"
    static let account = "session"

    public static var sharedGroup: String? {
        Bundle.main.object(forInfoDictionaryKey: "TachyonSharedKeychainGroup") as? String
    }

    private static func query(_ group: String?) -> [String: Any] {
        var q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        if let group, !group.isEmpty { q[kSecAttrAccessGroup as String] = group }
        return q
    }

    /// Saves the session, or removes it when `nil` (signed out). Returns whether the Keychain accepted it.
    @discardableResult
    public static func save(_ session: TopShelfSession?, accessGroup: String? = sharedGroup) -> Bool {
        SecItemDelete(query(accessGroup) as CFDictionary)
        guard let session, let data = try? JSONEncoder().encode(session) else { return true }
        var q = query(accessGroup)
        q[kSecValueData as String] = data
        q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        return SecItemAdd(q as CFDictionary, nil) == errSecSuccess
    }

    /// The extension's last word on what it showed (or why it showed nothing), for Settings.
    @discardableResult
    public static func saveReport(_ text: String, accessGroup: String? = sharedGroup) -> Bool {
        var q = query(accessGroup)
        q[kSecAttrAccount as String] = "report"
        SecItemDelete(q as CFDictionary)
        q[kSecValueData as String] = Data("\(ISO8601DateFormatter().string(from: Date())) \(text)".utf8)
        q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        return SecItemAdd(q as CFDictionary, nil) == errSecSuccess
    }

    public static func loadReport(accessGroup: String? = sharedGroup) -> String? {
        var q = query(accessGroup)
        q[kSecAttrAccount as String] = "report"
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let data = out as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    public static func load(accessGroup: String? = sharedGroup) -> TopShelfSession? {
        var q = query(accessGroup)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let data = out as? Data else { return nil }
        return try? JSONDecoder().decode(TopShelfSession.self, from: data)
    }
}

/// Links the top shelf opens the app with: `tachyon://title/{id}` and `tachyon://play/{id}`.
/// A `tachyon://` link into the app: the top shelf's `title/ID` and `play/ID`, and the web app's
/// "Open in app" and shared links, `party/CODE` (a watch party) and `live/ID` (a live channel).
public enum TopShelfLink: Equatable, Sendable {
    case title(String)
    case play(String)
    case party(String)
    case live(String)
    /// A film, show, album or book someone shared (`tachyon://title/ID?s=<server>`, also `album` and `book`);
    /// `server` is the address it lives on, when the link says.
    case shared(SharedKind, String, server: String?)

    public enum SharedKind: String, Sendable { case title, album, book }

    public static let scheme = "tachyon"

    public init?(url: URL) {
        guard url.scheme?.lowercased() == Self.scheme, let host = url.host?.lowercased() else { return nil }
        let id = url.pathComponents.filter { $0 != "/" }.first ?? ""
        guard !id.isEmpty else { return nil }
        switch host {
        case "title":
            if let s = Self.server(in: url) { self = .shared(.title, id, server: s) } else { self = .title(id) }
        case "album": self = .shared(.album, id, server: Self.server(in: url))
        case "book": self = .shared(.book, id, server: Self.server(in: url))
        case "play": self = .play(id)
        case "party":
            let code = PartySync.normalise(id)
            guard code.count == 6 else { return nil }
            self = .party(code)
        case "live": self = .live(id)
        default: return nil
        }
    }

    /// The `s=` address of a shared link (http or https only), without a trailing slash.
    static func server(in url: URL) -> String? {
        guard let s = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first(where: { $0.name == "s" })?.value else { return nil }
        let t = s.trimmingCharacters(in: .whitespaces)
        guard t.lowercased().hasPrefix("http://") || t.lowercased().hasPrefix("https://") else { return nil }
        var out = t
        while out.hasSuffix("/") { out.removeLast() }
        return out
    }

    /// Whether two server addresses are the same one (case and a trailing slash don't matter).
    public static func sameServer(_ a: String?, _ b: String?) -> Bool {
        func norm(_ s: String) -> String { var t = s.trimmingCharacters(in: .whitespaces).lowercased(); while t.hasSuffix("/") { t.removeLast() }; return t }
        guard let a, let b else { return false }
        return norm(a) == norm(b)
    }

    public var url: URL {
        var c = URLComponents()
        c.scheme = Self.scheme
        switch self {
        case .title(let id): c.host = "title"; c.path = "/" + id
        case .play(let id): c.host = "play"; c.path = "/" + id
        case .party(let code): c.host = "party"; c.path = "/" + code
        case .live(let id): c.host = "live"; c.path = "/" + id
        case .shared(let kind, let id, let server):
            c.host = kind.rawValue; c.path = "/" + id
            if let server { c.queryItems = [URLQueryItem(name: "s", value: server)] }
        }
        return c.url!
    }
}

/// One item on the top shelf, worked out from a home row card. Kept free of TVServices so it can be tested.
public struct TopShelfEntry: Equatable, Sendable {
    public let id: String
    public let title: String
    public let image1x: URL?
    public let image2x: URL?
    public let progress: Double?
    public let open: URL
    public let play: URL?
}

/// One titled row of the top shelf.
public struct TopShelfSectionModel: Equatable, Sendable {
    public let title: String
    public let entries: [TopShelfEntry]
}

public enum TopShelfBuilder {
    /// How many items each row holds; the top shelf shows only a screen or two of them.
    public static let perRow = 12

    /// "Continue watching" first, then the first "Recently added" row, each in landscape art.
    public static func sections(from home: HomeData, client: TachyonClient) -> [TopShelfSectionModel] {
        var out: [TopShelfSectionModel] = []
        if let row = home.rows.first(where: { $0.id == "continue" }) {
            let entries = row.items.prefix(perRow).map { entry(for: $0, client: client) }
            if !entries.isEmpty { out.append(TopShelfSectionModel(title: row.title, entries: Array(entries))) }
        }
        if let row = home.rows.first(where: { $0.id.hasPrefix("recently-added") }) {
            let entries = row.items.prefix(perRow).map { entry(for: $0, client: client) }
            if !entries.isEmpty { out.append(TopShelfSectionModel(title: row.title, entries: Array(entries))) }
        }
        return out
    }

    static func entry(for card: MediaCard, client: TachyonClient) -> TopShelfEntry {
        let art: String?
        let title: String
        if let e = card.episode {
            art = e.art.thumb ?? e.art.backdrop ?? e.art.poster
            title = e.code.isEmpty ? e.showTitle : "\(e.showTitle) · \(e.code)"
        } else {
            art = card.art.backdrop ?? card.art.thumb ?? card.art.poster
            title = card.title
        }
        let progress = card.progress.flatMap { $0 > 0 && $0 < 1 ? $0 : nil }
        return TopShelfEntry(
            id: card.id,
            title: title,
            image1x: client.mediaURL(art, width: 640),
            image2x: client.mediaURL(art, width: 1280),
            progress: progress,
            open: TopShelfLink.title(card.id).url,
            play: card.playable ? TopShelfLink.play(card.id).url : nil
        )
    }
}
