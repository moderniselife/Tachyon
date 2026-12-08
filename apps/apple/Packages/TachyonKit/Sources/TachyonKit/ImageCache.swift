import Foundation
import CryptoKit

/// Two-level image cache: NSCache in memory, files in Caches on disk.
public final class ImageCache: @unchecked Sendable {
    public static let shared = ImageCache()

    private let memory = NSCache<NSString, NSData>()
    private let directory: URL
    private let session: URLSession
    private var inflight: [String: Task<Data?, Never>] = [:]
    private let lock = NSLock()

    public init(directory: URL? = nil, session: URLSession = .shared) {
        let base = directory ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("TachyonImages", isDirectory: true)
        self.directory = base
        self.session = session
        memory.totalCostLimit = 96 * 1024 * 1024
        try? FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
    }

    /// Cache key ignores the token so a re-login does not refetch every image.
    public static func key(for url: URL) -> String {
        var comps = URLComponents(url: url, resolvingAgainstBaseURL: false)
        let kept = comps?.queryItems?.filter { $0.name != "token" }
        comps?.queryItems = kept
        let s = comps?.url?.absoluteString ?? url.absoluteString
        let digest = SHA256.hash(data: Data(s.utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    public func cachedData(for url: URL) -> Data? {
        let key = Self.key(for: url)
        if let d = memory.object(forKey: key as NSString) { return d as Data }
        let file = directory.appendingPathComponent(key)
        if let d = try? Data(contentsOf: file) {
            memory.setObject(d as NSData, forKey: key as NSString, cost: d.count)
            return d
        }
        return nil
    }

    private func task(for url: URL, key: String) -> Task<Data?, Never> {
        lock.lock()
        defer { lock.unlock() }
        if let existing = inflight[key] { return existing }
        let t = Task { [session, directory, memory] () -> Data? in
            guard let result = try? await session.data(from: url),
                  let http = result.1 as? HTTPURLResponse, (200..<300).contains(http.statusCode), !result.0.isEmpty else { return nil }
            memory.setObject(result.0 as NSData, forKey: key as NSString, cost: result.0.count)
            try? result.0.write(to: directory.appendingPathComponent(key), options: .atomic)
            return result.0
        }
        inflight[key] = t
        return t
    }

    private func finish(key: String) {
        lock.lock()
        inflight[key] = nil
        lock.unlock()
    }

    public func data(for url: URL) async -> Data? {
        if let d = cachedData(for: url) { return d }
        let key = Self.key(for: url)
        let result = await task(for: url, key: key).value
        finish(key: key)
        return result
    }

    public func clear() {
        memory.removeAllObjects()
        try? FileManager.default.removeItem(at: directory)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }
}
