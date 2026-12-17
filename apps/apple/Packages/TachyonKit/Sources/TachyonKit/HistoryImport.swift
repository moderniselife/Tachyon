import Foundation

// Watch history from other services: a Netflix viewing-history download (or any CSV with a title
// column) goes to the server, which matches it to TMDB in the background. It shapes suggestions,
// and what's on the server is marked watched. See docs/api.md, "Watch history from other services".

public struct HistoryImportResult: Decodable, Hashable, Sendable {
    public let source: String
    public let rows: Int
    public let titles: Int
    public let matched: Int
    public let notFound: Int
    public let inLibrary: Int
    public let markedWatched: Int
}

public struct HistoryImportSource: Decodable, Hashable, Sendable {
    public let source: String
    public let titles: Int
}

public struct HistoryImports: Decodable, Hashable, Sendable {
    public let running: Bool
    public let done: Int?
    public let total: Int?
    public let last: HistoryImportResult?
    public let error: String?
    public let sources: [HistoryImportSource]

    enum CodingKeys: String, CodingKey { case running, done, total, last, error, sources }

    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        running = try c.decodeIfPresent(Bool.self, forKey: .running) ?? false
        done = try c.decodeIfPresent(Int.self, forKey: .done)
        total = try c.decodeIfPresent(Int.self, forKey: .total)
        last = try c.decodeIfPresent(HistoryImportResult.self, forKey: .last)
        error = try c.decodeIfPresent(String.self, forKey: .error)
        sources = try c.decodeIfPresent([HistoryImportSource].self, forKey: .sources) ?? []
    }
}

public enum HistoryImportText {
    /// "Netflix", "Trakt", "A CSV file".
    public static func sourceName(_ s: String) -> String {
        switch s {
        case "netflix": return "Netflix"
        case "trakt": return "Trakt"
        default: return "A CSV file"
        }
    }

    private static func n(_ k: Int, _ one: String, _ many: String) -> String { "\(k) \(k == 1 ? one : many)" }

    /// One line for a finished import (the same words as the web app).
    public static func describe(_ r: HistoryImportResult) -> String {
        let found = "Found \(r.notFound == 0 ? n(r.titles, "title", "titles") : "\(r.titles - r.notFound) of \(n(r.titles, "title", "titles"))")."
        if r.inLibrary == 0 { return "\(found) None are on this server yet; they shape what Search suggests you request." }
        let here = "\(r.inLibrary) \(r.inLibrary == 1 ? "is" : "are") on this server"
        return r.markedWatched > 0
            ? "\(found) \(here); \(n(r.markedWatched, "film or episode", "films and episodes")) marked watched."
            : "\(found) \(here)."
    }

    /// "netflix" for Netflix's files (by name or their first column), otherwise "csv".
    public static func source(fileName: String, text: String) -> String {
        let name = fileName.lowercased()
        if name.contains("netflix") || name.contains("viewingactivity") { return "netflix" }
        let first = text.prefix(40).lowercased().replacingOccurrences(of: "\u{FEFF}", with: "").replacingOccurrences(of: "\"", with: "")
        return first.hasPrefix("title,") || first.hasPrefix("profile name,") ? "netflix" : "csv"
    }
}

/// The body of `POST /history/imports`: `mode` is "add" (the server's default) or "replace".
struct HistoryImportBody: Encodable, Equatable {
    let source: String
    let text: String
    let profileName: String?
    let mode: String

    init(source: String, text: String, profileName: String?, replace: Bool) {
        self.source = source
        self.text = text
        self.profileName = profileName
        self.mode = replace ? "replace" : "add"
    }
}

public extension TachyonClient {
    func historyImports() async throws -> HistoryImports { try await get("/history/imports") }

    /// Sends the file's text; the server matches it in the background. A Netflix "Download all"
    /// file with several profiles throws `ApiError` with code `choose_profile` and `choices`.
    /// `replace` forgets what that service already imported first; otherwise the titles are added.
    func importHistory(source: String, text: String, profileName: String? = nil, replace: Bool = false) async throws {
        try await send("POST", "/history/imports", body: try JSONEncoder().encode(HistoryImportBody(source: source, text: text, profileName: profileName, replace: replace)))
    }

    func forgetHistoryImport(_ source: String) async throws {
        try await send("DELETE", "/history/imports/\(source.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? source)")
    }
}
