import Foundation
#if canImport(Compression)
import Compression
#endif

// An EPUB for the built-in reader: the zip is read in place (no unpacking to disk), the package
// file gives the chapters in reading order and the contents list.

/// A zip archive held in memory; files are inflated when asked for.
public struct ZipArchive: Sendable {
    struct Entry: Sendable {
        let method: UInt16
        let compressedSize: Int
        let size: Int
        let offset: Int
    }

    private let data: Data
    private let entries: [String: Entry]

    public enum ZipError: Error { case notAZip, unsupported }

    public init(data: Data) throws {
        self.data = data
        // end of central directory record: the last 22+ bytes, found by its signature
        guard data.count >= 22 else { throw ZipError.notAZip }
        var eocd = -1
        var i = data.count - 22
        let lowest = max(0, data.count - 22 - 65_535)
        while i >= lowest {
            if Self.u32(data, i) == 0x0605_4B50 { eocd = i; break }
            i -= 1
        }
        guard eocd >= 0 else { throw ZipError.notAZip }
        let count = Int(Self.u16(data, eocd + 10))
        var p = Int(Self.u32(data, eocd + 16))
        var found: [String: Entry] = [:]
        for _ in 0..<count {
            guard p + 46 <= data.count, Self.u32(data, p) == 0x0201_4B50 else { throw ZipError.notAZip }
            let method = Self.u16(data, p + 10)
            let csize = Int(Self.u32(data, p + 20))
            let usize = Int(Self.u32(data, p + 24))
            let nameLen = Int(Self.u16(data, p + 28))
            let extraLen = Int(Self.u16(data, p + 30))
            let commentLen = Int(Self.u16(data, p + 32))
            let offset = Int(Self.u32(data, p + 42))
            guard p + 46 + nameLen <= data.count else { throw ZipError.notAZip }
            let name = String(decoding: data[(p + 46)..<(p + 46 + nameLen)], as: UTF8.self)
            found[name] = Entry(method: method, compressedSize: csize, size: usize, offset: offset)
            p += 46 + nameLen + extraLen + commentLen
        }
        entries = found
    }

    public func contains(_ name: String) -> Bool { entries[name] != nil }

    /// The file's bytes, or nil when it is not in the archive (or cannot be inflated).
    public func read(_ name: String) -> Data? {
        guard let e = entries[name] ?? entries[name.removingPercentEncoding ?? name] else { return nil }
        let h = e.offset
        guard h + 30 <= data.count, Self.u32(data, h) == 0x0403_4B50 else { return nil }
        let start = h + 30 + Int(Self.u16(data, h + 26)) + Int(Self.u16(data, h + 28))
        guard start + e.compressedSize <= data.count else { return nil }
        let raw = data[start..<(start + e.compressedSize)]
        switch e.method {
        case 0:
            return Data(raw)
        case 8:
            return Self.inflate(Data(raw), size: e.size)
        default:
            return nil
        }
    }

    private static func inflate(_ raw: Data, size: Int) -> Data? {
        #if canImport(Compression)
        if size == 0 { return Data() }
        var out = Data(count: size)
        let n = out.withUnsafeMutableBytes { dst -> Int in
            raw.withUnsafeBytes { src -> Int in
                guard let d = dst.bindMemory(to: UInt8.self).baseAddress, let s = src.bindMemory(to: UInt8.self).baseAddress else { return 0 }
                // Apple's ZLIB algorithm is the raw deflate stream a zip entry holds
                return compression_decode_buffer(d, size, s, raw.count, nil, COMPRESSION_ZLIB)
            }
        }
        return n == size ? out : nil
        #else
        return nil
        #endif
    }

    private static func u16(_ d: Data, _ o: Int) -> UInt16 {
        UInt16(d[d.startIndex + o]) | UInt16(d[d.startIndex + o + 1]) << 8
    }

    private static func u32(_ d: Data, _ o: Int) -> UInt32 {
        UInt32(u16(d, o)) | UInt32(u16(d, o + 2)) << 16
    }
}

public struct EpubTocItem: Hashable, Sendable, Identifiable {
    public let label: String
    /// The chapter file inside the book.
    public let path: String
    public let fragment: String?
    public let depth: Int
    public var id: String { "\(depth)|\(path)|\(fragment ?? "")|\(label)" }
}

public struct EpubPackage: Sendable {
    public let title: String?
    /// Chapter files in reading order.
    public let spine: [String]
    public let toc: [EpubTocItem]
    public let archive: ZipArchive

    public enum EpubError: Error { case unreadable }

    public init(data: Data) throws {
        let zip = try ZipArchive(data: data)
        guard let container = zip.read("META-INF/container.xml"),
              let opfPath = XMLCollector.attribute(of: "rootfile", "full-path", in: container),
              let opfData = zip.read(opfPath)
        else { throw EpubError.unreadable }
        let dir = Self.directory(of: opfPath)
        let opf = XMLCollector.opf(opfData)
        var spine: [String] = []
        for ref in opf.spine where ref.linear {
            if let item = opf.manifest[ref.idref] { spine.append(Self.resolve(dir, item.href)) }
        }
        guard !spine.isEmpty else { throw EpubError.unreadable }
        var toc: [EpubTocItem] = []
        if let nav = opf.manifest.values.first(where: { " \($0.properties) ".contains(" nav ") }) {
            let path = Self.resolve(dir, nav.href)
            if let d = zip.read(path) { toc = XMLCollector.navToc(d, dir: Self.directory(of: path)) }
        }
        if toc.isEmpty, let ncx = opf.manifest.values.first(where: { $0.type == "application/x-dtbncx+xml" }) {
            let path = Self.resolve(dir, ncx.href)
            if let d = zip.read(path) { toc = XMLCollector.ncxToc(d, dir: Self.directory(of: path)) }
        }
        if toc.isEmpty { toc = spine.enumerated().map { EpubTocItem(label: "Part \($0.offset + 1)", path: $0.element, fragment: nil, depth: 0) } }
        self.title = opf.title
        self.spine = spine
        self.toc = toc
        self.archive = zip
    }

    public func index(of path: String) -> Int? { spine.firstIndex(of: path) }

    static func directory(of path: String) -> String {
        guard let i = path.lastIndex(of: "/") else { return "" }
        return String(path[..<i])
    }

    /// `dir` + `href` with `../` and `./` folded; the `#fragment` and `?query` are dropped.
    public static func resolve(_ dir: String, _ href: String) -> String {
        var clean = href
        if let i = clean.firstIndex(of: "#") { clean = String(clean[..<i]) }
        if let i = clean.firstIndex(of: "?") { clean = String(clean[..<i]) }
        let joined = (dir.isEmpty || clean.hasPrefix("/")) ? clean : dir + "/" + clean
        var parts: [String] = []
        for seg in joined.split(separator: "/", omittingEmptySubsequences: true) {
            switch seg {
            case ".": continue
            case "..": if !parts.isEmpty { parts.removeLast() }
            default: parts.append(String(seg).removingPercentEncoding ?? String(seg))
            }
        }
        return parts.joined(separator: "/")
    }
}

/// Where a reader is in a book, as the server stores it (`position` and `percent`, 0...1). The
/// built-in readers write `tachyon:<chapter>:<how far through it>`; positions the web reader wrote
/// (`epubcfi(/6/14!...)`) still open at their chapter, and anything else falls back on percent.
public enum EpubPosition {
    public struct At: Equatable, Sendable {
        public let chapter: Int
        public let fraction: Double
        public init(chapter: Int, fraction: Double) { self.chapter = chapter; self.fraction = fraction }
    }

    public static func encode(chapter: Int, fraction: Double) -> String {
        "tachyon:\(chapter):" + String(format: "%.4f", min(1, max(0, fraction)))
    }

    public static func percent(chapter: Int, fraction: Double, chapters: Int) -> Double {
        chapters <= 0 ? 0 : min(1, max(0, (Double(chapter) + min(1, max(0, fraction))) / Double(chapters)))
    }

    public static func decode(_ position: String?, percent: Double, chapters: Int) -> At {
        let p = position ?? ""
        let last = max(0, chapters - 1)
        if p.hasPrefix("tachyon:") {
            let parts = p.split(separator: ":")
            if parts.count >= 3, let c = Int(parts[1]), let f = Double(parts[2]) {
                return At(chapter: min(max(0, c), last), fraction: min(1, max(0, f)))
            }
        }
        if let r = p.range(of: "epubcfi(/6/") {
            let digits = p[r.upperBound...].prefix(while: { $0.isNumber })
            if let n = Int(digits) { return At(chapter: min(max(0, n / 2 - 1), last), fraction: 0) }
        }
        if chapters > 0, percent > 0 {
            let x = min(1, max(0, percent)) * Double(chapters)
            let c = min(Int(x), last)
            return At(chapter: c, fraction: min(1, max(0, x - Double(c))))
        }
        return At(chapter: 0, fraction: 0)
    }
}

// MARK: - XML

/// Small XMLParser delegates for the package file and the navigation files.
enum XMLCollector {
    struct Item { let href: String; let type: String; let properties: String }
    struct Opf {
        var title: String?
        var manifest: [String: Item] = [:]
        var spine: [(idref: String, linear: Bool)] = []
    }

    /// XHTML navigation files may use HTML entities (`&nbsp;`) that only their DTD defines.
    static func loose(_ data: Data) -> Data {
        guard let s = String(data: data, encoding: .utf8) else { return data }
        let fixed = s.replacingOccurrences(of: #"&(?!(?:amp|lt|gt|quot|apos);)[A-Za-z][A-Za-z0-9]*;"#, with: " ", options: .regularExpression)
        return Data(fixed.utf8)
    }

    static func attribute(of element: String, _ name: String, in data: Data) -> String? {
        final class D: NSObject, XMLParserDelegate {
            let element: String, name: String
            var value: String?
            init(_ e: String, _ n: String) { element = e; name = n }
            func parser(_ parser: XMLParser, didStartElement el: String, namespaceURI: String?, qualifiedName: String?, attributes a: [String: String]) {
                if value == nil, el == element, let v = a[name], !v.isEmpty { value = v; parser.abortParsing() }
            }
        }
        let d = D(element, name)
        let p = XMLParser(data: data)
        p.delegate = d
        p.parse()
        return d.value
    }

    static func opf(_ data: Data) -> Opf {
        final class D: NSObject, XMLParserDelegate {
            var opf = Opf()
            var inTitle = false
            var text = ""
            func parser(_ parser: XMLParser, didStartElement el: String, namespaceURI: String?, qualifiedName q: String?, attributes a: [String: String]) {
                switch el {
                case "item":
                    if let id = a["id"], let href = a["href"] {
                        opf.manifest[id] = Item(href: href, type: a["media-type"] ?? "", properties: a["properties"] ?? "")
                    }
                case "itemref":
                    if let id = a["idref"] { opf.spine.append((id, a["linear"] != "no")) }
                case "dc:title", "title":
                    if opf.title == nil { inTitle = true; text = "" }
                default: break
                }
            }
            func parser(_ parser: XMLParser, foundCharacters s: String) { if inTitle { text += s } }
            func parser(_ parser: XMLParser, didEndElement el: String, namespaceURI: String?, qualifiedName q: String?) {
                if inTitle, el == "dc:title" || el == "title" {
                    inTitle = false
                    let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !t.isEmpty { opf.title = t }
                }
            }
        }
        let d = D()
        let p = XMLParser(data: data)
        p.delegate = d
        p.parse()
        return d.opf
    }

    private static func item(dir: String, href: String, label: String, depth: Int) -> EpubTocItem? {
        let l = label.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
        guard !href.isEmpty, !l.isEmpty else { return nil }
        var frag: String?
        if let i = href.firstIndex(of: "#") {
            let f = String(href[href.index(after: i)...])
            frag = f.isEmpty ? nil : f.removingPercentEncoding ?? f
        }
        return EpubTocItem(label: l, path: EpubPackage.resolve(dir, href), fragment: frag, depth: depth)
    }

    static func navToc(_ data: Data, dir: String) -> [EpubTocItem] {
        final class D: NSObject, XMLParserDelegate {
            let dir: String
            var out: [EpubTocItem] = []
            var inToc = false, sawToc = false
            var navDepth = 0
            var lists = 0
            var href: String?
            var label = ""
            init(_ dir: String) { self.dir = dir }
            func parser(_ parser: XMLParser, didStartElement el: String, namespaceURI: String?, qualifiedName q: String?, attributes a: [String: String]) {
                switch el {
                case "nav":
                    let t = a["epub:type"] ?? a["type"] ?? ""
                    if !sawToc, t.contains("toc") || t.isEmpty { inToc = true; sawToc = t.contains("toc"); lists = 0 }
                case "ol", "ul": if inToc { lists += 1 }
                case "a": if inToc { href = a["href"]; label = "" }
                default: break
                }
            }
            func parser(_ parser: XMLParser, foundCharacters s: String) { if inToc, href != nil { label += s } }
            func parser(_ parser: XMLParser, didEndElement el: String, namespaceURI: String?, qualifiedName q: String?) {
                switch el {
                case "a":
                    if inToc, let h = href, let i = XMLCollector.item(dir: dir, href: h, label: label, depth: max(0, lists - 1)) { out.append(i) }
                    href = nil
                case "ol", "ul": if inToc { lists -= 1 }
                case "nav": if inToc { inToc = false }
                default: break
                }
            }
        }
        let d = D(dir)
        let p = XMLParser(data: loose(data))
        p.delegate = d
        p.parse()
        return d.out
    }

    static func ncxToc(_ data: Data, dir: String) -> [EpubTocItem] {
        final class D: NSObject, XMLParserDelegate {
            let dir: String
            var out: [EpubTocItem] = []
            var depth = 0
            var inLabel = false
            var label = ""
            var pending: [(label: String, depth: Int)] = []
            init(_ dir: String) { self.dir = dir }
            func parser(_ parser: XMLParser, didStartElement el: String, namespaceURI: String?, qualifiedName q: String?, attributes a: [String: String]) {
                switch el {
                case "navPoint": depth += 1; pending.append(("", depth - 1))
                case "text": inLabel = true; label = ""
                case "content":
                    if let src = a["src"], let last = pending.last, let i = XMLCollector.item(dir: dir, href: src, label: last.label, depth: last.depth), !out.contains(i) {
                        out.append(i)
                    }
                default: break
                }
            }
            func parser(_ parser: XMLParser, foundCharacters s: String) { if inLabel { label += s } }
            func parser(_ parser: XMLParser, didEndElement el: String, namespaceURI: String?, qualifiedName q: String?) {
                switch el {
                case "text":
                    inLabel = false
                    if !pending.isEmpty, pending[pending.count - 1].label.isEmpty { pending[pending.count - 1].label = label }
                case "navPoint": depth -= 1; if !pending.isEmpty { pending.removeLast() }
                default: break
                }
            }
        }
        let d = D(dir)
        let p = XMLParser(data: loose(data))
        p.delegate = d
        p.parse()
        return d.out
    }
}

public extension TachyonClient {
    /// The book's file (an EPUB), downloaded whole.
    func bookFile(id: String) async throws -> Data {
        try await send("GET", "/books/\(Self.segment(id))/file")
    }

    /// Where a built-in reader is, in [EpubPosition] text.
    func saveReadProgress(id: String, position: String, percent: Double, finished: Bool) async throws {
        let body = BookProgressBody(position: position, percent: percent, finished: finished)
        try await send("PUT", "/books/\(Self.segment(id))/progress", body: try JSONEncoder().encode(body))
    }
}
