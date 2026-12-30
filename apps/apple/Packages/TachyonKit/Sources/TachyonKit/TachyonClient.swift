import Foundation

/// Async/await client for the Tachyon client API (`/api/v1`).
public final class TachyonClient: @unchecked Sendable {
    public let baseURL: URL
    public var token: String?
    public var profileId: String?
    private let session: URLSession

    public init(baseURL: URL, token: String? = nil, profileId: String? = nil, session: URLSession = .shared) {
        self.baseURL = baseURL
        self.token = token
        self.profileId = profileId
        self.session = session
    }

    // MARK: URL building

    /// `/api/v1` + path (+ query) under the server base URL.
    public func url(_ path: String, query: [String: String?] = [:]) -> URL? {
        guard var comps = URLComponents(url: baseURL, resolvingAgainstBaseURL: false) else { return nil }
        var base = comps.path
        while base.hasSuffix("/") { base.removeLast() }
        comps.path = base + "/api/v1" + (path.hasPrefix("/") ? path : "/" + path)
        let items = query.compactMap { k, v -> URLQueryItem? in
            guard let v, !v.isEmpty else { return nil }
            return URLQueryItem(name: k, value: v)
        }.sorted { $0.name < $1.name }
        comps.queryItems = items.isEmpty ? nil : items
        return comps.url
    }

    /// Resolve an absolute or server-relative media URL (art, stream, HLS) and add `?token=` and `?w=`.
    public func mediaURL(_ raw: String?, width: Int? = nil) -> URL? {
        guard let raw, !raw.isEmpty else { return nil }
        let resolved: URL?
        if raw.hasPrefix("http://") || raw.hasPrefix("https://") {
            resolved = URL(string: raw)
        } else if var comps = URLComponents(url: baseURL, resolvingAgainstBaseURL: false),
                  let rel = URLComponents(string: raw) {
            var base = comps.path
            while base.hasSuffix("/") { base.removeLast() }
            comps.path = base + (rel.path.hasPrefix("/") ? rel.path : "/" + rel.path)
            comps.percentEncodedQuery = rel.percentEncodedQuery
            resolved = comps.url
        } else {
            resolved = nil
        }
        guard let resolved, var comps = URLComponents(url: resolved, resolvingAgainstBaseURL: false) else { return nil }
        // Only add credentials to the Tachyon server itself.
        let sameHost = comps.host == baseURL.host && comps.port == baseURL.port
        var items = comps.queryItems ?? []
        if let width, comps.path.contains("/art/") || comps.path.contains("/photos/") || comps.path.contains("/pages/"), !items.contains(where: { $0.name == "w" }) {
            items.append(URLQueryItem(name: "w", value: String(width)))
        }
        if sameHost, let token, !items.contains(where: { $0.name == "token" }) {
            items.append(URLQueryItem(name: "token", value: token))
        }
        comps.queryItems = items.isEmpty ? nil : items
        return comps.url
    }

    // MARK: Transport

    private func makeRequest(_ method: String, _ path: String, query: [String: String?], body: Data?, headers: [String: String] = [:]) throws -> URLRequest {
        guard let url = url(path, query: query) else { throw ApiError.invalidServer }
        var req = URLRequest(url: url)
        req.httpMethod = method
        // Starting playback waits for the server to open the file, which on a slow remote
        // source can take longer than an ordinary request is allowed.
        req.timeoutInterval = path.hasSuffix("/play") ? 120 : 30
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        for (k, v) in headers { req.setValue(v, forHTTPHeaderField: k) }
        if let token { req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let profileId { req.setValue(profileId, forHTTPHeaderField: "X-Tachyon-Profile") }
        // the time zone, so recommendations know what time of day it is here
        req.setValue(String(TimeZone.current.secondsFromGMT() / 60), forHTTPHeaderField: "X-Tachyon-Tz-Offset")
        if let body {
            req.httpBody = body
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        return req
    }

    @discardableResult
    func send(_ method: String, _ path: String, query: [String: String?] = [:], body: Data? = nil, headers: [String: String] = [:]) async throws -> Data {
        let req = try makeRequest(method, path, query: query, body: body, headers: headers)
        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await session.data(for: req)
        } catch {
            throw ApiError.transport(error)
        }
        guard let http = response as? HTTPURLResponse else {
            throw ApiError(status: 0, code: "invalid_response", message: "The server sent an invalid response.")
        }
        guard (200..<300).contains(http.statusCode) else {
            var code = "http_\(http.statusCode)"
            var message = HTTPURLResponse.localizedString(forStatusCode: http.statusCode)
            var choices: [String] = []
            if let env = try? JSONDecoder().decode(ErrorEnvelope.self, from: data), let e = env.error {
                code = e.code ?? code
                message = e.message ?? message
                choices = e.data?.profiles ?? []
            }
            throw ApiError(status: http.statusCode, code: code, message: message, choices: choices)
        }
        return data
    }

    /// Downloads `bytes` of the connection test's data; how many arrived and how long it took.
    func connectionDownload(bytes: Int) async throws -> (bytes: Int, seconds: Double) {
        var req = try makeRequest("GET", "/connection/test", query: ["bytes": String(bytes)], body: nil)
        req.cachePolicy = .reloadIgnoringLocalCacheData
        req.timeoutInterval = 30
        let began = Date()
        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await session.data(for: req)
        } catch {
            throw ApiError.transport(error)
        }
        let seconds = Date().timeIntervalSince(began)
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            throw ApiError(status: (response as? HTTPURLResponse)?.statusCode ?? 0, code: "connection_test", message: "The server did not send the test data.")
        }
        return (data.count, seconds)
    }

    func get<T: Decodable>(_ path: String, query: [String: String?] = [:]) async throws -> T {
        try decode(try await send("GET", path, query: query))
    }

    func post<T: Decodable>(_ path: String, body: some Encodable, headers: [String: String] = [:]) async throws -> T {
        try decode(try await send("POST", path, body: try JSONEncoder().encode(body), headers: headers))
    }

    func decode<T: Decodable>(_ data: Data) throws -> T {
        do {
            return try JSONDecoder().decode(T.self, from: data)
        } catch {
            throw ApiError.decoding(error)
        }
    }

    // MARK: Auth

    public func setupNeeded() async throws -> Bool {
        let s: SetupStatus = try await get("/auth/setup")
        return s.needed
    }

    /// `GET /auth/invite/{code}`: is the invite usable, and what is the server called. Make the client
    /// with the invite's server address and no token, so nothing of another server's sign-in is sent.
    public func inviteInfo(code: String) async throws -> InviteInfo {
        try await get("/auth/invite/\(Self.segment(code))")
    }

    /// `POST /auth/invite/{code}`: the account an invite makes, signed in.
    public func inviteSignup(code: String, username: String, password: String) async throws -> LoginResponse {
        try await post("/auth/invite/\(Self.segment(code))", body: Credentials(username: username, password: password))
    }

    public struct Credentials: Encodable, Sendable {
        public let username: String
        public let password: String
        /// The authenticator (or recovery) code, for accounts with two-step sign-in.
        public var code: String? = nil
    }

    public func setup(username: String, password: String) async throws -> LoginResponse {
        try await post("/auth/setup", body: Credentials(username: username, password: password))
    }

    /// `code`: for accounts with two-step sign-in. Without it such an account is refused with an
    /// `ApiError` whose `needsTwoFactorCode` is true.
    public func login(username: String, password: String, code: String? = nil) async throws -> LoginResponse {
        try await post("/auth/login", body: Credentials(username: username, password: password, code: code))
    }

    public func me() async throws -> LoginResponse {
        try await get("/auth/me")
    }

    struct ProfileSelection: Encodable {
        let profileId: String
        let pin: String?
    }

    /// `POST /auth/profile`: a token bound to the profile (needed for PIN-protected ones).
    public func selectProfile(id: String, pin: String?) async throws -> LoginResponse {
        try await post("/auth/profile", body: ProfileSelection(profileId: id, pin: pin))
    }

    /// Adds a profile to this account (`POST /profiles`); answers with the account's profiles.
    /// A `maxRating` ("PG", ...) makes it a kids profile from the start.
    public func createProfile(name: String, maxRating: String? = nil) async throws -> LoginResponse {
        struct B: Encodable { let name: String; let maxRating: String? }
        return try await post("/profiles", body: B(name: name, maxRating: maxRating))
    }

    /// Edits one of this account's profiles (`PATCH /profiles/{id}`): its name, colour and icon (what
    /// is nil stays; an empty icon goes back to the first letter), never the sign-in name.
    /// Answers with the account's profiles.
    public func editProfile(id: String, name: String? = nil, color: String? = nil, icon: String? = nil) async throws -> LoginResponse {
        struct B: Encodable { let name: String?; let color: String?; let icon: String? }
        return try decode(try await send("PATCH", "/profiles/\(Self.segment(id))", body: try JSONEncoder().encode(B(name: name, color: color, icon: icon))))
    }

    /// Renames one of this account's profiles: only the name.
    public func renameProfile(id: String, name: String) async throws -> LoginResponse {
        try await editProfile(id: id, name: name)
    }

    /// Makes a profile the one the account's apps open in (`on: false` asks again); answers with the profiles.
    public func setDefaultProfile(id: String, on: Bool) async throws -> LoginResponse {
        struct B: Encodable { let `default`: Bool }
        return try decode(try await send("PUT", "/profiles/\(Self.segment(id))/default", body: try JSONEncoder().encode(B(default: on))))
    }

    // MARK: Browsing

    public func home() async throws -> HomeData { try await get("/home") }

    public func libraries() async throws -> [Library] { try await get("/libraries") }

    public func libraryTitles(id: String, filter: LibraryFilter = .all, sort: LibrarySort = .added, cursor: String? = nil, limit: Int = 60, categories: [String] = [], matchAny: Bool = false) async throws -> Page<TitleCard> {
        try await get("/libraries/\(Self.segment(id))/titles", query: [
            "filter": filter.rawValue,
            "sort": sort.rawValue,
            "limit": String(limit),
            "cursor": cursor,
            // titles in all of these categories, or in any of them (`match=any`; older servers ignore it)
            "categories": categories.isEmpty ? nil : categories.joined(separator: ","),
            "match": matchAny && categories.count > 1 ? "any" : nil,
        ])
    }

    public func title(id: String) async throws -> TitleDetail { try await get("/titles/\(Self.segment(id))") }

    public func children(id: String) async throws -> [MediaCard] { try await get("/titles/\(Self.segment(id))/children") }

    public func next(id: String) async throws -> EpisodeCard? {
        let data = try await send("GET", "/titles/\(Self.segment(id))/next")
        if data.isEmpty { return nil }
        if String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) == "null" { return nil }
        let e: EpisodeCard = try decode(data)
        return e
    }

    public func search(_ q: String, categories: [String] = [], matchAny: Bool = false) async throws -> [TitleCard] {
        try await searchAll(q, categories: categories, matchAny: matchAny).items
    }

    /// The results and, apart from them, the matches in categories this profile hid (for Search's collapsed "Hidden by you").
    public func searchAll(_ q: String, categories: [String] = [], matchAny: Bool = false) async throws -> SearchResponse {
        try await get("/search", query: [
            "q": q,
            "categories": categories.isEmpty ? nil : categories.joined(separator: ","),
            "match": matchAny && categories.count > 1 ? "any" : nil,
        ])
    }

    public func status() async throws -> ServerStatus { try await get("/status") }

    public func setWatched(id: String, watched: Bool) async throws {
        try await send(watched ? "POST" : "DELETE", "/titles/\(Self.segment(id))/watched", body: watched ? Data("{}".utf8) : nil)
    }

    // MARK: Playback

    /// `fileId` plays exactly that version; `startMs` resumes there (used when switching version mid-playback).
    public func play(id: String, profile: PlayProfile? = nil, fileId: String? = nil, startMs: Int? = nil, quality: String? = nil, qualityReason: String? = nil) async throws -> PlaySession {
        try await post("/titles/\(Self.segment(id))/play", body: PlayRequestBody(profile: profile, startMs: startMs, fileId: fileId, quality: quality, qualityReason: qualityReason))
    }

    private struct ProgressBody: Encodable {
        let positionMs: Int
        let paused: Bool?
    }

    public func progress(sessionId: String, positionMs: Int, paused: Bool) async throws {
        try await send("POST", "/sessions/\(Self.segment(sessionId))/progress", body: try JSONEncoder().encode(ProgressBody(positionMs: positionMs, paused: paused)))
    }

    public func stop(sessionId: String, positionMs: Int) async throws {
        try await send("POST", "/sessions/\(Self.segment(sessionId))/stop", body: try JSONEncoder().encode(ProgressBody(positionMs: positionMs, paused: nil)))
    }

    // MARK: OpenSubtitles

    public func subtitlesEnabled() async throws -> Bool {
        let s: SubtitlesStatus = try await get("/subtitles/status")
        return s.enabled
    }

    /// `GET /preferences`: the profile's subtitle language and whether subtitles are always on.
    public func subtitlePreferences() async throws -> SubtitlePreferences {
        try await get("/preferences")
    }

    /// `PUT /preferences`: change the language (`""` clears it) and/or always-on subtitles.
    public func setSubtitlePreferences(language: String? = nil, always: Bool? = nil) async throws -> SubtitlePreferences {
        // nil fields are left out, so only what's given changes
        struct B: Encodable { let subtitleLanguage: String?; let autoSubtitles: Bool? }
        return try decode(try await send("PUT", "/preferences", body: try JSONEncoder().encode(B(subtitleLanguage: language, autoSubtitles: always))))
    }

    /// `PUT /preferences {"noKids": …}`: grown-ups-only recommendations for this profile.
    public func setNoKids(_ on: Bool) async throws -> SubtitlePreferences {
        struct B: Encodable { let noKids: Bool }
        return try decode(try await send("PUT", "/preferences", body: try JSONEncoder().encode(B(noKids: on))))
    }

    /// `GET /preferences`: the profile's preferred subtitle language, nil when unset.
    public func preferredSubtitleLanguage() async throws -> String? {
        let p: SubtitlePreferences = try await get("/preferences")
        return p.subtitleLanguage
    }

    public func searchSubtitles(titleId: String, language: String) async throws -> [SubtitleHit] {
        let r: SubtitleSearchResponse = try await get("/titles/\(Self.segment(titleId))/subtitles/search", query: ["lang": language])
        return r.items
    }

    private struct SubtitleDownloadBody: Encodable {
        let osFileId: Int
        let language: String
        let fileId: String?
    }

    @discardableResult
    public func downloadSubtitle(titleId: String, osFileId: Int, language: String, fileId: String?) async throws -> SubtitleDownload {
        try await post("/titles/\(Self.segment(titleId))/subtitles/download", body: SubtitleDownloadBody(osFileId: osFileId, language: language, fileId: fileId))
    }

    // MARK: Requests (Seerr)

    public func requestsStatus() async throws -> RequestsStatus { try await get("/requests/status") }

    public func requestSearch(_ q: String) async throws -> [RequestHit] {
        let r: RequestSearchResponse = try await get("/requests/search", query: ["q": q])
        return r.items
    }

    private struct CreateRequestBody: Encodable {
        let mediaType: String
        let tmdbId: Int
        /// Whole seasons (shows); nil asks for the whole show.
        let seasons: [Int]?
        /// Single episodes (shows); nil leaves them out.
        let episodes: [EpisodeRef]?
    }

    @discardableResult
    public func createRequest(mediaType: String, tmdbId: Int, seasons: [Int]? = nil, episodes: [EpisodeRef]? = nil) async throws -> CreatedRequest {
        try await post("/requests", body: CreateRequestBody(mediaType: mediaType, tmdbId: tmdbId, seasons: seasons, episodes: episodes))
    }

    public func myRequests() async throws -> [MediaRequest] {
        let r: MediaRequestsResponse = try await get("/requests")
        return r.items
    }

    public func cancelRequest(id: String) async throws {
        try await send("DELETE", "/requests/\(Self.segment(id))")
    }

    static func segment(_ s: String) -> String {
        s.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed.subtracting(CharacterSet(charactersIn: "/"))) ?? s
    }
}

/// Follow `nextCursor` until exhausted (or `maxPages`) and return every item.
public func collectPages<T: Decodable & Sendable>(maxPages: Int = 50, fetch: (String?) async throws -> Page<T>) async throws -> [T] {
    var out: [T] = []
    var cursor: String?
    for _ in 0..<maxPages {
        let page = try await fetch(cursor)
        out.append(contentsOf: page.items)
        guard let next = page.nextCursor else { break }
        cursor = next
    }
    return out
}
