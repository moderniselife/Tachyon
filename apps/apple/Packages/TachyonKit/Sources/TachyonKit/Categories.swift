import Foundation

// Categories (docs/api.md "Categories and New & Hot"): the sheet, a page per category, what Home
// says about its rows (a line, a category, card labels, a title to request), the mood tiles,
// the weekend band, and New & Hot's For you. Every field is read with decodeIfPresent where a
// server could leave it out, so older servers keep working.

public struct CategoryRef: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let count: Int
    /// There may be sub-categories to drill into (`categoryTree`). Older servers leave it out.
    public let hasChildren: Bool

    public init(id: String, name: String, count: Int, hasChildren: Bool = false) {
        self.id = id
        self.name = name
        self.count = count
        self.hasChildren = hasChildren
    }

    private enum CodingKeys: String, CodingKey { case id, name, count, hasChildren }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        count = try c.decodeIfPresent(Int.self, forKey: .count) ?? 0
        hasChildren = try c.decodeIfPresent(Bool.self, forKey: .hasChildren) ?? false
    }
}

/// One node of the category tree (`GET /categories/tree`). Ids are dotted paths (`thrillers.kw-heist`): a node's
/// titles are the ones in all of its parts, so ticking a parent includes everything under it.
public struct TreeNode: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let count: Int
    public let hasChildren: Bool
    /// What it sits under, outermost first (search results).
    public let path: [String]
    public let hidden: Bool
    /// Something above it is hidden, so it is too.
    public let hiddenAbove: Bool

    public var ref: CategoryRef { CategoryRef(id: id, name: name, count: count, hasChildren: hasChildren) }

    private enum CodingKeys: String, CodingKey { case id, name, count, hasChildren, path, hidden, hiddenAbove }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        count = try c.decodeIfPresent(Int.self, forKey: .count) ?? 0
        hasChildren = try c.decodeIfPresent(Bool.self, forKey: .hasChildren) ?? false
        path = try c.decodeIfPresent([String].self, forKey: .path) ?? []
        hidden = try c.decodeIfPresent(Bool.self, forKey: .hidden) ?? false
        hiddenAbove = try c.decodeIfPresent(Bool.self, forKey: .hiddenAbove) ?? false
    }
}

public struct TreeCrumb: Decodable, Hashable, Sendable {
    public let id: String
    public let name: String
}

public struct TreeParent: Decodable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let count: Int
    public let path: [TreeCrumb]

    private enum CodingKeys: String, CodingKey { case id, name, count, path }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        count = try c.decodeIfPresent(Int.self, forKey: .count) ?? 0
        path = try c.decodeIfPresent([TreeCrumb].self, forKey: .path) ?? []
    }
}

/// A level of the tree: what is under a group or a node, a page at a time.
public struct TreeLevel: Decodable, Sendable {
    public let parent: TreeParent?
    public let items: [TreeNode]
    public let nextCursor: String?

    private enum CodingKeys: String, CodingKey { case parent, items, nextCursor }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        parent = try c.decodeIfPresent(TreeParent.self, forKey: .parent)
        items = try c.decodeIfPresent([TreeNode].self, forKey: .items) ?? []
        nextCursor = try c.decodeIfPresent(String.self, forKey: .nextCursor)
    }
}

public struct CategoryGroup: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let items: [CategoryRef]

    public init(id: String, name: String, items: [CategoryRef]) {
        self.id = id
        self.name = name
        self.items = items
    }
}

struct CategoryGroups: Decodable { let groups: [CategoryGroup] }

/// A category a profile may hide (Settings > Hide categories), and whether it has.
public struct HideRow: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let group: String
    public let hidden: Bool

    public init(id: String, name: String, group: String, hidden: Bool) {
        self.id = id
        self.name = name
        self.group = group
        self.hidden = hidden
    }
}

struct HideRows: Decodable { let categories: [HideRow] }

public enum CategoryPills {
    /// The groups worth a pill on Films, Shows and Search: genres, moods and where it's from.
    public static let groups: Set<String> = ["genres", "moods", "madeIn"]

    public static func pills(_ groups: [CategoryGroup]) -> [CategoryRef] {
        groups.filter { Self.groups.contains($0.id) }.flatMap(\.items)
    }

    /// Add or take away one id, keeping the order they were picked in.
    public static func toggled(_ list: [String], _ id: String) -> [String] {
        list.contains(id) ? list.filter { $0 != id } : list + [id]
    }

    /// The picked ones first, then the rest in the server's order.
    public static func ordered(_ pills: [CategoryRef], selected: [String]) -> [CategoryRef] {
        let picked = selected.map { id in pills.first { $0.id == id } ?? CategoryRef(id: id, name: id, count: 0) }
        return picked + pills.filter { !selected.contains($0.id) }
    }
}

public struct CategoryPage: Decodable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let description: String
    public let libraryCount: Int
    public let requestCount: Int?
    /// "shows" or "movies" when the category is one kind (no All / Shows / Movies switch).
    public let only: String?
    public let narrow: [CategoryRef]
    public let items: [TitleCard]
    public let nextCursor: String?
    public let toRequest: [RequestSuggestion]

    enum CodingKeys: String, CodingKey { case id, name, description, libraryCount, requestCount, only, narrow, items, nextCursor, toRequest }

    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        description = try c.decodeIfPresent(String.self, forKey: .description) ?? ""
        libraryCount = try c.decodeIfPresent(Int.self, forKey: .libraryCount) ?? 0
        requestCount = try c.decodeIfPresent(Int.self, forKey: .requestCount)
        only = try c.decodeIfPresent(String.self, forKey: .only)
        narrow = try c.decodeIfPresent([CategoryRef].self, forKey: .narrow) ?? []
        items = try c.decodeIfPresent([TitleCard].self, forKey: .items) ?? []
        nextCursor = try c.decodeIfPresent(String.self, forKey: .nextCursor)
        toRequest = try c.decodeIfPresent([RequestSuggestion].self, forKey: .toRequest) ?? []
    }
}

/// What Home says about one of its rows (`HomeData.about[row.id]`).
public struct RowAbout: Decodable, Hashable, Sendable {
    public let subtitle: String?
    public let category: String?
    /// Card id → a short label ("84 min", "New episodes").
    public let tags: [String: String]
    /// Shown after the third card, marked Request.
    public let requests: [RequestSuggestion]

    enum CodingKeys: String, CodingKey { case subtitle, category, tags, requests }

    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        subtitle = try c.decodeIfPresent(String.self, forKey: .subtitle)
        category = try c.decodeIfPresent(String.self, forKey: .category)
        tags = try c.decodeIfPresent([String: String].self, forKey: .tags) ?? [:]
        requests = try c.decodeIfPresent([RequestSuggestion].self, forKey: .requests) ?? []
    }
}

public struct MoodTile: Decodable, Hashable, Identifiable, Sendable {
    public let category: String
    public let name: String
    /// #RRGGBB.
    public let color: String
    public let art: Art?
    public var id: String { category }
}

public struct Moods: Decodable, Hashable, Sendable {
    /// The row the tiles come after.
    public let after: String
    public let title: String
    public let tiles: [MoodTile]
}

/// A collection shown big ("Watch in one weekend").
public struct Band: Decodable, Hashable, Sendable {
    public let after: String
    public let eyebrow: String
    public let title: String
    public let subtitle: String
    public let category: String
    public let backdrop: String?
    public let items: [TitleCard]
    /// Card id → "8 episodes · 7 h".
    public let details: [String: String]
}

// MARK: New & Hot: For you

public struct NewHotChip: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
}

public struct ComingItem: Decodable, Hashable, Identifiable, Sendable {
    /// YYYY-MM-DD.
    public let date: String
    public let title: String
    public let reason: String
    public let tags: String
    public let backdrop: String?
    public let titleId: String?
    public let mediaType: String
    public let tmdbId: Int?
    /// remind, listed, request, requested or none.
    public let action: String
    public var id: String { "\(date)-\(title)" }
}

public struct TopEntry: Decodable, Hashable, Identifiable, Sendable {
    public let rank: Int
    public let item: ChartItem
    /// library, requested or none.
    public let status: String
    public let detail: String
    public var id: String { "\(item.mediaType)-\(item.tmdbId)" }
}

public struct TopList: Decodable, Hashable, Sendable {
    public let title: String
    public let subtitle: String
    public let items: [TopEntry]
}

public struct WatchingHere: Decodable, Hashable, Identifiable, Sendable {
    public let card: TitleCard
    public let people: Int
    public var id: String { card.id }
}

public struct ArrivedItem: Decodable, Hashable, Identifiable, Sendable {
    public let card: TitleCard
    public let tag: String
    public var id: String { card.id }
}

public struct NewHotForYou: Decodable, Hashable, Sendable {
    public let region: String
    public let regionName: String
    public let chips: [NewHotChip]
    public let chip: String
    public let coming: [ComingItem]
    /// "Coming this week", "Coming up for you" (a month ahead when this week has little) or
    /// "Coming soon". Older servers leave them out.
    public let comingTitle: String?
    public let comingSubtitle: String?
    public let top: TopList?
    public let watching: [WatchingHere]
    public let arrived: [ArrivedItem]
}

public enum CategoryText {
    /// A category page's line under a poster: "Series · 2024", "Film · 2023".
    public static func kindYear(_ t: TitleCard) -> String {
        let kind: String? = t.kind == .show ? "Series" : (t.kind == .movie ? "Film" : nil)
        return [kind, t.year.map(String.init)].compactMap { $0 }.joined(separator: " \u{00B7} ")
    }

    /// The line under a category's name: "Crews and vaults. 6,311 in your library, 7,122 more you can ask for."
    public static func pageLine(_ p: CategoryPage) -> String {
        let f = NumberFormatter()
        f.numberStyle = .decimal
        f.locale = Locale(identifier: "en_US")
        let n = { (i: Int) in f.string(from: NSNumber(value: i)) ?? String(i) }
        let asks = p.requestCount ?? 0
        let more = asks > 0 && !p.toRequest.isEmpty ? ", \(n(asks)) more you can ask for" : ""
        return "\(p.description) \(n(p.libraryCount)) in your library\(more).".trimmingCharacters(in: .whitespaces)
    }

    /// "1.2K" for 1,234.
    public static func shortCount(_ n: Int) -> String {
        if n < 1000 { return String(n) }
        let k = Double(n) / 1000
        return k >= 10 ? "\(Int(k.rounded()))K" : String(format: "%.1fK", (k * 10).rounded() / 10)
    }

    /// "THU" and "18" for a YYYY-MM-DD date.
    public static func dayParts(_ date: String) -> (dow: String, day: String) {
        let f = DateFormatter()
        f.dateFormat = "yyyy-MM-dd"
        f.locale = Locale(identifier: "en_US_POSIX")
        guard let d = f.date(from: date) else { return ("", "") }
        let w = DateFormatter()
        w.dateFormat = "EEE"
        let cal = Calendar.current
        return (w.string(from: d).uppercased(), String(cal.component(.day, from: d)))
    }
}

public extension TachyonClient {
    /// kind: all, shows or movies.
    func categories(kind: String = "all") async throws -> [CategoryGroup] {
        let r: CategoryGroups = try await get("/categories", query: ["kind": kind])
        return r.groups
    }

    /// A group (`topics`, `decades`...) or a node of the category tree: what is under it.
    func categoryTree(parent: String, kind: String = "all", cursor: String? = nil, limit: Int = 60) async throws -> TreeLevel {
        try await get("/categories/tree", query: ["parent": parent, "kind": kind, "cursor": cursor, "limit": String(limit)])
    }

    /// Names containing `q` at every level of the tree.
    func categorySearch(_ q: String, kind: String = "all") async throws -> [TreeNode] {
        let l: TreeLevel = try await get("/categories/tree", query: ["q": q, "kind": kind, "limit": "40"])
        return l.items
    }

    /// What a picked category id is called, with what it sits under: "Thrillers > Heist".
    func categoryName(_ id: String) async throws -> String {
        let l = try await categoryTree(parent: id, limit: 1)
        guard let p = l.parent else { return id }
        return (p.path.map(\.name) + [p.name]).joined(separator: " > ")
    }

    func hiddenCategories() async throws -> [HideRow] {
        let r: HideRows = try await get("/categories/hidden")
        return r.categories
    }

    /// Replaces the profile's hide list; answers with every category and which are hidden.
    func setHiddenCategories(_ ids: [String]) async throws -> [HideRow] {
        struct Body: Encodable { let ids: [String] }
        let r: HideRows = try decode(try await send("PUT", "/categories/hidden", body: try JSONEncoder().encode(Body(ids: ids))))
        return r.categories
    }

    func category(_ id: String, kind: String = "all", with chip: String? = nil, sort: String = "best", limit: Int = 24, cursor: String? = nil) async throws -> CategoryPage {
        try await get("/categories/\(id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id)",
                      query: ["kind": kind, "with": chip, "sort": sort, "limit": String(limit), "cursor": cursor])
    }

    /// New & Hot's For you (days 7) or Coming soon (days 60), filtered by a chip.
    func newHot(chip: String = "all", region: String? = nil, days: Int = 7) async throws -> NewHotForYou {
        try await get("/new-hot", query: ["chip": chip, "region": region, "days": String(days)])
    }
}
