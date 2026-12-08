import Foundation
import Network

// Offline downloads (iPhone and iPad). The server prepares one file per request
// (`POST /titles/{id}/downloads`), the device copies it with a background URLSession into
// Application Support and plays it with no network. What is watched offline is queued and
// posted later (`POST /titles/{id}/progress-offline`). See "Offline downloads" in docs/api.md.

// MARK: - Qualities

public enum DownloadQuality: String, CaseIterable, Codable, Identifiable, Sendable {
    case original, high, medium, low

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .original: return "Original"
        case .high: return "High"
        case .medium: return "Medium"
        case .low: return "Low"
        }
    }

    public var detail: String {
        switch self {
        case .original: return "The file as it is, when this device can play it"
        case .high: return "Up to 1080p, 8 Mbps"
        case .medium: return "Up to 720p, 4 Mbps"
        case .low: return "Up to 480p, 1.5 Mbps"
        }
    }

    /// Video and audio bitrate caps of a converted download (kbps); nil for `original`.
    public var totalKbps: Int? {
        switch self {
        case .original: return nil
        case .high: return 8000 + 128
        case .medium: return 4000 + 128
        case .low: return 1500 + 96
        }
    }
}

// MARK: - Server models

public struct DownloadSubtitle: Decodable, Hashable, Sendable {
    public let index: Int
    public let language: String
    public let title: String
    public let url: String

    private enum Keys: String, CodingKey { case index, language, title, url }

    public init(index: Int, language: String, title: String, url: String) {
        self.index = index
        self.language = language
        self.title = title
        self.url = url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        index = try c.decode(Int.self, forKey: .index)
        language = try c.decodeIfPresent(String.self, forKey: .language) ?? ""
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        url = try c.decodeIfPresent(String.self, forKey: .url) ?? ""
    }
}

/// One server-side download job (`GET /downloads`).
public struct ServerDownload: Decodable, Hashable, Identifiable, Sendable {
    public let id: String
    public let titleId: String
    public let kind: String
    public let title: String
    public let subtitle: String?
    public let quality: String
    public let requestedQuality: String
    /// queued, preparing, ready or failed.
    public let state: String
    public let progress: Double
    public let sizeBytes: Int64?
    public let estimatedBytes: Int64?
    public let durationMs: Int?
    public let fileUrl: String?
    public let subtitles: [DownloadSubtitle]
    public let error: String?

    private enum Keys: String, CodingKey {
        case id, titleId, kind, title, subtitle, quality, requestedQuality, state, progress
        case sizeBytes, estimatedBytes, durationMs, fileUrl, subtitles, error
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        titleId = try c.decode(String.self, forKey: .titleId)
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "movie"
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        subtitle = try c.decodeIfPresent(String.self, forKey: .subtitle)
        quality = try c.decodeIfPresent(String.self, forKey: .quality) ?? "high"
        requestedQuality = try c.decodeIfPresent(String.self, forKey: .requestedQuality) ?? ""
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "queued"
        progress = try c.decodeIfPresent(Double.self, forKey: .progress) ?? 0
        sizeBytes = try c.decodeIfPresent(Int64.self, forKey: .sizeBytes)
        estimatedBytes = try c.decodeIfPresent(Int64.self, forKey: .estimatedBytes)
        durationMs = try c.decodeIfPresent(Int.self, forKey: .durationMs)
        fileUrl = try c.decodeIfPresent(String.self, forKey: .fileUrl)
        subtitles = (try? c.decodeIfPresent([DownloadSubtitle].self, forKey: .subtitles)) ?? []
        error = try c.decodeIfPresent(String.self, forKey: .error)
    }
}

struct NewDownloadBody: Encodable {
    let quality: String
    let profile: PlayProfile
    let fileId: String?
}

struct OfflineProgressBody: Encodable {
    let positionMs: Int
    let played: Bool
    let at: String
}

extension TachyonClient {
    /// `POST /titles/{id}/downloads`. The server answers with the existing job when the same one is already there.
    public func createDownload(titleId: String, quality: DownloadQuality, fileId: String? = nil, profile: PlayProfile = .apple) async throws -> ServerDownload {
        try await post("/titles/\(Self.segment(titleId))/downloads", body: NewDownloadBody(quality: quality.rawValue, profile: profile, fileId: fileId))
    }

    /// `GET /downloads`: this profile's jobs, newest first.
    public func downloads() async throws -> [ServerDownload] {
        try await get("/downloads")
    }

    /// `DELETE /downloads/{id}`: cancels a running job or removes a finished one.
    public func deleteDownload(id: String) async throws {
        try await send("DELETE", "/downloads/\(Self.segment(id))")
    }

    /// `POST /titles/{id}/progress-offline`: what was watched offline, and when.
    public func reportOfflineProgress(titleId: String, positionMs: Int, played: Bool, at: Date) async throws {
        let body = OfflineProgressBody(positionMs: positionMs, played: played, at: OfflineLogic.timestamp(at))
        try await send("POST", "/titles/\(Self.segment(titleId))/progress-offline", body: try JSONEncoder().encode(body))
    }
}

// MARK: - Kept on the device

/// A subtitle file kept next to a download.
public struct LocalSub: Codable, Hashable, Sendable {
    public var index: Int
    public var language: String
    public var title: String
    /// Server path of the WebVTT file.
    public var url: String
    /// File name under the downloads folder once copied.
    public var fileName: String?

    public init(index: Int, language: String, title: String, url: String, fileName: String? = nil) {
        self.index = index
        self.language = language
        self.title = title
        self.url = url
        self.fileName = fileName
    }

    public var displayName: String {
        if !title.isEmpty { return title }
        return language.isEmpty ? "Track \(index)" : language.uppercased()
    }
}

public struct OfflineItem: Codable, Hashable, Identifiable, Sendable {
    public enum Phase: String, Codable, Sendable {
        /// The server is converting the file.
        case preparing
        /// The file is being copied to the device.
        case downloading
        case ready
        case failed
    }

    /// The server's download job id.
    public var id: String
    public var titleId: String
    public var kind: String
    public var title: String
    public var subtitle: String?
    public var quality: String
    public var phase: Phase
    public var progress: Double
    public var sizeBytes: Int64?
    public var durationMs: Int?
    /// File name under the downloads folder once copied.
    public var fileName: String?
    public var subtitles: [LocalSub]
    /// Where watching stopped (offline or online); used to resume.
    public var positionMs: Int
    public var watched: Bool
    public var error: String?
    public var createdAt: Date

    public init(
        id: String, titleId: String, kind: String = "movie", title: String, subtitle: String? = nil,
        quality: String, phase: Phase = .preparing, progress: Double = 0, sizeBytes: Int64? = nil,
        durationMs: Int? = nil, fileName: String? = nil, subtitles: [LocalSub] = [], positionMs: Int = 0,
        watched: Bool = false, error: String? = nil, createdAt: Date = Date()
    ) {
        self.id = id
        self.titleId = titleId
        self.kind = kind
        self.title = title
        self.subtitle = subtitle
        self.quality = quality
        self.phase = phase
        self.progress = progress
        self.sizeBytes = sizeBytes
        self.durationMs = durationMs
        self.fileName = fileName
        self.subtitles = subtitles
        self.positionMs = positionMs
        self.watched = watched
        self.error = error
        self.createdAt = createdAt
    }

    public var isPlayable: Bool { phase == .ready && fileName != nil }
}

/// What was watched offline and not yet sent.
public struct PendingProgress: Codable, Hashable, Sendable {
    public var titleId: String
    public var positionMs: Int
    public var played: Bool
    public var at: Date

    public init(titleId: String, positionMs: Int, played: Bool, at: Date) {
        self.titleId = titleId
        self.positionMs = positionMs
        self.played = played
        self.at = at
    }
}

public struct OfflineIndex: Codable, Equatable, Sendable {
    public var items: [OfflineItem] = []
    public var pending: [PendingProgress] = []
    public init(items: [OfflineItem] = [], pending: [PendingProgress] = []) {
        self.items = items
        self.pending = pending
    }
}

// MARK: - Logic

public enum OfflineLogic {
    static let stamp: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    /// RFC 3339 with milliseconds, as `progress-offline` takes it.
    public static func timestamp(_ date: Date) -> String { stamp.string(from: date) }

    /// Estimated size: `(video + audio) kbps x duration x 1.03` for a conversion, the source size for an original.
    public static func estimateBytes(_ quality: DownloadQuality, durationMs: Int?, sourceBytes: Int? = nil) -> Int64? {
        guard let kbps = quality.totalKbps else { return sourceBytes.map(Int64.init) }
        guard let durationMs, durationMs > 0 else { return nil }
        let seconds = Double(durationMs) / 1000
        return Int64(Double(kbps) * 1000 / 8 * seconds * 1.03)
    }

    public static func sizeText(_ bytes: Int64?) -> String {
        guard let bytes, bytes > 0 else { return "" }
        return ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
    }

    /// Adds one report to the queue: a title has at most one, and the newer of two wins.
    public static func merge(_ pending: [PendingProgress], adding p: PendingProgress) -> [PendingProgress] {
        var out = pending
        if let i = out.firstIndex(where: { $0.titleId == p.titleId }) {
            if out[i].at <= p.at { out[i] = p }
        } else {
            out.append(p)
        }
        return out
    }

    /// Where to resume: nothing near the start or the end counts.
    public static func resumeMs(positionMs: Int, durationMs: Int?) -> Int {
        guard positionMs > 5_000 else { return 0 }
        if let d = durationMs, d > 0, Double(positionMs) / Double(d) >= 0.95 { return 0 }
        return positionMs
    }

    /// Watched once within the last 5% (or the last minute of a short one).
    public static func isPlayed(positionMs: Int, durationMs: Int?) -> Bool {
        guard let d = durationMs, d > 0 else { return false }
        return Double(positionMs) / Double(d) >= 0.95
    }

    /// True for errors that mean "no connection" (as opposed to the server saying no).
    public static func isOffline(_ error: Error) -> Bool {
        if let e = error as? ApiError { return e.status == 0 && e.code == "transport" }
        return error is URLError
    }

    /// Whether a failed report should stay queued (offline, server trouble, rate limits) or be dropped (the title is gone, not allowed).
    public static func keepsPending(status: Int) -> Bool {
        status == 0 || status >= 500 || status == 401 || status == 408 || status == 429
    }

    /// Maps the server's job to what the device shows.
    public static func phase(for job: ServerDownload) -> OfflineItem.Phase {
        switch job.state {
        case "ready": return .downloading
        case "failed": return .failed
        default: return .preparing
        }
    }
}

// MARK: - Store

/// The downloads folder (`Application Support/Tachyon/Downloads`): a JSON index, the videos and the subtitle files.
public final class OfflineStore: @unchecked Sendable {
    public let directory: URL
    private let lock = NSLock()
    private var index: OfflineIndex

    private var indexURL: URL { directory.appendingPathComponent("index.json") }

    public static func defaultDirectory() -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("Tachyon", isDirectory: true).appendingPathComponent("Downloads", isDirectory: true)
    }

    public init(directory: URL = OfflineStore.defaultDirectory()) {
        self.directory = directory
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var dir = directory
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? dir.setResourceValues(values)
        if let data = try? Data(contentsOf: directory.appendingPathComponent("index.json")),
           let decoded = try? JSONDecoder().decode(OfflineIndex.self, from: data) {
            index = decoded
        } else {
            index = OfflineIndex()
        }
    }

    public var items: [OfflineItem] { lock.locked { index.items } }
    public var pending: [PendingProgress] { lock.locked { index.pending } }

    public func item(id: String) -> OfflineItem? { items.first { $0.id == id } }

    /// The newest download of a title, if any.
    public func item(titleId: String) -> OfflineItem? {
        items.filter { $0.titleId == titleId }.max { $0.createdAt < $1.createdAt }
    }

    public func upsert(_ item: OfflineItem) {
        lock.locked {
            if let i = index.items.firstIndex(where: { $0.id == item.id }) {
                index.items[i] = item
            } else {
                index.items.insert(item, at: 0)
            }
            save()
        }
    }

    /// Changes one item in place; returns it, or nil when it is gone.
    @discardableResult
    public func update(id: String, _ change: (inout OfflineItem) -> Void) -> OfflineItem? {
        lock.locked {
            guard let i = index.items.firstIndex(where: { $0.id == id }) else { return nil }
            change(&index.items[i])
            save()
            return index.items[i]
        }
    }

    /// Forgets the item and deletes its files.
    public func remove(id: String) {
        let gone: OfflineItem? = lock.locked {
            guard let i = index.items.firstIndex(where: { $0.id == id }) else { return nil }
            let item = index.items.remove(at: i)
            save()
            return item
        }
        guard let gone else { return }
        if let f = gone.fileName { try? FileManager.default.removeItem(at: directory.appendingPathComponent(f)) }
        for s in gone.subtitles {
            if let f = s.fileName { try? FileManager.default.removeItem(at: directory.appendingPathComponent(f)) }
        }
    }

    public static func videoName(id: String) -> String { "\(safe(id)).mp4" }
    public static func subtitleName(id: String, index: Int) -> String { "\(safe(id))-\(index).vtt" }

    private static func safe(_ s: String) -> String {
        String(s.map { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" ? $0 : "_" })
    }

    public func videoURL(_ item: OfflineItem) -> URL? {
        item.fileName.map { directory.appendingPathComponent($0) }
    }

    public func fileURL(named name: String) -> URL { directory.appendingPathComponent(name) }

    /// Remembers where watching stopped and queues the report for the server.
    public func recordWatch(titleId: String, positionMs: Int, played: Bool, at: Date = Date()) {
        lock.locked {
            for i in index.items.indices where index.items[i].titleId == titleId {
                index.items[i].positionMs = played ? 0 : positionMs
                index.items[i].watched = played || index.items[i].watched
            }
            index.pending = OfflineLogic.merge(index.pending, adding: PendingProgress(titleId: titleId, positionMs: positionMs, played: played, at: at))
            save()
        }
    }

    /// Drops a report once the server has it (unless a newer one has been queued since).
    public func acknowledge(_ p: PendingProgress) {
        lock.locked {
            index.pending.removeAll { $0 == p }
            save()
        }
    }

    private func save() {
        guard let data = try? JSONEncoder().encode(index) else { return }
        try? data.write(to: indexURL, options: .atomic)
    }
}

extension NSLock {
    func locked<T>(_ body: () -> T) -> T {
        lock()
        defer { unlock() }
        return body()
    }
}

// MARK: - Sync

public enum OfflineSync {
    /// Sends the queued offline progress. Stops at the first sign of no connection. Returns how many were accepted.
    @discardableResult
    public static func flush(store: OfflineStore, client: TachyonClient) async -> Int {
        var sent = 0
        for p in store.pending {
            do {
                try await client.reportOfflineProgress(titleId: p.titleId, positionMs: p.positionMs, played: p.played, at: p.at)
                store.acknowledge(p)
                sent += 1
            } catch let e as ApiError {
                if OfflineLogic.keepsPending(status: e.status) {
                    if e.status == 0 || e.status == 401 { break }
                } else {
                    store.acknowledge(p)
                }
            } catch {
                break
            }
        }
        return sent
    }
}

// MARK: - Connectivity

/// Whether the device has a network, and whether it is a metered one (cellular, personal hotspot).
public final class Connectivity: @unchecked Sendable {
    public private(set) var isOnline = true
    public private(set) var isExpensive = false
    /// Called on a background queue with `(isOnline, isExpensive)` whenever the path changes.
    public var onChange: ((Bool, Bool) -> Void)?
    private let monitor = NWPathMonitor()

    public init() {
        monitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            self.isOnline = path.status == .satisfied
            self.isExpensive = path.isExpensive
            self.onChange?(self.isOnline, self.isExpensive)
        }
        monitor.start(queue: DispatchQueue(label: "app.tachyon.connectivity"))
    }

    deinit { monitor.cancel() }
}

// MARK: - Transfers

/// Copies download files with a background URLSession, so a transfer continues with the app closed.
public final class DownloadEngine: NSObject, URLSessionDownloadDelegate, @unchecked Sendable {
    public enum Event {
        /// `fraction` of the video (0 when the size is unknown).
        case progress(id: String, fraction: Double)
        case finished(id: String)
        case subtitleFinished(id: String, index: Int)
        case failed(id: String, message: String)
    }

    public static let sessionIdentifier = "app.tachyon.downloads"

    public var onEvent: ((Event) -> Void)?
    /// Where a finished file goes: `(jobId, subtitleIndex)`; nil subtitle index is the video.
    public var destination: ((String, Int?) -> URL?)?
    /// Set by the app delegate when the system relaunches the app for finished transfers.
    public var backgroundCompletion: (() -> Void)?

    private var session: URLSession!

    public init(identifier: String = DownloadEngine.sessionIdentifier) {
        super.init()
        let config = URLSessionConfiguration.background(withIdentifier: identifier)
        config.sessionSendsLaunchEvents = true
        config.isDiscretionary = false
        config.waitsForConnectivity = true
        session = URLSession(configuration: config, delegate: self, delegateQueue: nil)
    }

    /// Tags: the job id, or `id#index` for a subtitle file.
    static func tag(_ id: String, _ sub: Int?) -> String {
        sub.map { "\(id)#\($0)" } ?? id
    }

    public static func parse(_ tag: String) -> (id: String, sub: Int?) {
        let parts = tag.components(separatedBy: "#")
        if parts.count == 2, let n = Int(parts[1]) { return (parts[0], n) }
        return (tag, nil)
    }

    /// Starts copying `url`. `wifiOnly` keeps the transfer off cellular (it waits for Wi-Fi).
    public func start(id: String, subtitle: Int? = nil, url: URL, token: String?, profileId: String?, wifiOnly: Bool) {
        var req = URLRequest(url: url)
        req.allowsCellularAccess = !wifiOnly
        if let token { req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let profileId { req.setValue(profileId, forHTTPHeaderField: "X-Tachyon-Profile") }
        let task = session.downloadTask(with: req)
        task.taskDescription = Self.tag(id, subtitle)
        task.resume()
    }

    /// The tags of transfers the system is still running (after a relaunch).
    public func runningTags() async -> Set<String> {
        let tasks = await session.allTasks
        return Set(tasks.compactMap { $0.taskDescription })
    }

    /// Stops the video and subtitle transfers of one job.
    public func cancel(id: String) {
        session.getAllTasks { tasks in
            for t in tasks where Self.parse(t.taskDescription ?? "").id == id { t.cancel() }
        }
    }

    // MARK: URLSessionDownloadDelegate

    public func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData bytesWritten: Int64, totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64) {
        let (id, sub) = Self.parse(downloadTask.taskDescription ?? "")
        guard sub == nil, !id.isEmpty else { return }
        let fraction = totalBytesExpectedToWrite > 0 ? Double(totalBytesWritten) / Double(totalBytesExpectedToWrite) : 0
        onEvent?(.progress(id: id, fraction: min(1, max(0, fraction))))
    }

    public func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL) {
        let (id, sub) = Self.parse(downloadTask.taskDescription ?? "")
        guard !id.isEmpty else { return }
        if let http = downloadTask.response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
            onEvent?(.failed(id: id, message: "The server answered \(http.statusCode)."))
            return
        }
        guard let dest = destination?(id, sub) else {
            onEvent?(.failed(id: id, message: "No place to keep the file."))
            return
        }
        do {
            try? FileManager.default.removeItem(at: dest)
            try FileManager.default.createDirectory(at: dest.deletingLastPathComponent(), withIntermediateDirectories: true)
            try FileManager.default.moveItem(at: location, to: dest)
        } catch {
            onEvent?(.failed(id: id, message: "Could not save the file: \(error.localizedDescription)"))
            return
        }
        if let sub { onEvent?(.subtitleFinished(id: id, index: sub)) } else { onEvent?(.finished(id: id)) }
    }

    public func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard let error else { return }
        let (id, sub) = Self.parse(task.taskDescription ?? "")
        guard !id.isEmpty else { return }
        if (error as? URLError)?.code == .cancelled { return }
        // A missing subtitle file never fails the video.
        if sub != nil { return }
        onEvent?(.failed(id: id, message: error.localizedDescription))
    }

    public func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
        DispatchQueue.main.async { [weak self] in
            self?.backgroundCompletion?()
            self?.backgroundCompletion = nil
        }
    }
}
