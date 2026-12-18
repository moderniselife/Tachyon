import Foundation

/// A run of description text with one style; "\n" is a line break. `href` is an http(s) address.
public struct RichSpan: Decodable, Hashable, Sendable {
    public let text: String
    public let bold: Bool
    public let italic: Bool
    public let href: String?

    public init(text: String, bold: Bool = false, italic: Bool = false, href: String? = nil) {
        self.text = text
        self.bold = bold
        self.italic = italic
        self.href = href
    }

    private enum Keys: String, CodingKey { case text, bold, italic, href }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        text = try c.decodeIfPresent(String.self, forKey: .text) ?? ""
        bold = try c.decodeIfPresent(Bool.self, forKey: .bold) ?? false
        italic = try c.decodeIfPresent(Bool.self, forKey: .italic) ?? false
        href = try c.decodeIfPresent(String.self, forKey: .href)
    }
}

/// A description's structure from the server (docs/api.md, "Rich text"): never HTML.
/// `type` is paragraph, heading, quote or list; a type from a newer server still decodes (and is
/// drawn as a paragraph).
public struct RichBlock: Decodable, Hashable, Sendable {
    public let type: String
    public let level: Int
    public let ordered: Bool
    public let start: Int
    public let spans: [RichSpan]
    public let items: [[RichSpan]]

    public init(type: String, level: Int = 0, ordered: Bool = false, start: Int = 1, spans: [RichSpan] = [], items: [[RichSpan]] = []) {
        self.type = type
        self.level = level
        self.ordered = ordered
        self.start = start
        self.spans = spans
        self.items = items
    }

    private enum Keys: String, CodingKey { case type, level, ordered, start, spans, items }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        type = try c.decodeIfPresent(String.self, forKey: .type) ?? "paragraph"
        level = try c.decodeIfPresent(Int.self, forKey: .level) ?? 0
        ordered = try c.decodeIfPresent(Bool.self, forKey: .ordered) ?? false
        start = try c.decodeIfPresent(Int.self, forKey: .start) ?? 1
        spans = try c.decodeIfPresent([RichSpan].self, forKey: .spans) ?? []
        items = try c.decodeIfPresent([[RichSpan]].self, forKey: .items) ?? []
    }
}

public enum RichText {
    /// The address if it is safe to open from a description: http or https with a host, nothing else.
    public static func safeLink(_ s: String?) -> URL? {
        guard let s, !s.isEmpty, s.utf8.count <= 2048 else { return nil }
        for u in s.unicodeScalars {
            if u.value < 0x20 || u.value == 0x7f || CharacterSet.whitespacesAndNewlines.contains(u) || "<>\"\\`".unicodeScalars.contains(u) { return nil }
        }
        let lower = s.lowercased()
        let rest: Substring
        if lower.hasPrefix("https://") { rest = s.dropFirst(8) } else if lower.hasPrefix("http://") { rest = s.dropFirst(7) } else { return nil }
        let host = rest.prefix { $0 != "/" && $0 != "?" && $0 != "#" }
        guard let first = host.first, !host.contains("@"), first.isLetter || first.isNumber || first == "[" else { return nil }
        guard let url = URL(string: s), let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" else { return nil }
        return url
    }

    /// The spans of one paragraph, item or quote as styled text (bold and italic as presentation
    /// intents). Safe links carry `.link`; a bad address keeps its text and loses the link.
    public static func attributed(_ spans: [RichSpan]) -> AttributedString {
        var out = AttributedString()
        for s in spans where !s.text.isEmpty {
            var a = AttributedString(s.text)
            var intent: InlinePresentationIntent = []
            if s.bold { intent.insert(.stronglyEmphasized) }
            if s.italic { intent.insert(.emphasized) }
            if !intent.isEmpty { a.inlinePresentationIntent = intent }
            if let url = safeLink(s.href) { a.link = url }
            out.append(a)
        }
        return out
    }

    /// Every distinct safe link in the blocks, in order.
    public static func links(_ blocks: [RichBlock]?, max: Int = 6) -> [URL] {
        var seen = Set<URL>()
        var out: [URL] = []
        for b in blocks ?? [] {
            for s in b.spans + b.items.flatMap({ $0 }) {
                if let u = safeLink(s.href), !seen.contains(u), out.count < max {
                    seen.insert(u)
                    out.append(u)
                }
            }
        }
        return out
    }
}
