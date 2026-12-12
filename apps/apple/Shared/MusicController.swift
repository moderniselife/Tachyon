import SwiftUI
import AVFoundation
import Combine
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif
import TachyonKit
import Observation

/// Music playback: an AVQueuePlayer that always holds the current track and a couple after it, so the
/// next track is buffered and joins without a gap. Background audio, lock screen and remote commands.
@MainActor
@Observable
final class MusicController {
    var queue: [QueueItem] = []
    var state = MusicQueueState(count: 0)
    var isPlaying = false
    var currentSeconds: Double = 0
    var durationSeconds: Double = 0
    var errorMessage: String?
    var isLoading = false

    let player = AVQueuePlayer()

    var current: QueueItem? { queue.indices.contains(state.index) ? queue[state.index] : nil }
    var upNext: [QueueItem] { state.index + 1 < queue.count ? Array(queue[(state.index + 1)...]) : [] }

    @ObservationIgnored private var client: TachyonClient?
    @ObservationIgnored private var entries: [(index: Int, item: AVPlayerItem)] = []
    @ObservationIgnored private var cancellables = Set<AnyCancellable>()
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var artwork: UIImage?
    @ObservationIgnored private var observing = false

    // MARK: Start

    func start(_ request: MusicQueueRequest, client: TachyonClient) async {
        self.client = client
        errorMessage = nil
        isLoading = true
        defer { isLoading = false }
        do {
            let r = try await client.musicQueue(request)
            guard !r.items.isEmpty else {
                errorMessage = "Nothing to play."
                return
            }
            queue = r.items
            state = MusicQueueState(count: r.items.count, index: r.index)
            NowPlayingCenter.configureSession()
            observeOnce()
            rebuild(from: state.index)
            installRemote()
            player.play()
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    /// Replaces the player's items with the window starting at `index`.
    private func rebuild(from index: Int) {
        state.jump(to: index)
        player.removeAllItems()
        entries = []
        enqueue(state.window.map { $0 })
        currentSeconds = 0
        refreshNowPlaying()
    }

    private func enqueue(_ indices: [Int]) {
        guard let client else { return }
        for i in indices where queue.indices.contains(i) {
            guard let url = client.mediaURL(queue[i].url) else { continue }
            let item = AVPlayerItem(url: url)
            entries.append((i, item))
            player.insert(item, after: nil)
        }
    }

    private func observeOnce() {
        guard !observing else { return }
        observing = true
        player.publisher(for: \.currentItem)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] item in
                Task { @MainActor in self?.currentItemChanged(item) }
            }
            .store(in: &cancellables)
        player.publisher(for: \.timeControlStatus)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] status in
                Task { @MainActor in
                    self?.isPlaying = status == .playing || status == .waitingToPlayAtSpecifiedRate
                    self?.refreshNowPlaying()
                }
            }
            .store(in: &cancellables)
        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.5, preferredTimescale: 600), queue: .main) { [weak self] time in
            let s = time.seconds
            Task { @MainActor in self?.timeUpdated(s) }
        }
    }

    private func currentItemChanged(_ item: AVPlayerItem?) {
        guard let item else {
            // Queue exhausted (or being rebuilt).
            if player.items().isEmpty { isPlaying = false }
            return
        }
        guard let pos = entries.firstIndex(where: { $0.item === item }) else { return }
        let idx = entries[pos].index
        entries.removeFirst(pos)
        state.jump(to: idx)
        currentSeconds = 0
        durationSeconds = Double(current?.durationMs ?? 0) / 1000
        // Top up the window so the player always has the following tracks buffered.
        let last = entries.last?.index ?? idx
        enqueue(state.toEnqueue(after: last))
        artwork = nil
        refreshNowPlaying()
        Task { await loadArtwork() }
    }

    private func timeUpdated(_ s: Double) {
        guard s.isFinite else { return }
        currentSeconds = s
        if let d = player.currentItem?.duration.seconds, d.isFinite, d > 0 { durationSeconds = d }
    }

    // MARK: Transport

    func play() { player.play() }

    func pause() {
        if player.currentItem != nil { player.pause() }
    }

    func toggle() {
        if player.timeControlStatus == .paused { player.play() } else { player.pause() }
    }

    func next() {
        guard state.hasNext else { return }
        player.advanceToNextItem()
    }

    func previous() {
        switch state.previousAction(elapsedSeconds: currentSeconds) {
        case .restartCurrent:
            seek(to: 0)
        case .goBack:
            rebuild(from: state.index - 1)
            player.play()
        }
    }

    /// Jumps to an entry of the queue (tapped in the up-next list).
    func jump(to index: Int) {
        guard queue.indices.contains(index) else { return }
        rebuild(from: index)
        player.play()
    }

    func seek(to seconds: Double) {
        let t = max(0, seconds)
        currentSeconds = t
        player.seek(to: CMTime(seconds: t, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
        refreshNowPlaying()
    }

    func stop() {
        player.pause()
        player.removeAllItems()
        entries = []
        queue = []
        state = MusicQueueState(count: 0)
        isPlaying = false
        currentSeconds = 0
        durationSeconds = 0
        if client != nil { NowPlayingCenter.clear() }
    }

    // MARK: Lock screen

    private func installRemote() {
        NowPlayingCenter.install(RemoteHandlers(
            play: { [weak self] in self?.play() },
            pause: { [weak self] in self?.pause() },
            toggle: { [weak self] in self?.toggle() },
            next: { [weak self] in self?.next() },
            previous: { [weak self] in self?.previous() },
            seek: { [weak self] t in self?.seek(to: t) }
        ))
    }

    private func loadArtwork() async {
        guard let client, let raw = current?.track.art else { return }
        let id = current?.id
        let img = await NowPlayingCenter.loadArtwork(client: client, raw: raw)
        if current?.id == id {
            artwork = img
            refreshNowPlaying()
        }
    }

    private func refreshNowPlaying() {
        guard let c = current else { return }
        NowPlayingCenter.update(
            title: c.title,
            artist: c.artist,
            album: c.album,
            duration: durationSeconds,
            elapsed: currentSeconds,
            rate: isPlaying ? 1 : 0,
            artwork: artwork
        )
    }
}
