import SwiftUI
import AVFoundation
import Combine
import TachyonKit
import Observation

struct MediaOption: Identifiable, Hashable {
    let id: Int          // index into the AVMediaSelectionGroup
    let name: String
}

/// Owns the AVPlayer and the server play session: resume position, 10 s progress reports,
/// stop on exit, audio/subtitle selection and the next-episode countdown.
@MainActor
@Observable
final class PlaybackController {
    enum Phase: Equatable {
        case loading
        case playing
        case unsupported(String)
        case failed(String)
    }

    var phase: Phase = .loading
    var session: PlaySession?
    var title = ""
    var subtitle = ""
    var currentSeconds: Double = 0
    var durationSeconds: Double = 0
    var isPlaying = false
    var isBuffering = false
    var startedInMs: Int?
    var next: EpisodeCard?
    var showNextCard = false
    var countdown: Int?
    var audioOptions: [MediaOption] = []
    var subtitleOptions: [MediaOption] = []
    var selectedAudio: Int?
    var selectedSubtitle: Int?
    var modeLabel = ""
    /// A server play queue (playlist, collection) this item belongs to.
    var queue: QueueCursor?
    /// Skip Intro, Skip Credits or Next Episode for the current position.
    var skipAction: SkipAction?
    /// External WebVTT subtitles (drawn by the custom iOS player).
    var externalSubtitles: [SubtitleTrack] = []
    var selectedExternal: Int?
    var currentCue: String?

    let player = AVPlayer()

    @ObservationIgnored private weak var app: AppModel?
    @ObservationIgnored private var client: TachyonClient?
    @ObservationIgnored private var cancellables = Set<AnyCancellable>()
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var progressTask: Task<Void, Never>?
    @ObservationIgnored private var countdownTask: Task<Void, Never>?
    @ObservationIgnored private var audioGroup: AVMediaSelectionGroup?
    @ObservationIgnored private var legibleGroup: AVMediaSelectionGroup?
    @ObservationIgnored private var didSeekToStart = false
    @ObservationIgnored private var requestedAt = Date()
    @ObservationIgnored private var finished = false
    @ObservationIgnored private var cues: [VTTCue] = []
    @ObservationIgnored private var cueTask: Task<Void, Never>?
    @ObservationIgnored private var currentTitleId: String?

    /// All versions of the title when it has more than one.
    var versions: [Version] { session?.versions ?? [] }
    var currentFileId: String? { session?.fileId ?? VersionPicker.defaultVersion(versions)?.fileId }

    var hasNext: Bool { next != nil || (queue?.hasNext ?? false) }
    var trickplay: TrickplayManifest? { session?.trickplay }

    // MARK: Start

    /// `fileId` plays one specific version; `startMs` resumes there (switching version mid-playback).
    func start(titleId: String, app: AppModel, queue: QueueCursor? = nil, fileId: String? = nil, startMs: Int? = nil) async {
        self.app = app
        currentTitleId = titleId
        guard let client = app.client else { return }
        self.client = client
        resetForNewItem()
        self.queue = queue
        requestedAt = Date()
        configureAudioSession()
        do {
            // Always send the Apple capability profile: AVPlayer cannot open MKV, so the server must
            // answer with an HLS remux (hlsUrl) for those files.
            let s = try await client.play(id: titleId, profile: .apple, fileId: fileId, startMs: startMs)
            if Task.isCancelled {
                try? await client.stop(sessionId: s.id, positionMs: 0)
                return
            }
            begin(session: s, client: client)
        } catch {
            if Task.isCancelled { return }
            app.handle(error)
            phase = .failed(error.localizedDescription)
        }
    }

    private func configureAudioSession() {
        let s = AVAudioSession.sharedInstance()
        try? s.setCategory(.playback, mode: .moviePlayback)
        try? s.setActive(true)
    }

    private func resetForNewItem() {
        phase = .loading
        session = nil
        currentSeconds = 0
        durationSeconds = 0
        isPlaying = false
        startedInMs = nil
        next = nil
        showNextCard = false
        countdown = nil
        skipAction = nil
        audioOptions = []
        subtitleOptions = []
        selectedAudio = nil
        selectedSubtitle = nil
        externalSubtitles = []
        selectedExternal = nil
        currentCue = nil
        cues = []
        cueTask?.cancel()
        didSeekToStart = false
        finished = false
        teardownPlayback()
    }

    private func begin(session s: PlaySession, client: TachyonClient) {
        session = s
        next = queue == nil ? s.next : nil
        externalSubtitles = (s.subtitles ?? []).filter { ($0.url ?? "").isEmpty == false }
        durationSeconds = Double(s.durationMs ?? 0) / 1000
        if let e = s.title.episode {
            title = e.showTitle
            subtitle = [e.code, e.title].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
        } else {
            title = s.title.title
            subtitle = ""
        }
        switch PlaybackPlanner.plan(session: s, client: client) {
        case .unsupported(let message):
            phase = .unsupported(message)
            let id = s.id
            Task { try? await client.stop(sessionId: id, positionMs: s.startMs) }
            session = nil
        case .play(let url, let isHLS):
            modeLabel = isHLS ? ((s.method ?? "").isEmpty ? "HLS" : (s.method ?? "").capitalized + " (HLS)") : "Direct play"
            attach(url: url)
            phase = .playing
            startProgressReports()
        }
    }

    private func attach(url: URL) {
        let item = AVPlayerItem(url: url)
        player.replaceCurrentItem(with: item)

        item.publisher(for: \.status)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] status in
                Task { @MainActor in self?.itemStatusChanged(status) }
            }
            .store(in: &cancellables)

        player.publisher(for: \.timeControlStatus)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] status in
                Task { @MainActor in
                    guard let self else { return }
                    self.isPlaying = status == .playing
                    self.isBuffering = status == .waitingToPlayAtSpecifiedRate
                    if status == .playing, self.startedInMs == nil {
                        self.startedInMs = Int(Date().timeIntervalSince(self.requestedAt) * 1000)
                    }
                }
            }
            .store(in: &cancellables)

        NotificationCenter.default.publisher(for: .AVPlayerItemDidPlayToEndTime, object: item)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in
                Task { @MainActor in self?.itemEnded() }
            }
            .store(in: &cancellables)

        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.5, preferredTimescale: 600), queue: .main) { [weak self] time in
            let seconds = time.seconds
            Task { @MainActor in self?.timeUpdated(seconds) }
        }
    }

    private func itemStatusChanged(_ status: AVPlayerItem.Status) {
        guard let item = player.currentItem else { return }
        switch status {
        case .readyToPlay:
            let d = item.duration.seconds
            if d.isFinite, d > 0 { durationSeconds = d }
            Task { await loadMediaOptions(item: item) }
            Task { await seekToStartAndPlay() }
        case .failed:
            let reason = item.error?.localizedDescription ?? "The stream could not be opened."
            phase = .failed(reason)
        default:
            break
        }
    }

    private func seekToStartAndPlay() async {
        guard !didSeekToStart else { return }
        didSeekToStart = true
        if let start = session?.startMs, start > 5_000 {
            let target = CMTime(seconds: Double(start) / 1000, preferredTimescale: 600)
            _ = await player.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero)
        }
        player.play()
    }

    private func timeUpdated(_ seconds: Double) {
        guard seconds.isFinite else { return }
        currentSeconds = seconds
        if let item = player.currentItem {
            let d = item.duration.seconds
            if d.isFinite, d > 0 { durationSeconds = d }
        }
        if next != nil, durationSeconds > 0 {
            showNextCard = durationSeconds - seconds <= 30
        }
        let ms = Int(seconds * 1000)
        let duration = durationSeconds > 0 ? Int(durationSeconds * 1000) : session?.durationMs
        let action = SkipLogic.action(markers: session?.markers, positionMs: ms, durationMs: duration, hasNext: hasNext)
        if action != skipAction { skipAction = action }
        if !cues.isEmpty {
            let text = WebVTT.cue(at: ms, in: cues)?.text
            if text != currentCue { currentCue = text }
        }
    }

    // MARK: Skip buttons

    /// Button text: "Next: S02 E05" when the next episode is known.
    var skipLabel: String {
        guard let a = skipAction else { return "" }
        if a == .nextEpisode, let n = next { return "Next: \(n.code)" }
        return a.label
    }

    func performSkip() {
        guard let a = skipAction else { return }
        switch a {
        case .skipIntro(let toMs):
            seek(toSeconds: Double(toMs) / 1000)
        case .skipCredits(let toMs):
            if let toMs { seek(toSeconds: Double(toMs) / 1000 - 0.5) } else if durationSeconds > 1 { seek(toSeconds: durationSeconds - 0.5) }
        case .nextEpisode:
            Task { await playNext() }
        }
        skipAction = nil
    }

    // MARK: External subtitles

    /// `nil` turns external subtitles off.
    func selectExternalSubtitle(_ index: Int?) {
        cueTask?.cancel()
        selectedExternal = index
        currentCue = nil
        cues = []
        guard let index, externalSubtitles.indices.contains(index) else { return }
        // Only one subtitle source at a time.
        if selectedSubtitle != nil { selectSubtitle(nil) }
        guard let client, let url = client.mediaURL(externalSubtitles[index].url) else { return }
        cueTask = Task { [weak self] in
            do {
                let (data, _) = try await URLSession.shared.data(from: url)
                if Task.isCancelled { return }
                let text = String(decoding: data, as: UTF8.self)
                let parsed = WebVTT.parse(text)
                await MainActor.run { self?.cues = parsed }
            } catch {
                await MainActor.run { self?.selectedExternal = nil }
            }
        }
    }

    // MARK: Audio and subtitles

    private func loadMediaOptions(item: AVPlayerItem) async {
        let asset = item.asset
        let audio = try? await asset.loadMediaSelectionGroup(for: .audible)
        let legible = try? await asset.loadMediaSelectionGroup(for: .legible)
        audioGroup = audio
        legibleGroup = legible
        if let g = audioGroup {
            audioOptions = g.options.enumerated().map { MediaOption(id: $0.offset, name: $0.element.displayName) }
            selectedAudio = selectedIndex(in: g, item: item)
        }
        if let g = legibleGroup {
            subtitleOptions = g.options.enumerated().map { MediaOption(id: $0.offset, name: $0.element.displayName) }
            selectedSubtitle = selectedIndex(in: g, item: item)
        }
    }

    private func selectedIndex(in group: AVMediaSelectionGroup, item: AVPlayerItem) -> Int? {
        guard let selected = item.currentMediaSelection.selectedMediaOption(in: group) else { return nil }
        return group.options.firstIndex { $0 === selected }
    }

    func selectAudio(_ id: Int) {
        guard let g = audioGroup, let item = player.currentItem, g.options.indices.contains(id) else { return }
        item.select(g.options[id], in: g)
        selectedAudio = id
    }

    /// `nil` turns subtitles off.
    func selectSubtitle(_ id: Int?) {
        guard let g = legibleGroup, let item = player.currentItem else { return }
        if let id, g.options.indices.contains(id) {
            item.select(g.options[id], in: g)
        } else {
            item.select(nil, in: g)
        }
        selectedSubtitle = id
        if id != nil, selectedExternal != nil { selectExternalSubtitle(nil) }
    }

    // MARK: Version

    /// Another version of the same title: a new play session that resumes at the current position.
    func switchVersion(_ fileId: String) async {
        guard let app, let id = currentTitleId, fileId != currentFileId else { return }
        let pos = positionMs
        let q = queue
        stop()
        await start(titleId: id, app: app, queue: q, fileId: fileId, startMs: pos)
    }

    // MARK: Transport

    func togglePlay() {
        if player.timeControlStatus == .paused { player.play() } else { player.pause() }
    }

    func seek(toSeconds s: Double) {
        let t = CMTime(seconds: max(0, s), preferredTimescale: 600)
        currentSeconds = max(0, s)
        player.seek(to: t, toleranceBefore: .zero, toleranceAfter: .zero)
    }

    func skip(by seconds: Double) {
        let target = currentSeconds + seconds
        seek(toSeconds: durationSeconds > 0 ? min(target, durationSeconds - 1) : target)
    }

    // MARK: Progress reports and stop

    private var positionMs: Int { Int(currentSeconds * 1000) }

    private func startProgressReports() {
        progressTask?.cancel()
        progressTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
                if Task.isCancelled { return }
                await self?.reportProgress()
            }
        }
    }

    private func reportProgress() async {
        guard let client, let id = session?.id, phase == .playing else { return }
        try? await client.progress(sessionId: id, positionMs: positionMs, paused: !isPlaying)
    }

    private func teardownPlayback() {
        progressTask?.cancel()
        progressTask = nil
        cueTask?.cancel()
        countdownTask?.cancel()
        countdownTask = nil
        cancellables.removeAll()
        if let timeObserver {
            player.removeTimeObserver(timeObserver)
            self.timeObserver = nil
        }
        player.pause()
        player.replaceCurrentItem(with: nil)
    }

    /// Reports the final position and releases the player. Safe to call more than once.
    func stop() {
        if let client, let s = session {
            let pos = finished ? (s.durationMs ?? positionMs) : positionMs
            let id = s.id
            session = nil
            Task.detached { try? await client.stop(sessionId: id, positionMs: pos) }
        }
        teardownPlayback()
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    // MARK: Next episode

    private func itemEnded() {
        finished = true
        if queue != nil {
            Task { await advanceQueue() }
            return
        }
        guard next != nil else {
            app?.playbackEnded()
            return
        }
        startCountdown(from: 10)
    }

    private func startCountdown(from seconds: Int) {
        countdown = seconds
        countdownTask?.cancel()
        countdownTask = Task { [weak self] in
            var left = seconds
            while left > 0 {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                if Task.isCancelled { return }
                left -= 1
                await MainActor.run { self?.countdown = left }
            }
            await self?.playNext()
        }
    }

    func cancelCountdown() {
        countdownTask?.cancel()
        countdownTask = nil
        countdown = nil
        app?.playbackEnded()
    }

    /// Moves a server play queue (playlist, collection) to its next entry.
    private func advanceQueue() async {
        guard var cursor = queue, let client, let app else { return }
        stop()
        do {
            let step = try await client.queueNext(id: cursor.id)
            if let id = cursor.apply(step) {
                await start(titleId: id, app: app, queue: cursor)
            } else {
                app.playbackEnded()
            }
        } catch {
            app.handle(error)
            app.playbackEnded()
        }
    }

    func playNext() async {
        if queue != nil {
            finished = true
            await advanceQueue()
            return
        }
        guard let next, let app else { return }
        let id = next.id
        stop()
        await start(titleId: id, app: app)
    }
}
