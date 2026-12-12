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

/// Audiobook playback over one file or several parts, with chapters, speed, saved progress and lock screen controls.
@MainActor
@Observable
final class AudiobookController {
    var detail: BookDetail?
    var isPlaying = false
    var globalMs = 0
    var speed: Double = 1.0
    var errorMessage: String?

    let player = AVPlayer()

    static let speeds: [Double] = [0.75, 1.0, 1.25, 1.5, 2.0]

    var timeline = AudiobookTimeline(parts: [], fileUrl: nil, durationMs: nil)
    var chapters: [BookChapter] { detail?.chapters ?? [] }
    var currentChapter: BookChapter? { AudiobookTimeline.chapter(at: globalMs, in: chapters) }
    var totalMs: Int { timeline.totalMs > 0 ? timeline.totalMs : (detail?.card.durationMs ?? 0) }

    @ObservationIgnored private var client: TachyonClient?
    @ObservationIgnored private var partIndex = 0
    @ObservationIgnored private var cancellables = Set<AnyCancellable>()
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var lastSaved = Date.distantPast
    @ObservationIgnored private var artwork: UIImage?
    @ObservationIgnored private var pendingSeekMs: Int?

    // MARK: Open

    func open(_ d: BookDetail, client: TachyonClient) async {
        if detail?.id == d.id, player.currentItem != nil {
            return
        }
        stop()
        self.client = client
        detail = d
        errorMessage = nil
        timeline = AudiobookTimeline(parts: d.parts, fileUrl: d.fileUrl, durationMs: d.card.durationMs)
        guard !timeline.parts.isEmpty else {
            errorMessage = "This audiobook has no audio file."
            return
        }
        NowPlayingCenter.configureSession()
        observeTime()
        let start = d.resume?.finished == true ? 0 : d.resumeMs
        load(globalMs: start, autoplay: true)
        installRemote()
        artwork = nil
        Task {
            artwork = await NowPlayingCenter.loadArtwork(client: client, raw: d.card.art.poster)
            refreshNowPlaying()
        }
    }

    private func observeTime() {
        player.publisher(for: \.timeControlStatus)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] status in
                Task { @MainActor in
                    guard let self else { return }
                    self.isPlaying = status == .playing
                    self.refreshNowPlaying()
                    if status == .paused { Task { await self.saveProgress(force: true) } }
                }
            }
            .store(in: &cancellables)
        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 1, preferredTimescale: 600), queue: .main) { [weak self] time in
            let s = time.seconds
            Task { @MainActor in self?.timeUpdated(s) }
        }
    }

    /// Loads the part holding `globalMs` and seeks into it.
    private func load(globalMs target: Int, autoplay: Bool) {
        guard let client, let loc = timeline.locate(globalMs: target) else { return }
        partIndex = loc.part
        globalMs = target
        guard let url = client.mediaURL(timeline.parts[loc.part].url) else {
            errorMessage = "The server returned an invalid audio address."
            return
        }
        let item = AVPlayerItem(url: url)
        player.replaceCurrentItem(with: item)
        NotificationCenter.default.publisher(for: .AVPlayerItemDidPlayToEndTime, object: item)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in
                Task { @MainActor in self?.partEnded() }
            }
            .store(in: &cancellables)
        if loc.offsetMs > 0 {
            player.seek(to: CMTime(seconds: Double(loc.offsetMs) / 1000, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
        }
        if autoplay { playNow() }
    }

    private func partEnded() {
        if partIndex + 1 < timeline.parts.count {
            load(globalMs: timeline.parts[partIndex + 1].startMs, autoplay: true)
        } else {
            isPlaying = false
            Task { await saveProgress(force: true, finished: true) }
        }
    }

    private func timeUpdated(_ s: Double) {
        guard s.isFinite, timeline.parts.indices.contains(partIndex) else { return }
        globalMs = timeline.globalMs(part: partIndex, offsetMs: Int(s * 1000))
        Task { await saveProgress(force: false) }
    }

    // MARK: Transport

    private func playNow() { player.playImmediately(atRate: Float(speed)) }

    func play() { playNow() }
    func pause() { if player.currentItem != nil { player.pause() } }
    func toggle() { if isPlaying { pause() } else { playNow() } }

    func seek(toMs ms: Int) {
        let target = min(max(0, ms), max(0, totalMs))
        guard let loc = timeline.locate(globalMs: target) else { return }
        if loc.part == partIndex {
            globalMs = target
            player.seek(to: CMTime(seconds: Double(loc.offsetMs) / 1000, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
            refreshNowPlaying()
        } else {
            load(globalMs: target, autoplay: isPlaying)
        }
    }

    func skip(bySeconds s: Int) { seek(toMs: globalMs + s * 1000) }

    func jump(to chapter: BookChapter) { seek(toMs: chapter.startMs); playNow() }

    func cycleSpeed() {
        let i = Self.speeds.firstIndex(of: speed) ?? 1
        speed = Self.speeds[(i + 1) % Self.speeds.count]
        if isPlaying { player.rate = Float(speed) }
    }

    func stop() {
        if let client, let d = detail {
            let pos = globalMs
            let pct = timeline.percent(globalMs: pos)
            Task { try? await client.saveBookProgress(id: d.id, position: String(pos), percent: pct) }
        }
        cancellables.removeAll()
        if let timeObserver {
            player.removeTimeObserver(timeObserver)
            self.timeObserver = nil
        }
        player.pause()
        player.replaceCurrentItem(with: nil)
        if detail != nil { NowPlayingCenter.clear() }
        detail = nil
        isPlaying = false
        globalMs = 0
    }

    // MARK: Progress

    private func saveProgress(force: Bool, finished: Bool = false) async {
        guard let client, let d = detail else { return }
        guard force || Date().timeIntervalSince(lastSaved) > 15 else { return }
        lastSaved = Date()
        let pos = finished ? totalMs : globalMs
        try? await client.saveBookProgress(id: d.id, position: String(pos), percent: timeline.percent(globalMs: pos))
    }

    // MARK: Lock screen

    private func installRemote() {
        NowPlayingCenter.install(RemoteHandlers(
            play: { [weak self] in self?.play() },
            pause: { [weak self] in self?.pause() },
            toggle: { [weak self] in self?.toggle() },
            seek: { [weak self] t in
                guard let self, self.timeline.parts.indices.contains(self.partIndex) else { return }
                self.seek(toMs: self.timeline.parts[self.partIndex].startMs + Int(t * 1000))
            },
            skipForward: { [weak self] in self?.skip(bySeconds: 30) },
            skipBackward: { [weak self] in self?.skip(bySeconds: -15) }
        ))
    }

    private func refreshNowPlaying() {
        guard let d = detail else { return }
        let partStart = timeline.parts.indices.contains(partIndex) ? timeline.parts[partIndex].startMs : 0
        NowPlayingCenter.update(
            title: currentChapter?.title ?? d.card.title,
            artist: d.card.author ?? "",
            album: d.card.title,
            duration: Double(timeline.parts.indices.contains(partIndex) ? timeline.parts[partIndex].durationMs : totalMs) / 1000,
            elapsed: Double(globalMs - partStart) / 1000,
            rate: isPlaying ? speed : 0,
            artwork: artwork
        )
    }
}
