import SwiftUI
import AVFoundation
import Combine
import TachyonKit
import Observation

/// Plays a finished download from the device's own storage. No server session: where watching stops is
/// kept on the device and sent to the server later.
@MainActor
@Observable
final class OfflinePlayerController {
    enum Phase: Equatable {
        case loading
        case playing
        case failed(String)
    }

    var phase: Phase = .loading
    var isPlaying = false
    var isBuffering = false
    var currentSeconds: Double = 0
    var durationSeconds: Double = 0
    var subtitles: [LocalSub] = []
    var selectedSubtitle: Int?
    var currentCue: String?

    let player = AVPlayer()

    @ObservationIgnored private var item: OfflineItem?
    @ObservationIgnored private weak var manager: OfflineManager?
    @ObservationIgnored private var cues: [VTTCue] = []
    @ObservationIgnored private var cancellables = Set<AnyCancellable>()
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var lastSaved = Date.distantPast
    @ObservationIgnored private var didSeekToStart = false
    @ObservationIgnored private var ended = false
    @ObservationIgnored private var stopped = false

    func start(item: OfflineItem, manager: OfflineManager) {
        self.item = item
        self.manager = manager
        subtitles = item.subtitles.filter { $0.fileName != nil }
        durationSeconds = Double(item.durationMs ?? 0) / 1000
        guard let url = manager.store.videoURL(item), FileManager.default.fileExists(atPath: url.path) else {
            phase = .failed("This download is no longer on the device.")
            return
        }
        PlatformAudio.activate(movie: true)
        player.allowsExternalPlayback = true

        let playerItem = AVPlayerItem(url: url)
        player.replaceCurrentItem(with: playerItem)

        playerItem.publisher(for: \.status)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] status in
                Task { @MainActor in self?.statusChanged(status) }
            }
            .store(in: &cancellables)

        player.publisher(for: \.timeControlStatus)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] status in
                Task { @MainActor in
                    self?.isPlaying = status == .playing
                    self?.isBuffering = status == .waitingToPlayAtSpecifiedRate
                }
            }
            .store(in: &cancellables)

        NotificationCenter.default.publisher(for: .AVPlayerItemDidPlayToEndTime, object: playerItem)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in
                Task { @MainActor in self?.itemEnded() }
            }
            .store(in: &cancellables)

        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.5, preferredTimescale: 600), queue: .main) { [weak self] time in
            let seconds = time.seconds
            Task { @MainActor in self?.timeUpdated(seconds) }
        }
        phase = .playing
    }

    private func statusChanged(_ status: AVPlayerItem.Status) {
        guard let current = player.currentItem else { return }
        switch status {
        case .readyToPlay:
            let d = current.duration.seconds
            if d.isFinite, d > 0 { durationSeconds = d }
            Task { await seekToStartAndPlay() }
        case .failed:
            phase = .failed(current.error?.localizedDescription ?? "The file could not be opened.")
        default:
            break
        }
    }

    private func seekToStartAndPlay() async {
        guard !didSeekToStart, let item else { return }
        didSeekToStart = true
        let start = OfflineLogic.resumeMs(positionMs: item.positionMs, durationMs: item.durationMs)
        if start > 0 {
            let target = CMTime(seconds: Double(start) / 1000, preferredTimescale: 600)
            _ = await player.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero)
        }
        player.play()
    }

    private func timeUpdated(_ seconds: Double) {
        guard seconds.isFinite, !stopped else { return }
        currentSeconds = seconds
        if let d = player.currentItem?.duration.seconds, d.isFinite, d > 0 { durationSeconds = d }
        if !cues.isEmpty {
            let text = WebVTT.cue(at: Int(seconds * 1000), in: cues)?.text
            if text != currentCue { currentCue = text }
        }
        // Kept every 10 seconds, so a crash or a killed app loses little.
        if isPlaying, Date().timeIntervalSince(lastSaved) >= 10 {
            lastSaved = Date()
            save(finished: false)
        }
    }

    private func itemEnded() {
        ended = true
        isPlaying = false
        save(finished: true)
    }

    private func save(finished: Bool) {
        guard let item, let manager else { return }
        let ms = finished ? Int(durationSeconds * 1000) : Int(currentSeconds * 1000)
        // Nothing worth keeping from the first moments.
        guard finished || ms > 1_000 else { return }
        manager.recordWatch(titleId: item.titleId, positionMs: ms, durationMs: item.durationMs ?? Int(durationSeconds * 1000), finished: finished)
    }

    /// Call when the player closes: keeps the position, stops playback and sends it if there is a connection.
    func stop() {
        guard !stopped else { return }
        if !ended { save(finished: false) }
        stopped = true
        player.pause()
        if let timeObserver { player.removeTimeObserver(timeObserver) }
        timeObserver = nil
        cancellables.removeAll()
        player.replaceCurrentItem(with: nil)
        if let manager { Task { await manager.syncProgress() } }
    }

    func togglePlay() {
        if isPlaying { player.pause() } else { player.play() }
    }

    func skip(by seconds: Double) {
        seek(toSeconds: max(0, min(durationSeconds, currentSeconds + seconds)))
    }

    func seek(toSeconds s: Double) {
        player.seek(to: CMTime(seconds: s, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
        currentSeconds = s
    }

    /// `nil` turns subtitles off.
    func selectSubtitle(_ index: Int?) {
        selectedSubtitle = index
        currentCue = nil
        cues = []
        guard let index, let sub = subtitles.first(where: { $0.index == index }),
              let name = sub.fileName, let url = manager?.store.fileURL(named: name),
              let text = try? String(contentsOf: url, encoding: .utf8) else { return }
        cues = WebVTT.parse(text)
    }
}

struct OfflinePlayerScreen: View {
    @Environment(AppModel.self) private var app
    @Environment(OfflineManager.self) private var offline
    let item: OfflineItem
    @State private var controller = OfflinePlayerController()
    /// swiping home while it plays shrinks it into Picture in Picture
    @State private var pip = PiPHolder()
    @State private var controlsVisible = true
    @State private var hideTask: Task<Void, Never>?
    @State private var scrubbing = false
    @State private var scrubValue = 0.0

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            switch controller.phase {
            case .playing:
                PlayerLayerView(player: controller.player, pip: pip)
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture { toggleControls() }
                    .accessibilityHidden(true)
                if let cue = controller.currentCue { subtitleOverlay(cue) }
                if controller.isBuffering { ProgressView().controlSize(.large).tint(.white) }
                if controlsVisible { controls.transition(.opacity) }
            case .loading:
                ProgressView().controlSize(.large).tint(.white)
            case .failed(let message):
                VStack(spacing: 14) {
                    Image(systemName: "exclamationmark.triangle").font(.system(size: 30)).foregroundStyle(Palette.muted)
                    Text(message).bodyText(15).foregroundStyle(Palette.soft).multilineTextAlignment(.center)
                    Button("Close") { app.offlinePlaying = nil }.buttonStyle(SecondaryButtonStyle())
                }
                .padding(24)
            }
        }
        .hideSystemOverlays()
        .onAppear {
            NowWatching.shared.begin(controller.player, title: item.title) { app.offlinePlaying = nil }
            controller.start(item: item, manager: offline)
        }
        .onChange(of: controller.isPlaying) { _, playing in
            if playing { scheduleHide() } else { showControls() }
        }
        .onDisappear {
            hideTask?.cancel()
            NowWatching.shared.end(controller.player)
            controller.stop()
        }
    }

    // MARK: Controls

    private var controls: some View {
        ZStack {
            LinearGradient(colors: [.black.opacity(0.45), .clear, .black.opacity(0.55)], startPoint: .top, endPoint: .bottom)
                .ignoresSafeArea()
                .allowsHitTesting(false)
            VStack(spacing: 0) {
                topBar
                Spacer()
                transport.padding(.bottom, 8)
                scrubber
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
        }
    }

    private var topBar: some View {
        HStack(alignment: .top, spacing: 8) {
            HStack(spacing: 4) {
            Button { app.offlinePlaying = nil } label: {
                Image(systemName: "chevron.down")
                    .font(.system(size: 20, weight: .semibold))
                    .frame(width: 44, height: 44)
                    .foregroundStyle(.white)
            }
            .accessibilityLabel("Close player")
            VStack(alignment: .leading, spacing: 2) {
                Text(item.title).bodyText(16, weight: 600, style: .headline).foregroundStyle(.white).lineLimit(1)
                if let sub = item.subtitle, !sub.isEmpty {
                    Text(sub).bodyText(13, style: .footnote).foregroundStyle(Palette.soft).lineLimit(1)
                }
                Text("Downloaded \u{00B7} \(item.quality.capitalized)").bodyText(12, style: .caption1).foregroundStyle(Palette.muted)
            }
            .padding(.trailing, 16)
            }
            .glassSurface(shape: Capsule())
            Spacer(minLength: 8)
            if !controller.subtitles.isEmpty || app.showCastButton {
            HStack(spacing: 0) {
            if !controller.subtitles.isEmpty {
                Menu {
                    Button { controller.selectSubtitle(nil) } label: {
                        Label("Off", systemImage: controller.selectedSubtitle == nil ? "checkmark" : "")
                    }
                    ForEach(controller.subtitles, id: \.index) { sub in
                        Button { controller.selectSubtitle(sub.index) } label: {
                            Label(sub.displayName, systemImage: controller.selectedSubtitle == sub.index ? "checkmark" : "")
                        }
                    }
                } label: {
                    Image(systemName: "captions.bubble").frame(width: 44, height: 44).foregroundStyle(.white)
                }
                .accessibilityLabel("Subtitles")
            }
            if app.showCastButton {
                AirPlayButton()
                    .frame(width: 44, height: 44)
                    .accessibilityLabel("AirPlay")
            }
            }
            .padding(.horizontal, 4)
            .glassSurface(shape: Capsule())
            }
        }
    }

    private var transport: some View {
        HStack(spacing: 28) {
            Button { controller.skip(by: -10); scheduleHide() } label: {
                Image(systemName: "gobackward.10").font(.system(size: 30)).foregroundStyle(.white)
            }
            .accessibilityLabel("Back 10 seconds")
            Button { controller.togglePlay() } label: {
                Image(systemName: controller.isPlaying ? "pause.fill" : "play.fill")
                    .font(.system(size: 30))
                    .foregroundStyle(.white)
                    .frame(width: 56, height: 56)
            }
            .accessibilityLabel(controller.isPlaying ? "Pause" : "Play")
            Button { controller.skip(by: 10); scheduleHide() } label: {
                Image(systemName: "goforward.10").font(.system(size: 30)).foregroundStyle(.white)
            }
            .accessibilityLabel("Forward 10 seconds")
        }
        .padding(.horizontal, 28)
        .padding(.vertical, 10)
        .glassSurface(shape: Capsule())
    }

    private var scrubber: some View {
        let duration = max(controller.durationSeconds, 1)
        return VStack(spacing: 2) {
            Slider(
                value: Binding(
                    get: { scrubbing ? scrubValue : min(controller.currentSeconds, duration) },
                    set: { scrubValue = $0 }
                ),
                in: 0...duration,
                onEditingChanged: { editing in
                    scrubbing = editing
                    if editing {
                        hideTask?.cancel()
                    } else {
                        controller.seek(toSeconds: scrubValue)
                        scheduleHide()
                    }
                }
            )
            .tint(app.accentColor)
            .accessibilityLabel("Playback position")
            HStack {
                Text(Format.timecode(ms: Int((scrubbing ? scrubValue : controller.currentSeconds) * 1000)))
                Spacer()
                Text(Format.remaining(positionMs: Int((scrubbing ? scrubValue : controller.currentSeconds) * 1000), durationMs: Int(duration * 1000)))
            }
            .bodyText(12, style: .caption1)
            .foregroundStyle(Palette.muted)
            .monospacedDigit()
            .accessibilityHidden(true)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 10)
        .glassSurface(shape: RoundedRectangle(cornerRadius: Radius.panel, style: .continuous))
    }

    private func subtitleOverlay(_ text: String) -> some View {
        VStack {
            Spacer()
            Text(text)
                .bodyText(18, weight: 500, style: .body)
                .foregroundStyle(.white)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
                .background(Color.black.opacity(0.6), in: RoundedRectangle(cornerRadius: 6))
                .padding(.bottom, controlsVisible ? 200 : 36)
                .padding(.horizontal, 40)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func toggleControls() {
        if controlsVisible { withAnimation { controlsVisible = false } } else { showControls() }
    }

    private func showControls() {
        withAnimation { controlsVisible = true }
        scheduleHide()
    }

    private func scheduleHide() {
        hideTask?.cancel()
        guard controller.isPlaying else { return }
        hideTask = Task {
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            if !Task.isCancelled { withAnimation { controlsVisible = false } }
        }
    }
}
