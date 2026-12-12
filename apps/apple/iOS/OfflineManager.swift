import SwiftUI
#if canImport(UIKit)
import UIKit
#endif
import TachyonKit
import Observation

/// One background session for the whole app. The app delegate hands it the system's completion handler.
let sharedDownloadEngine = DownloadEngine()

#if os(iOS)
final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(_ application: UIApplication, handleEventsForBackgroundURLSession identifier: String, completionHandler: @escaping () -> Void) {
        guard identifier == DownloadEngine.sessionIdentifier else {
            completionHandler()
            return
        }
        sharedDownloadEngine.backgroundCompletion = completionHandler
    }
}
#endif

/// Offline downloads on this device: asks the server for a file, copies it with a background URLSession,
/// keeps the list in `OfflineStore`, and sends what was watched offline when the network is back.
@MainActor
@Observable
final class OfflineManager {
    /// Everything kept or being fetched, newest first.
    var items: [OfflineItem] = []
    /// 0...1 of the server's conversion (`preparing`) or of the copy to this device (`downloading`).
    var fractions: [String: Double] = [:]
    var online = true
    var expensive = false
    var wifiOnly: Bool
    /// A short message for an alert (a request that failed).
    var message: String?

    @ObservationIgnored let store: OfflineStore
    @ObservationIgnored private let engine = sharedDownloadEngine
    @ObservationIgnored private let connectivity = Connectivity()
    @ObservationIgnored private let settings: AppSettings
    @ObservationIgnored private weak var app: AppModel?
    @ObservationIgnored private var started = Set<String>()
    @ObservationIgnored private var pollTask: Task<Void, Never>?

    init(settings: AppSettings = AppSettings(), store: OfflineStore = OfflineStore()) {
        self.settings = settings
        self.store = store
        self.wifiOnly = settings.downloadWifiOnly
        self.items = store.items
        engine.destination = { id, sub in
            if let sub { return store.fileURL(named: OfflineStore.subtitleName(id: id, index: sub)) }
            return store.fileURL(named: OfflineStore.videoName(id: id))
        }
        engine.onEvent = { [weak self] event in
            Task { @MainActor in self?.handle(event) }
        }
        connectivity.onChange = { [weak self] isOnline, isExpensive in
            Task { @MainActor in self?.pathChanged(online: isOnline, expensive: isExpensive) }
        }
        online = connectivity.isOnline
        expensive = connectivity.isExpensive
    }

    func attach(_ app: AppModel) {
        self.app = app
    }

    // MARK: Queries

    func item(forTitle id: String) -> OfflineItem? { items.first { $0.titleId == id } }

    var hasItems: Bool { !items.isEmpty }

    var totalBytes: Int64 {
        items.filter { $0.phase == .ready }.reduce(0) { $0 + ($1.sizeBytes ?? 0) }
    }

    func fraction(_ item: OfflineItem) -> Double {
        switch item.phase {
        case .ready: return 1
        case .failed: return 0
        default: return fractions[item.id] ?? item.progress
        }
    }

    /// "Preparing on the server 42%", "Downloading 42%", "Waiting for Wi-Fi".
    func status(_ item: OfflineItem) -> String {
        switch item.phase {
        case .ready:
            return [OfflineLogic.sizeText(item.sizeBytes), item.quality.capitalized].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
        case .failed:
            return item.error ?? "Download failed"
        case .preparing:
            let pct = Int((fraction(item) * 100).rounded())
            return online ? (pct > 0 ? "Preparing on the server \(pct)%" : "Waiting for the server") : "Waiting for a connection"
        case .downloading:
            if !online { return "Waiting for a connection" }
            if wifiOnly && expensive { return "Waiting for Wi-Fi" }
            return "Downloading \(Int((fraction(item) * 100).rounded()))%"
        }
    }

    // MARK: Requests

    /// Asks the server for a file and starts copying it as soon as it is ready.
    func download(titleId: String, quality: DownloadQuality, fileId: String? = nil) async {
        guard let app, let client = app.client else { return }
        do {
            let job = try await client.createDownload(titleId: titleId, quality: quality, fileId: fileId)
            if let existing = store.item(id: job.id), existing.phase != .failed {
                reload()
            } else {
                store.upsert(OfflineItem(
                    id: job.id, titleId: job.titleId, kind: job.kind, title: job.title, subtitle: job.subtitle,
                    quality: job.quality, phase: OfflineLogic.phase(for: job), progress: job.progress,
                    sizeBytes: job.sizeBytes ?? job.estimatedBytes, durationMs: job.durationMs,
                    subtitles: job.subtitles.map { LocalSub(index: $0.index, language: $0.language, title: $0.title, url: $0.url) },
                    error: job.state == "failed" ? job.error : nil
                ))
                reload()
            }
            if job.state == "ready" { startTransfer(job) }
            startPolling()
        } catch {
            app.handle(error)
            message = error.localizedDescription
        }
    }

    /// Removes a download from this device and asks the server to drop the job.
    func delete(_ item: OfflineItem) {
        engine.cancel(id: item.id)
        started.remove(item.id)
        fractions[item.id] = nil
        store.remove(id: item.id)
        reload()
        if let client = app?.client {
            let id = item.id
            Task { try? await client.deleteDownload(id: id) }
        }
    }

    /// Asks again for a download that failed.
    func retry(_ item: OfflineItem) async {
        let quality = DownloadQuality(rawValue: item.quality) ?? .high
        let titleId = item.titleId
        delete(item)
        await download(titleId: titleId, quality: quality)
    }

    func setWifiOnly(_ on: Bool) {
        wifiOnly = on
        settings.downloadWifiOnly = on
        // Transfers already running keep the old rule: start them again under the new one.
        for item in items where item.phase == .downloading {
            engine.cancel(id: item.id)
            started.remove(item.id)
        }
        Task { await refresh() }
    }

    func clearMessage() { message = nil }

    // MARK: Watching offline

    /// Where watching stopped, kept now and sent to the server when there is a connection.
    func recordWatch(titleId: String, positionMs: Int, durationMs: Int?, finished: Bool = false) {
        let played = finished || OfflineLogic.isPlayed(positionMs: positionMs, durationMs: durationMs)
        store.recordWatch(titleId: titleId, positionMs: positionMs, played: played)
        reload()
    }

    func syncProgress() async {
        guard online, let client = app?.client, !store.pending.isEmpty else { return }
        await OfflineSync.flush(store: store, client: client)
    }

    // MARK: Refresh

    /// Call when the app is ready (signed in) and when it comes to the front.
    func resume() async {
        await refresh()
        await syncProgress()
        if items.contains(where: { $0.phase == .preparing || $0.phase == .downloading }) { startPolling() }
    }

    func refresh() async {
        guard online, let client = app?.client else { return }
        let active = items.filter { $0.phase == .preparing || $0.phase == .downloading }
        guard !active.isEmpty else { return }
        let running = Set(await engine.runningTags().map { DownloadEngine.parse($0).id })
        let jobs: [ServerDownload]
        do {
            jobs = try await client.downloads()
        } catch {
            if !OfflineLogic.isOffline(error) { app?.handle(error) }
            return
        }
        for item in active {
            guard let job = jobs.first(where: { $0.id == item.id }) else {
                if item.phase == .preparing || !running.contains(item.id) {
                    fail(item.id, "The server no longer has this download.")
                }
                continue
            }
            switch job.state {
            case "failed":
                fail(item.id, job.error ?? "The server could not prepare this download.")
            case "ready":
                if !running.contains(item.id) && !started.contains(item.id) { startTransfer(job) }
            default:
                fractions[item.id] = job.progress
                if let size = job.estimatedBytes, item.sizeBytes == nil {
                    store.update(id: item.id) { kept in kept.sizeBytes = size }
                }
            }
        }
        reload()
    }

    private func startPolling() {
        guard pollTask == nil else { return }
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                await self.refresh()
                let busy = self.items.contains { $0.phase == .preparing || $0.phase == .downloading }
                if !busy { break }
                try? await Task.sleep(nanoseconds: 3_000_000_000)
            }
            self?.pollTask = nil
        }
    }

    // MARK: Transfers

    private func startTransfer(_ job: ServerDownload) {
        guard let client = app?.client, !started.contains(job.id),
              let raw = job.fileUrl, let url = client.mediaURL(raw) else { return }
        started.insert(job.id)
        store.update(id: job.id) { item in
            item.phase = .downloading
            item.sizeBytes = job.sizeBytes ?? item.sizeBytes
            item.durationMs = job.durationMs ?? item.durationMs
            let kept = item.subtitles
            item.subtitles = job.subtitles.map { s in
                let have = kept.first(where: { $0.index == s.index })
                return LocalSub(index: s.index, language: s.language, title: s.title, url: s.url, fileName: have?.fileName)
            }
        }
        fractions[job.id] = 0
        engine.start(id: job.id, url: url, token: client.token, profileId: client.profileId, wifiOnly: wifiOnly)
        for s in job.subtitles where !s.url.isEmpty {
            if let subURL = client.mediaURL(s.url) {
                engine.start(id: job.id, subtitle: s.index, url: subURL, token: client.token, profileId: client.profileId, wifiOnly: wifiOnly)
            }
        }
        reload()
    }

    private func fail(_ id: String, _ text: String) {
        started.remove(id)
        store.update(id: id) { item in
            item.phase = .failed
            item.error = text
        }
        reload()
    }

    private func handle(_ event: DownloadEngine.Event) {
        switch event {
        case .progress(let id, let fraction):
            fractions[id] = fraction
        case .finished(let id):
            started.remove(id)
            fractions[id] = nil
            let name = OfflineStore.videoName(id: id)
            let attrs = try? FileManager.default.attributesOfItem(atPath: store.fileURL(named: name).path)
            let size = (attrs?[.size] as? NSNumber)?.int64Value
            store.update(id: id) { item in
                item.phase = .ready
                item.progress = 1
                item.fileName = name
                item.error = nil
                if let size { item.sizeBytes = size }
            }
            reload()
        case .subtitleFinished(let id, let index):
            store.update(id: id) { item in
                if let i = item.subtitles.firstIndex(where: { $0.index == index }) {
                    item.subtitles[i].fileName = OfflineStore.subtitleName(id: id, index: index)
                }
            }
            reload()
        case .failed(let id, let message):
            fail(id, message)
        }
    }

    private func pathChanged(online isOnline: Bool, expensive isExpensive: Bool) {
        let regained = isOnline && !online
        online = isOnline
        expensive = isExpensive
        guard regained else { return }
        Task {
            if let app, app.offlineOnly { await app.leaveOfflineMode() }
            await resume()
        }
    }

    private func reload() {
        items = store.items
    }
}
