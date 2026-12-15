import Foundation

/// What the rows showed and what happened (`POST /events/impressions`): each title card that was
/// at least half on screen, for how long, how long it held focus, where it sat in its row, and
/// whether it was opened. Ranking learns from it on the server: passed over again and again
/// sinks, a long look counts as interest. Gathered here and sent in batches by the app.
public final class ImpressionLog: @unchecked Sendable {
    public static let shared = ImpressionLog()

    struct Item: Encodable, Equatable {
        let titleId: String
        let surface: String
        var slot: Int
        var visibleMs: Int = 0
        var focusMs: Int = 0
        var opened = false
    }

    private let lock = NSLock()
    private var pending: [String: Item] = [:]
    private var order: [String] = []
    /// Where each title was last on screen, so opening its page counts for that row.
    private var lastSeen: [String: (surface: String, slot: Int, at: Date)] = [:]

    public init() {}

    public func record(titleId: String, surface: String, slot: Int, visibleMs: Int = 0, focusMs: Int = 0, opened: Bool = false) {
        guard visibleMs >= 1000 || focusMs > 0 || opened else { return }
        lock.lock(); defer { lock.unlock() }
        let key = surface + "|" + titleId
        var it = pending[key] ?? { order.append(key); return Item(titleId: titleId, surface: surface, slot: slot) }()
        it.slot = min(it.slot, slot)
        it.visibleMs = min(60_000, it.visibleMs + visibleMs)
        it.focusMs = min(60_000, it.focusMs + focusMs)
        it.opened = it.opened || opened
        pending[key] = it
    }

    /// A card for `titleId` is on screen in `surface` (see `opened`).
    public func onScreen(titleId: String, surface: String, slot: Int) {
        lock.lock(); defer { lock.unlock() }
        lastSeen[titleId] = (surface, slot, Date())
        if lastSeen.count > 2000 { lastSeen.removeAll(keepingCapacity: true) }
    }

    /// A title page opened: it counts as opened from the row it was last on screen in, if that was
    /// in the last two minutes (pages opened from search or a link don't count).
    public func opened(titleId: String) {
        lock.lock()
        let seen = lastSeen[titleId]
        lock.unlock()
        guard let seen, Date().timeIntervalSince(seen.at) < 120 else { return }
        record(titleId: titleId, surface: seen.surface, slot: seen.slot, opened: true)
    }

    /// The batch to send (JSON), or nil when there is nothing; what it returns is no longer pending.
    public func take() -> Data? {
        lock.lock(); defer { lock.unlock() }
        guard !order.isEmpty else { return nil }
        let keys = Array(order.prefix(300))
        order.removeFirst(keys.count)
        let items = keys.compactMap { pending.removeValue(forKey: $0) }
        struct Batch: Encodable { let items: [Item] }
        return try? JSONEncoder().encode(Batch(items: items))
    }
}

public extension TachyonClient {
    /// What the rows showed and what happened (see `ImpressionLog`).
    func reportImpressions(_ body: Data) async throws {
        _ = try await send("POST", "/events/impressions", body: body)
    }
}
