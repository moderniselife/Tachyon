import SwiftUI
import AVFoundation
import TachyonKit

/// iPhone and iPad player: AVPlayerLayer with a custom controls overlay.
struct PlayerScreen: View {
    @Environment(AppModel.self) private var app
    let titleId: String
    @State private var controller = PlaybackController()
    @State private var controlsVisible = true
    @State private var hideTask: Task<Void, Never>?
    @State private var scrubbing = false
    @State private var scrubValue = 0.0

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            switch controller.phase {
            case .playing:
                PlayerLayerView(player: controller.player)
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture { toggleControls() }
                    .accessibilityHidden(true)
                if controller.isBuffering {
                    ProgressView().controlSize(.large).tint(.white)
                }
                if controlsVisible { controls.transition(.opacity) }
                if controller.showNextCard, controller.countdown == nil, let n = controller.next {
                    nextButton(n)
                }
                if controller.countdown != nil {
                    NextUpView(controller: controller)
                }
            default:
                PlayerStatusView(
                    phase: controller.phase,
                    title: controller.title,
                    onRetry: { Task { await controller.start(titleId: titleId, app: app) } },
                    onClose: { app.playbackEnded() }
                )
            }
        }
        .statusBarHidden(true)
        .persistentSystemOverlays(.hidden)
        .task { await controller.start(titleId: titleId, app: app) }
        .onChange(of: controller.isPlaying) { _, playing in
            if playing { scheduleHide() } else { showControls() }
        }
        .onDisappear {
            hideTask?.cancel()
            controller.stop()
        }
    }

    // MARK: Controls

    private var controls: some View {
        ZStack {
            LinearGradient(colors: [.black.opacity(0.7), .clear, .black.opacity(0.75)], startPoint: .top, endPoint: .bottom)
                .ignoresSafeArea()
                .allowsHitTesting(false)
            VStack(spacing: 0) {
                topBar
                Spacer()
                transport
                Spacer()
                scrubber
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
        }
    }

    private var topBar: some View {
        HStack(alignment: .top, spacing: 8) {
            Button { app.playbackEnded() } label: {
                Image(systemName: "chevron.down")
                    .font(.system(size: 20, weight: .semibold))
                    .frame(width: 44, height: 44)
                    .foregroundStyle(.white)
            }
            .accessibilityLabel("Close player")
            VStack(alignment: .leading, spacing: 2) {
                Text(controller.title).bodyText(16, weight: 600, style: .headline).foregroundStyle(.white).lineLimit(1)
                if !controller.subtitle.isEmpty {
                    Text(controller.subtitle).bodyText(13, style: .footnote).foregroundStyle(Palette.soft).lineLimit(1)
                }
                Text(factsLine).bodyText(12, style: .caption1).foregroundStyle(Palette.muted).lineLimit(1)
            }
            Spacer(minLength: 8)
            if controller.audioOptions.count > 1 {
                Menu {
                    ForEach(controller.audioOptions) { opt in
                        Button {
                            controller.selectAudio(opt.id)
                        } label: {
                            Label(opt.name, systemImage: controller.selectedAudio == opt.id ? "checkmark" : "")
                        }
                    }
                } label: {
                    Image(systemName: "speaker.wave.2").frame(width: 44, height: 44).foregroundStyle(.white)
                }
                .accessibilityLabel("Audio track")
            }
            if !controller.subtitleOptions.isEmpty {
                Menu {
                    Button {
                        controller.selectSubtitle(nil)
                    } label: {
                        Label("Off", systemImage: controller.selectedSubtitle == nil ? "checkmark" : "")
                    }
                    ForEach(controller.subtitleOptions) { opt in
                        Button {
                            controller.selectSubtitle(opt.id)
                        } label: {
                            Label(opt.name, systemImage: controller.selectedSubtitle == opt.id ? "checkmark" : "")
                        }
                    }
                } label: {
                    Image(systemName: "captions.bubble").frame(width: 44, height: 44).foregroundStyle(.white)
                }
                .accessibilityLabel("Subtitles")
            }
        }
    }

    private var factsLine: String {
        var parts = [controller.modeLabel]
        if let v = controller.session?.video {
            var s = (v.height.map { "\($0)p " } ?? "") + v.codec.uppercased()
            if let kbps = v.bitrateKbps { s += String(format: " \u{00B7} %.1f Mbps", Double(kbps) / 1000) }
            parts.append(s)
        }
        if let ms = controller.startedInMs { parts.append(String(format: "Started in %.2f s", Double(ms) / 1000)) }
        if let src = controller.session?.sourceLabel, !src.isEmpty { parts.append(src) }
        return parts.filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
    }

    private var transport: some View {
        HStack(spacing: 44) {
            Button { controller.skip(by: -10); scheduleHide() } label: {
                Image(systemName: "gobackward.10").font(.system(size: 30)).foregroundStyle(.white)
            }
            .accessibilityLabel("Back 10 seconds")
            Button { controller.togglePlay() } label: {
                Image(systemName: controller.isPlaying ? "pause.fill" : "play.fill")
                    .font(.system(size: 30))
                    .foregroundStyle(.white)
                    .frame(width: 72, height: 72)
                    .background(Color.black.opacity(0.45), in: Circle())
            }
            .accessibilityLabel(controller.isPlaying ? "Pause" : "Play")
            Button { controller.skip(by: 10); scheduleHide() } label: {
                Image(systemName: "goforward.10").font(.system(size: 30)).foregroundStyle(.white)
            }
            .accessibilityLabel("Forward 10 seconds")
        }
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
                    if editing { hideTask?.cancel() } else {
                        controller.seek(toSeconds: scrubValue)
                        scheduleHide()
                    }
                }
            )
            .tint(app.accentColor)
            .accessibilityLabel("Playback position")
            .accessibilityValue("\(Format.timecode(ms: Int(controller.currentSeconds * 1000))) of \(Format.timecode(ms: Int(duration * 1000)))")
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
    }

    private func nextButton(_ n: EpisodeCard) -> some View {
        VStack {
            Spacer()
            HStack {
                Spacer()
                Button {
                    Task { await controller.playNext() }
                } label: {
                    Label("Next: \(n.code)", systemImage: "forward.end.fill")
                }
                .buttonStyle(SecondaryButtonStyle())
                .padding(.bottom, controlsVisible ? 96 : 24)
            }
        }
        .padding(.horizontal, 16)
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
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            if !Task.isCancelled { withAnimation { controlsVisible = false } }
        }
    }
}

final class PlayerUIView: UIView {
    override class var layerClass: AnyClass { AVPlayerLayer.self }
    var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
}

struct PlayerLayerView: UIViewRepresentable {
    let player: AVPlayer

    func makeUIView(context: Context) -> PlayerUIView {
        let v = PlayerUIView()
        v.backgroundColor = .black
        v.playerLayer.player = player
        v.playerLayer.videoGravity = .resizeAspect
        return v
    }

    func updateUIView(_ uiView: PlayerUIView, context: Context) {
        if uiView.playerLayer.player !== player { uiView.playerLayer.player = player }
    }
}
