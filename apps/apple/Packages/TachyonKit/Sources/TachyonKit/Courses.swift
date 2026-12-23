import Foundation

// MARK: - Courses (docs/api.md, "Courses")

/// A file next to a course, section or lesson: slides, source code, a syllabus.
public struct CourseResource: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    /// "pdf", "archive", "code", "document", "image", "subtitle" or "other".
    public let kind: String
    public let mime: String
    public let size: Int
    public let url: String

    public init(id: String, name: String, kind: String = "other", mime: String = "", size: Int = 0, url: String = "") {
        self.id = id
        self.name = name
        self.kind = kind
        self.mime = mime
        self.size = size
        self.url = url
    }

    private enum Keys: String, CodingKey { case id, name, kind, mime, size, url }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "other"
        mime = try c.decodeIfPresent(String.self, forKey: .mime) ?? ""
        size = try c.decodeIfPresent(Int.self, forKey: .size) ?? 0
        url = try c.decodeIfPresent(String.self, forKey: .url) ?? ""
    }

    /// "pdf" -> a document icon name for the lists.
    public var symbol: String {
        switch kind {
        case "pdf", "document": return "doc.text"
        case "archive": return "doc.zipper"
        case "code": return "chevron.left.forwardslash.chevron.right"
        case "image": return "photo"
        case "subtitle": return "captions.bubble"
        default: return "doc"
        }
    }

    /// "482 KB", "1.2 MB".
    public var sizeLabel: String {
        ByteCountFormatter.string(fromByteCount: Int64(size), countStyle: .file)
    }
}

public struct CourseCard: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let libraryId: String?
    public let title: String
    public let instructor: String?
    public let category: String?
    public let art: Art
    public let sectionCount: Int
    public let lessonCount: Int
    public let completedLessons: Int
    /// Whole percent of lessons done.
    public let percent: Int
    public let durationMs: Int
    public let continueLessonId: String?
    public let completed: Bool
    public let lastPlayedAt: String?
    public let addedAt: String?
    /// Playback speed chosen for this course; 1 when none.
    public let speed: Double

    private enum Keys: String, CodingKey {
        case id, libraryId, title, instructor, category, art, sectionCount, lessonCount, completedLessons, percent
        case durationMs, continueLessonId, completed, lastPlayedAt, addedAt, speed
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        libraryId = try c.decodeIfPresent(String.self, forKey: .libraryId)
        title = try c.decode(String.self, forKey: .title)
        instructor = try c.decodeIfPresent(String.self, forKey: .instructor)
        category = try c.decodeIfPresent(String.self, forKey: .category)
        art = try c.decode(Art.self, forKey: .art)
        sectionCount = try c.decodeIfPresent(Int.self, forKey: .sectionCount) ?? 0
        lessonCount = try c.decodeIfPresent(Int.self, forKey: .lessonCount) ?? 0
        completedLessons = try c.decodeIfPresent(Int.self, forKey: .completedLessons) ?? 0
        percent = try c.decodeIfPresent(Int.self, forKey: .percent) ?? 0
        durationMs = try c.decodeIfPresent(Int.self, forKey: .durationMs) ?? 0
        continueLessonId = try c.decodeIfPresent(String.self, forKey: .continueLessonId)
        completed = try c.decodeIfPresent(Bool.self, forKey: .completed) ?? false
        lastPlayedAt = try c.decodeIfPresent(String.self, forKey: .lastPlayedAt)
        addedAt = try c.decodeIfPresent(String.self, forKey: .addedAt)
        speed = try c.decodeIfPresent(Double.self, forKey: .speed) ?? 1
    }

    /// "3 sections · 24 lessons · 5h 10m".
    public var meta: String {
        var parts: [String] = []
        if sectionCount > 1 { parts.append("\(sectionCount) sections") }
        parts.append(lessonCount == 1 ? "1 lesson" : "\(lessonCount) lessons")
        if durationMs > 0 { parts.append(Format.duration(ms: durationMs)) }
        return parts.joined(separator: " \u{00B7} ")
    }

    /// 0...1 for a bar, nil before the first lesson is done.
    public var progress: Double? { percent > 0 ? Double(min(percent, 100)) / 100 : nil }
}

public struct CourseLesson: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    /// Inside its section, from 1.
    public let number: Int
    /// In the whole course, from 1.
    public let index: Int
    public let title: String
    public let durationMs: Int?
    public let positionMs: Int?
    public let watched: Bool
    /// 0...1 for a lesson part-way through.
    public let progress: Double?
    public let resources: [CourseResource]

    private enum Keys: String, CodingKey { case id, number, index, title, durationMs, positionMs, watched, progress, resources }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        number = try c.decodeIfPresent(Int.self, forKey: .number) ?? 0
        index = try c.decodeIfPresent(Int.self, forKey: .index) ?? 0
        title = try c.decode(String.self, forKey: .title)
        durationMs = try c.decodeIfPresent(Int.self, forKey: .durationMs)
        positionMs = try c.decodeIfPresent(Int.self, forKey: .positionMs)
        watched = try c.decodeIfPresent(Bool.self, forKey: .watched) ?? false
        progress = try c.decodeIfPresent(Double.self, forKey: .progress)
        resources = try c.decodeIfPresent([CourseResource].self, forKey: .resources) ?? []
    }
}

public struct CourseSection: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let number: Int
    public let title: String
    public let lessonCount: Int
    public let completedLessons: Int
    public let percent: Int
    public let completed: Bool
    public let durationMs: Int
    public let resources: [CourseResource]
    public let lessons: [CourseLesson]

    private enum Keys: String, CodingKey { case id, number, title, lessonCount, completedLessons, percent, completed, durationMs, resources, lessons }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        number = try c.decodeIfPresent(Int.self, forKey: .number) ?? 0
        title = try c.decode(String.self, forKey: .title)
        lessons = try c.decodeIfPresent([CourseLesson].self, forKey: .lessons) ?? []
        lessonCount = try c.decodeIfPresent(Int.self, forKey: .lessonCount) ?? lessons.count
        completedLessons = try c.decodeIfPresent(Int.self, forKey: .completedLessons) ?? 0
        percent = try c.decodeIfPresent(Int.self, forKey: .percent) ?? 0
        completed = try c.decodeIfPresent(Bool.self, forKey: .completed) ?? false
        durationMs = try c.decodeIfPresent(Int.self, forKey: .durationMs) ?? 0
        resources = try c.decodeIfPresent([CourseResource].self, forKey: .resources) ?? []
    }

    /// "3 of 8 done".
    public var doneLabel: String { "\(completedLessons) of \(lessonCount) done" }
}

/// What "Continue course" opens.
public struct CourseContinue: Decodable, Hashable, Sendable {
    public let lessonId: String
    public let sectionId: String?
    public let sectionTitle: String?
    public let title: String
    public let index: Int
    public let positionMs: Int?
    /// Part-way through: the button says Continue, otherwise Start.
    public let resuming: Bool

    private enum Keys: String, CodingKey { case lessonId, sectionId, sectionTitle, title, index, positionMs, resuming }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        lessonId = try c.decode(String.self, forKey: .lessonId)
        sectionId = try c.decodeIfPresent(String.self, forKey: .sectionId)
        sectionTitle = try c.decodeIfPresent(String.self, forKey: .sectionTitle)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        index = try c.decodeIfPresent(Int.self, forKey: .index) ?? 0
        positionMs = try c.decodeIfPresent(Int.self, forKey: .positionMs)
        resuming = try c.decodeIfPresent(Bool.self, forKey: .resuming) ?? false
    }
}

public struct CourseDetail: Decodable, Hashable, Identifiable, Sendable {
    public let card: CourseCard
    public let description: String?
    public let continueLesson: CourseContinue?
    public let sections: [CourseSection]
    public let resources: [CourseResource]

    public var id: String { card.id }

    private enum Keys: String, CodingKey { case description, sections, resources, `continue` }

    public init(from decoder: Decoder) throws {
        card = try CourseCard(from: decoder)
        let c = try decoder.container(keyedBy: Keys.self)
        description = try c.decodeIfPresent(String.self, forKey: .description)
        continueLesson = try c.decodeIfPresent(CourseContinue.self, forKey: .continue)
        sections = try c.decodeIfPresent([CourseSection].self, forKey: .sections) ?? []
        resources = try c.decodeIfPresent([CourseResource].self, forKey: .resources) ?? []
    }

    /// "Continue course", "Start course" or "Watch again" for the main button.
    public var continueLabel: String {
        if card.completed { return "Watch again" }
        return continueLesson?.resuming == true ? "Continue course" : "Start course"
    }

    /// The lesson the main button opens: the server's choice, else the first one.
    public var continueLessonId: String? {
        continueLesson?.lessonId ?? card.continueLessonId ?? sections.first?.lessons.first?.id
    }

    /// Every lesson in order, with its section.
    public var allLessons: [CourseLesson] { sections.flatMap(\.lessons) }

    /// Every resource of the course, its sections and lessons.
    public var totalResources: Int {
        resources.count + sections.reduce(0) { $0 + $1.resources.count + $1.lessons.reduce(0) { $0 + $1.resources.count } }
    }
}

public struct CourseCategory: Decodable, Hashable, Identifiable, Sendable {
    public let name: String
    public let count: Int
    public var id: String { name }
}

private struct CourseCategories: Decodable { let categories: [CourseCategory] }
private struct CourseSpeedBody: Codable { let speed: Double }

public enum CourseStatus: String, CaseIterable, Sendable, Identifiable {
    case all, inprogress, notstarted, completed

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .all: return "All"
        case .inprogress: return "In progress"
        case .notstarted: return "Not started"
        case .completed: return "Completed"
        }
    }
}

public enum CourseSort: String, CaseIterable, Sendable, Identifiable {
    case recent, name, lastPlayed, progress

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .recent: return "Recently added"
        case .name: return "Name"
        case .lastPlayed: return "Last played"
        case .progress: return "Progress"
        }
    }
}

public enum CourseLogic {
    /// Speeds the player offers in a course (the server takes 0.25 to 4).
    public static let speeds: [Float] = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3]

    /// The speed to start a lesson at, kept inside what the player offers.
    public static func startSpeed(_ saved: Double?) -> Float {
        guard let saved, saved.isFinite, saved >= 0.25, saved <= 4 else { return 1 }
        return Float(saved)
    }

    /// A file name safe to write into a temporary folder.
    public static func safeFileName(_ name: String) -> String {
        let cleaned = name.replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: "\\", with: "-")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return cleaned.isEmpty || cleaned == "." || cleaned == ".." ? "file" : cleaned
    }
}

public extension TachyonClient {
    func courses(library: String? = nil, query: String? = nil, category: String? = nil, status: CourseStatus = .all, sort: CourseSort = .recent,
                 cursor: String? = nil, limit: Int = 60) async throws -> Page<CourseCard> {
        try await get("/courses", query: [
            "library": library, "q": query, "category": category,
            "status": status == .all ? nil : status.rawValue, "sort": sort.rawValue,
            "limit": String(limit), "cursor": cursor,
        ])
    }

    func courseCategories(library: String? = nil) async throws -> [CourseCategory] {
        let r: CourseCategories = try await get("/courses/categories", query: ["library": library])
        return r.categories
    }

    func course(id: String) async throws -> CourseDetail { try await get("/courses/\(Self.segment(id))") }

    func setCourseSpeed(id: String, speed: Double) async throws {
        try await send("PUT", "/courses/\(Self.segment(id))/speed", body: try JSONEncoder().encode(CourseSpeedBody(speed: speed)))
    }

    func resetCourseSpeed(id: String) async throws {
        try await send("DELETE", "/courses/\(Self.segment(id))/speed")
    }

    /// Marks a whole course, one section or one lesson done (`done: true`) or forgets its progress.
    func markCourse(id: String, sectionId: String? = nil, lessonId: String? = nil, done: Bool) async throws {
        var path = "/courses/\(Self.segment(id))"
        if let sectionId { path += "/sections/\(Self.segment(sectionId))" }
        else if let lessonId { path += "/lessons/\(Self.segment(lessonId))" }
        try await send(done ? "POST" : "DELETE", path + "/done")
    }
}
