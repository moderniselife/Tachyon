import Foundation

// MARK: - Photos

public struct PhotoCard: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let takenAt: String
    public let takenExif: Bool?
    public let width: Int?
    public let height: Int?
    public let folder: String?
    public let name: String
    public let thumb: String

    /// "2024-05-17" (UTC day of `takenAt`).
    public var dayKey: String { String(takenAt.prefix(10)) }

    public var aspect: Double {
        guard let w = width, let h = height, w > 0, h > 0 else { return 1 }
        return Double(w) / Double(h)
    }
}

public struct PhotoBucket: Decodable, Hashable, Sendable {
    public let key: String
    public let count: Int
}

public struct PhotoSection: Hashable, Identifiable, Sendable {
    /// "2024-05-17".
    public let day: String
    public let photos: [PhotoCard]
    public var id: String { day }
}

public enum PhotoTimeline {
    /// Groups a newest-first photo list into day sections, keeping the order.
    public static func sections(_ photos: [PhotoCard]) -> [PhotoSection] {
        var out: [PhotoSection] = []
        var current: String?
        var bucket: [PhotoCard] = []
        for p in photos {
            if p.dayKey != current {
                if let c = current { out.append(PhotoSection(day: c, photos: bucket)) }
                current = p.dayKey
                bucket = []
            }
            bucket.append(p)
        }
        if let c = current { out.append(PhotoSection(day: c, photos: bucket)) }
        return out
    }

    /// "17 May 2024" for a "2024-05-17" key.
    public static func title(forDay day: String) -> String {
        let parts = day.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3, (1...12).contains(parts[1]) else { return day }
        let months = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
        return "\(parts[2]) \(months[parts[1] - 1]) \(parts[0])"
    }
}

// MARK: - Books

public struct BookCard: Decodable, Hashable, Identifiable, Sendable {
    public enum BookKind: String, Decodable, Hashable, Sendable {
        case ebook, comic, audiobook
        case other

        public init(from decoder: Decoder) throws {
            let raw = try decoder.singleValueContainer().decode(String.self)
            self = BookKind(rawValue: raw) ?? .other
        }
    }

    public let id: String
    public let kind: BookKind
    public let title: String
    public let author: String?
    public let series: String?
    public let seriesIndex: Double?
    public let format: String
    public let year: Int?
    public let pages: Int?
    public let durationMs: Int?
    public let art: Art
    public let meta: String
    public let progress: Double?
    public let finished: Bool
}

public struct BookChapter: Decodable, Hashable, Identifiable, Sendable {
    public let index: Int
    public let title: String
    public let startMs: Int
    public let endMs: Int?
    public var id: Int { index }
}

public struct BookPart: Decodable, Hashable, Identifiable, Sendable {
    public let index: Int
    public let title: String?
    public let durationMs: Int
    public let startMs: Int
    public let url: String
    public let mime: String?
    public var id: Int { index }
}

public struct BookResume: Decodable, Hashable, Sendable {
    public let position: String
    public let percent: Double
    public let finished: Bool
    public let updatedAt: String?
}

public struct BookDetail: Decodable, Hashable, Sendable {
    public let card: BookCard
    public let description: String?
    /// The description with its formatting (bold, lists, links); nil on an older server or when plain.
    public let descriptionRich: [RichBlock]?
    public let publisher: String?
    public let language: String?
    public let isbn: String?
    public let fileUrl: String?
    public let mime: String?
    public let pagesUrl: String?
    public let chapters: [BookChapter]
    public let parts: [BookPart]
    public let resume: BookResume?

    private enum Keys: String, CodingKey {
        case description, descriptionRich, publisher, language, isbn, fileUrl, mime, pagesUrl, chapters, parts, resume
    }

    public init(from decoder: Decoder) throws {
        card = try BookCard(from: decoder)
        let c = try decoder.container(keyedBy: Keys.self)
        description = try c.decodeIfPresent(String.self, forKey: .description)
        descriptionRich = (try? c.decodeIfPresent([RichBlock].self, forKey: .descriptionRich)) ?? nil
        publisher = try c.decodeIfPresent(String.self, forKey: .publisher)
        language = try c.decodeIfPresent(String.self, forKey: .language)
        isbn = try c.decodeIfPresent(String.self, forKey: .isbn)
        fileUrl = try c.decodeIfPresent(String.self, forKey: .fileUrl)
        mime = try c.decodeIfPresent(String.self, forKey: .mime)
        pagesUrl = try c.decodeIfPresent(String.self, forKey: .pagesUrl)
        chapters = try c.decodeIfPresent([BookChapter].self, forKey: .chapters) ?? []
        parts = try c.decodeIfPresent([BookPart].self, forKey: .parts) ?? []
        resume = try c.decodeIfPresent(BookResume.self, forKey: .resume)
    }

    public var id: String { card.id }

    /// Saved audiobook position in ms (the server stores it opaquely as a string).
    public var resumeMs: Int { Int(resume?.position ?? "") ?? 0 }
}

/// Maps a position on the whole audiobook to a file part and a chapter.
public struct AudiobookTimeline: Equatable, Sendable {
    public struct Part: Equatable, Sendable {
        public let startMs: Int
        public let durationMs: Int
        public let url: String
    }

    public let parts: [Part]

    /// From a detail: its parts, or the single file (`fileUrl`) as one part.
    public init(parts: [BookPart], fileUrl: String?, durationMs: Int?) {
        if !parts.isEmpty {
            self.parts = parts.sorted { $0.index < $1.index }.map { Part(startMs: $0.startMs, durationMs: $0.durationMs, url: $0.url) }
        } else if let fileUrl {
            self.parts = [Part(startMs: 0, durationMs: durationMs ?? 0, url: fileUrl)]
        } else {
            self.parts = []
        }
    }

    public var totalMs: Int { parts.last.map { $0.startMs + $0.durationMs } ?? 0 }

    /// The part holding `globalMs` and the offset into it.
    public func locate(globalMs: Int) -> (part: Int, offsetMs: Int)? {
        guard !parts.isEmpty else { return nil }
        let g = max(0, globalMs)
        for (i, p) in parts.enumerated().reversed() where g >= p.startMs {
            return (i, min(g - p.startMs, max(0, p.durationMs)))
        }
        return (0, 0)
    }

    public func globalMs(part: Int, offsetMs: Int) -> Int {
        guard parts.indices.contains(part) else { return 0 }
        return parts[part].startMs + offsetMs
    }

    /// The chapter playing at `globalMs`.
    public static func chapter(at globalMs: Int, in chapters: [BookChapter]) -> BookChapter? {
        chapters.last { $0.startMs <= globalMs } ?? chapters.first
    }

    /// 0...1 listened, used for saving progress.
    public func percent(globalMs: Int) -> Double {
        totalMs > 0 ? min(1, max(0, Double(globalMs) / Double(totalMs))) : 0
    }
}

public struct BookProgressBody: Encodable, Sendable {
    public let position: String
    public let percent: Double
    public let finished: Bool?
}

public extension TachyonClient {
    func photos(month: String? = nil, cursor: String? = nil, limit: Int = 120) async throws -> Page<PhotoCard> {
        try await get("/photos", query: ["month": month, "limit": String(limit), "cursor": cursor])
    }

    func photoMonths() async throws -> [PhotoBucket] { try await get("/photos/months") }

    /// `query`: titles, authors or series matching it (Search with a books chip on).
    func books(kind: BookCard.BookKind? = nil, sort: String = "title", cursor: String? = nil, limit: Int = 60, query: String? = nil) async throws -> Page<BookCard> {
        try await get("/books", query: ["kind": kind?.rawValue, "sort": sort, "limit": String(limit), "cursor": cursor, "q": query])
    }

    func continueBooks() async throws -> [BookCard] {
        // `GET /books/continue` answers a paged list, or a bare list on older builds.
        let data = try await send("GET", "/books/continue")
        if let page = try? JSONDecoder().decode(Page<BookCard>.self, from: data) { return page.items }
        return try decode(data)
    }

    func book(id: String) async throws -> BookDetail { try await get("/books/\(Self.segment(id))") }

    func saveBookProgress(id: String, position: String, percent: Double) async throws {
        let body = BookProgressBody(position: position, percent: percent, finished: nil)
        try await send("PUT", "/books/\(Self.segment(id))/progress", body: try JSONEncoder().encode(body))
    }

    /// Absolute URL of a book's web reader page (opened in SFSafariViewController on iOS).
    func readerURL(bookId: String) -> URL? {
        guard var comps = URLComponents(url: baseURL, resolvingAgainstBaseURL: false) else { return nil }
        var base = comps.path
        while base.hasSuffix("/") { base.removeLast() }
        comps.path = base + "/read/" + bookId
        return comps.url
    }

    /// Full-size photo for the viewer.
    func photoImageURL(id: String, width: Int = 1920) -> URL? {
        mediaURL("/api/v1/photos/\(Self.segment(id))/image", width: width)
    }
}
