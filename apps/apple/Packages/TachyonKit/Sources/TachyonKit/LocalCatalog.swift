import Foundation
import CryptoKit

// Local media (no server): the catalog of what's on a USB drive or share, how it's laid out, the scan
// that builds it, and watched/resume state. Mirrors apps/android/.../local/*.kt.

/// A folder the person picked (a USB drive, a share mounted in Files, a folder on the Mac).
public struct LocalRoot: Codable, Hashable, Sendable {
    public var id: String
    /// What's needed to open it again (a security-scoped bookmark, base64).
    public var address: String
    public var name: String
    public var scannedAt: Double
    public init(id: String, address: String, name: String, scannedAt: Double = 0) {
        self.id = id; self.address = address; self.name = name; self.scannedAt = scannedAt
    }
}

/// One playable file with what its name and folders say about it.
public struct LocalItem: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var rootId: String
    /// Folders and file name from the root, joined with "/".
    public var path: String
    public var uri: String
    public var size: Int64
    public var modified: Double
    public var kind: String
    public var title: String
    public var year: Int?
    public var show: String?
    public var season: Int?
    public var episode: Int?
    public var artist: String?
    public var album: String?
    public var track: Int?
    public var disc: Int?
    /// Picture next to the file (poster.jpg, folder.jpg, cover.jpg), if any.
    public var art: String?
    /// False while the drive isn't there: kept in the library, shown greyed out.
    public var present: Bool

    public init(id: String, rootId: String, path: String, uri: String, size: Int64 = 0, modified: Double = 0, kind: String, title: String,
                year: Int? = nil, show: String? = nil, season: Int? = nil, episode: Int? = nil, artist: String? = nil, album: String? = nil,
                track: Int? = nil, disc: Int? = nil, art: String? = nil, present: Bool = true) {
        self.id = id; self.rootId = rootId; self.path = path; self.uri = uri; self.size = size; self.modified = modified
        self.kind = kind; self.title = title; self.year = year; self.show = show; self.season = season; self.episode = episode
        self.artist = artist; self.album = album; self.track = track; self.disc = disc; self.art = art; self.present = present
    }
    public var isAudio: Bool { kind == LocalKind.track }
}

public struct LocalCatalog: Codable, Equatable, Sendable {
    public var roots: [LocalRoot]
    public var items: [LocalItem]
    public init(roots: [LocalRoot] = [], items: [LocalItem] = []) { self.roots = roots; self.items = items }

    public func withRoot(_ root: LocalRoot, scanned: [LocalItem]) -> LocalCatalog {
        LocalCatalog(roots: roots.filter { $0.id != root.id } + [root], items: items.filter { $0.rootId != root.id } + scanned)
    }
    /// The drive wasn't readable: keep what we know, but mark it as not connected.
    public func markAbsent(_ rootId: String) -> LocalCatalog {
        var c = self
        c.items = items.map { var i = $0; if i.rootId == rootId { i.present = false }; return i }
        return c
    }
    public func withoutRoot(_ rootId: String) -> LocalCatalog {
        LocalCatalog(roots: roots.filter { $0.id != rootId }, items: items.filter { $0.rootId != rootId })
    }

    private static func sha(_ s: String) -> String {
        Insecure.SHA1.hash(data: Data(s.utf8)).map { String(format: "%02x", $0) }.joined()
    }
    public static func itemId(rootId: String, path: String) -> String { String(sha("\(rootId)|\(path)").prefix(16)) }
    public static func rootId(address: String) -> String { String(sha(address).prefix(12)) }
}

/// The catalog on disk: one JSON file, written whole and swapped in so a crash can't leave half of it.
public struct LocalCatalogStore: Sendable {
    public let file: URL
    public init(file: URL) { self.file = file }

    public func load() -> LocalCatalog {
        guard let data = try? Data(contentsOf: file), let c = try? JSONDecoder().decode(LocalCatalog.self, from: data) else { return LocalCatalog() }
        return c
    }
    public func save(_ catalog: LocalCatalog) throws {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try JSONEncoder().encode(catalog).write(to: file, options: .atomic)
    }
}

// MARK: - how the library is laid out

public struct LocalShow: Equatable, Sendable {
    public let name: String
    public let seasons: [(season: Int, episodes: [LocalItem])]
    public let art: String?
    public var episodeCount: Int { seasons.reduce(0) { $0 + $1.episodes.count } }
    public static func == (a: LocalShow, b: LocalShow) -> Bool {
        a.name == b.name && a.art == b.art && a.seasons.map { $0.season } == b.seasons.map { $0.season }
            && a.seasons.map { $0.episodes } == b.seasons.map { $0.episodes }
    }
}

public struct LocalAlbum: Equatable, Sendable {
    public let artist: String?
    public let name: String
    public let year: Int?
    public let tracks: [LocalItem]
    public let art: String?
}

public enum LocalLibrary {
    private static func key(_ s: String?) -> String { (s ?? "").lowercased().filter { $0.isLetter || $0.isNumber } }

    public static func movies(_ items: [LocalItem]) -> [LocalItem] {
        items.filter { $0.kind == LocalKind.movie }.sorted { ($0.title.lowercased(), $0.year ?? 0) < ($1.title.lowercased(), $1.year ?? 0) }
    }
    /// Videos with nothing to say about them (clips, home videos).
    public static func otherVideos(_ items: [LocalItem]) -> [LocalItem] {
        items.filter { $0.kind == LocalKind.video }.sorted { $0.title.lowercased() < $1.title.lowercased() }
    }

    /// Episodes grouped by show (names that differ only in case or punctuation are one show), seasons and episodes in order.
    public static func shows(_ items: [LocalItem]) -> [LocalShow] {
        let eps = items.filter { $0.kind == LocalKind.episode }
        return Dictionary(grouping: eps) { key($0.show ?? "Unknown show") }.values.map { group in
            var counts: [String: Int] = [:]
            for e in group { counts[e.show ?? "Unknown show", default: 0] += 1 }
            let name = counts.max { ($0.value, $1.key) < ($1.value, $0.key) }!.key
            let bySeason = Dictionary(grouping: group) { $0.season ?? 1 }
            let seasons = bySeason.keys.sorted().map { s in
                (season: s, episodes: bySeason[s]!.sorted { ($0.episode ?? Int.max, $0.title.lowercased()) < ($1.episode ?? Int.max, $1.title.lowercased()) })
            }
            return LocalShow(name: name, seasons: seasons, art: group.compactMap { $0.art }.first)
        }.sorted { $0.name.lowercased() < $1.name.lowercased() }
    }

    /// Tracks grouped by album (same artist and album name), in disc and track order.
    public static func albums(_ items: [LocalItem]) -> [LocalAlbum] {
        let tracks = items.filter { $0.kind == LocalKind.track }
        return Dictionary(grouping: tracks) { key($0.artist) + "|" + key($0.album ?? "Unknown album") }.values.map { t in
            let sorted = t.sorted {
                ($0.disc ?? 1, $0.track ?? Int.max, $0.title.lowercased()) < ($1.disc ?? 1, $1.track ?? Int.max, $1.title.lowercased())
            }
            return LocalAlbum(artist: t[0].artist, name: t[0].album ?? "Unknown album", year: t.compactMap { $0.year }.first, tracks: sorted, art: t.compactMap { $0.art }.first)
        }.sorted { ((($0.artist ?? "").lowercased()), $0.name.lowercased()) < ((($1.artist ?? "").lowercased()), $1.name.lowercased()) }
    }
}

// MARK: - scanning

/// One thing in a folder, as a file source reports it.
public struct LocalFileEntry: Sendable {
    public var name: String
    public var isDirectory: Bool
    public var size: Int64
    public var modified: Double
    public var uri: String
    /// What to pass to `children` to list it (a path, for folders).
    public var handle: String
    public init(name: String, isDirectory: Bool, size: Int64, modified: Double, uri: String, handle: String) {
        self.name = name; self.isDirectory = isDirectory; self.size = size; self.modified = modified; self.uri = uri; self.handle = handle
    }
}

/// Somewhere files can be listed. `children(nil)` lists the root.
public protocol LocalFileSource {
    func children(_ handle: String?) throws -> [LocalFileEntry]
}

/// A folder on disk: a USB drive or share the system has mounted (the caller holds the security scope).
public struct FolderFileSource: LocalFileSource {
    public let root: URL
    public init(root: URL) { self.root = root }
    public func children(_ handle: String?) throws -> [LocalFileEntry] {
        let dir = handle.map { URL(fileURLWithPath: $0, isDirectory: true) } ?? root
        let keys: [URLResourceKey] = [.isDirectoryKey, .fileSizeKey, .contentModificationDateKey]
        let urls = try FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: keys, options: [])
        return urls.map { u in
            let v = try? u.resourceValues(forKeys: Set(keys))
            let isDir = v?.isDirectory ?? false
            return LocalFileEntry(name: u.lastPathComponent, isDirectory: isDir, size: Int64(v?.fileSize ?? 0),
                                  modified: v?.contentModificationDate?.timeIntervalSince1970 ?? 0, uri: u.absoluteString, handle: u.path)
        }
    }
}

public enum LocalScanner {
    /// Walks the whole tree (shallow files before deep ones) and builds the items. Unchanged files (same size and date) keep their
    /// earlier item, so a second scan of a big drive only lists folders. A folder that can't be listed is skipped; if the root can't
    /// be listed the error is thrown, so the caller can mark the drive as not connected.
    public static func scan(_ source: LocalFileSource, rootId: String, previous: [LocalItem] = [],
                            isActive: () -> Bool = { true }, onProgress: (Int) -> Void = { _ in }) throws -> [LocalItem] {
        var before: [String: LocalItem] = [:]
        for i in previous where i.rootId == rootId { before[i.path] = i }
        var out: [LocalItem] = []
        var queue: [(String?, [String])] = [(nil, [])]
        var head = 0
        var first = true
        var dirArt: [String: String] = [:]
        while head < queue.count && isActive() {
            let (handle, dirs) = queue[head]; head += 1
            let entries: [LocalFileEntry]
            do { entries = try source.children(handle) } catch {
                if first { throw error } else { continue }
            }
            first = false
            let own = pictureIn(entries)
            if let own { dirArt[dirs.joined(separator: "/")] = own }
            let parentArt: String? = dirs.isEmpty ? nil : dirArt[dirs.dropLast().joined(separator: "/")]
            for e in entries.sorted(by: { $0.name.lowercased() < $1.name.lowercased() }) {
                if e.name.hasPrefix(".") { continue }
                if e.isDirectory { queue.append((e.handle, dirs + [e.name])); continue }
                if !LocalNames.isVideo(e.name) && !LocalNames.isAudio(e.name) { continue }
                let path = (dirs + [e.name]).joined(separator: "/")
                if var old = before[path], old.size == e.size, old.modified == e.modified {
                    old.uri = e.uri; old.present = true; old.art = artFor(old.kind, own, parentArt)
                    out.append(old)
                } else {
                    let p = LocalNames.parse(dirs: dirs, fileName: e.name)
                    out.append(LocalItem(id: LocalCatalog.itemId(rootId: rootId, path: path), rootId: rootId, path: path, uri: e.uri, size: e.size,
                                         modified: e.modified, kind: p.kind, title: p.title, year: p.year, show: p.show, season: p.season,
                                         episode: p.episode, artist: p.artist, album: p.album, track: p.track, disc: p.disc,
                                         art: artFor(p.kind, own, parentArt)))
                }
                if out.count % 50 == 0 { onProgress(out.count) }
            }
        }
        onProgress(out.count)
        return out
    }

    /// poster.jpg, folder.jpg, cover.png and so on in this folder: the best by `LocalNames.posterNames`.
    private static func pictureIn(_ entries: [LocalFileEntry]) -> String? {
        let pics = entries.filter { !$0.isDirectory && LocalNames.imageExt.contains(LocalNames.fileExtension($0.name)) }
        for n in LocalNames.posterNames {
            if let p = pics.first(where: { ($0.name as NSString).deletingPathExtension.lowercased() == n }) { return p.uri }
        }
        return nil
    }

    /// A picture in the file's own folder; episodes and tracks (in Season or Disc folders) fall back to the folder above.
    private static func artFor(_ kind: String, _ own: String?, _ parentArt: String?) -> String? {
        own ?? ((kind == LocalKind.episode || kind == LocalKind.track) ? parentArt : nil)
    }
}

// MARK: - watched and resume

/// Where someone is in one local file. Kept on the device only.
public struct LocalProgress: Codable, Equatable, Sendable {
    public var positionMs: Int64 = 0
    public var durationMs: Int64 = 0
    public var watched = false
    public var updatedAt: Double = 0
    public init(positionMs: Int64 = 0, durationMs: Int64 = 0, watched: Bool = false, updatedAt: Double = 0) {
        self.positionMs = positionMs; self.durationMs = durationMs; self.watched = watched; self.updatedAt = updatedAt
    }
}

/// Watched and resume points for local files, by item id (so a rescan keeps them). A file counts as watched once 90% of it has played.
public final class LocalStateStore: @unchecked Sendable {
    public static let watchedPercent: Int64 = 90
    public static let minResumeMs: Int64 = 10_000
    private let file: URL
    private let now: () -> Double
    private let lock = NSLock()
    private var map: [String: LocalProgress]

    public init(file: URL, now: @escaping () -> Double = { Date().timeIntervalSince1970 }) {
        self.file = file; self.now = now
        map = (try? JSONDecoder().decode([String: LocalProgress].self, from: Data(contentsOf: file))) ?? [:]
    }

    public func get(_ id: String) -> LocalProgress? { lock.withLock { map[id] } }

    /// Call while playing and when stopping.
    public func record(_ id: String, positionMs: Int64, durationMs: Int64) {
        lock.withLock {
            let done = durationMs > 0 && positionMs * 100 >= durationMs * Self.watchedPercent
            map[id] = LocalProgress(positionMs: done ? 0 : positionMs, durationMs: durationMs, watched: done || map[id]?.watched == true, updatedAt: now())
            save()
        }
    }

    public func setWatched(_ id: String, _ watched: Bool) {
        lock.withLock {
            var p = map[id] ?? LocalProgress()
            p.watched = watched; p.positionMs = 0; p.updatedAt = now()
            map[id] = p
            save()
        }
    }

    /// Where to start: the saved point, or the start when there's nothing worth resuming.
    public func resumeAt(_ id: String) -> Int64 {
        lock.withLock { if let p = map[id]?.positionMs, p >= Self.minResumeMs { return p } else { return 0 } }
    }

    /// Started and not finished, most recently played first (music is left out).
    public func continueWatching(_ items: [LocalItem]) -> [LocalItem] {
        lock.withLock {
            let byId = Dictionary(items.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
            return map.filter { $0.value.positionMs >= Self.minResumeMs && !$0.value.watched && byId[$0.key]?.kind != LocalKind.track }
                .sorted { $0.value.updatedAt > $1.value.updatedAt }
                .compactMap { byId[$0.key] }
        }
    }

    public func forget(_ ids: [String]) {
        lock.withLock { let n = map.count; ids.forEach { map[$0] = nil }; if map.count != n { save() } }
    }

    private func save() {
        try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        if let data = try? JSONEncoder().encode(map) { try? data.write(to: file, options: .atomic) }
    }
}
