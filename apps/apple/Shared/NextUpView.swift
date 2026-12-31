import SwiftUI
import TachyonKit

/// Shown when an episode ends and the server has a next one: counts down, then plays it.
struct NextUpView: View {
    let controller: PlaybackController

    var body: some View {
        ZStack {
            Color.black.opacity(0.7).ignoresSafeArea()
            VStack(spacing: Metrics.pick(18, tv: 32)) {
                Text("Up next")
                    .bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote)
                    .foregroundStyle(Palette.muted)
                if let n = controller.next {
                    ArtView(art: n.art, title: n.title, shape: .landscape, titleSize: Metrics.pick(18, tv: 30), pixelWidth: 720)
                        .frame(width: Metrics.pick(260, tv: 520), height: Metrics.pick(146, tv: 292))
                        .clipShape(RoundedRectangle(cornerRadius: 14))
                    Text(controller.courseId == nil ? "\(n.code) \u{00B7} \(n.title)" : n.title)
                        .display(Metrics.pick(20, tv: 36), weight: 600)
                        .foregroundStyle(Palette.text)
                        .multilineTextAlignment(.center)
                    if let note = n.note, !note.isEmpty {
                        Text(note)
                            .bodyText(Metrics.pick(14, tv: 24))
                            .foregroundStyle(Palette.soft)
                            .multilineTextAlignment(.center)
                            .frame(maxWidth: Metrics.isTV ? 900 : 420)
                    }
                }
                if let c = controller.countdown {
                    Text("Starting in \(c) s")
                        .bodyText(Metrics.pick(15, tv: 26))
                        .foregroundStyle(Palette.soft)
                        .accessibilityLabel("Next \(controller.courseId == nil ? "episode" : "lesson") starts in \(c) seconds")
                }
                HStack(spacing: 16) {
                    Button {
                        Task { await controller.playNext() }
                    } label: {
                        Label("Play now", systemImage: "play.fill")
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    Button("Cancel") { controller.cancelCountdown() }
                        .buttonStyle(SecondaryButtonStyle())
                }
            }
            .padding(24)
        }
        .accessibilityElement(children: .contain)
    }
}

/// A brief, non-focusable banner at the top of the player: why the episode that just started is the one it is.
struct EpisodeNoteBanner: View {
    let controller: PlaybackController

    var body: some View {
        Group {
            if let note = controller.episodeNote {
                Text(note)
                    .bodyText(Metrics.pick(14, tv: 24))
                    .foregroundStyle(Palette.text)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, Metrics.pick(16, tv: 28))
                    .padding(.vertical, Metrics.pick(10, tv: 16))
                    .background(Color.black.opacity(0.78), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .frame(maxWidth: Metrics.isTV ? 900 : 560)
                    .padding(.top, Metrics.pick(64, tv: 100))
                    .transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.25), value: controller.episodeNote)
        .allowsHitTesting(false)
    }
}

/// "Playing in lower quality to keep it smooth", while the server has stepped the quality down (or says it can go back up),
/// with a one-press way back to the original on iPhone and iPad. On Apple TV the system player owns the remote, so the
/// way back is Quality > Back to original quality in its transport bar (the line says so).
struct QualityNoticeBanner: View {
    let controller: PlaybackController

    var body: some View {
        Group {
            if let line = controller.qualityLine {
                VStack(spacing: 8) {
                    Text(Metrics.isTV ? line + " Open Quality in the player's menu to go back." : line)
                        .bodyText(Metrics.pick(14, tv: 24))
                        .foregroundStyle(Palette.text)
                        .multilineTextAlignment(.center)
                    #if !os(tvOS)
                    Button { Task { await controller.backToOriginal() } } label: { Text("Original quality") }
                        .buttonStyle(SecondaryButtonStyle())
                    #endif
                }
                .padding(.horizontal, Metrics.pick(16, tv: 28))
                .padding(.vertical, Metrics.pick(10, tv: 16))
                .background(Color.black.opacity(0.78), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                .frame(maxWidth: Metrics.isTV ? 1000 : 560)
                .padding(.top, Metrics.pick(120, tv: 190))
                .transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.25), value: controller.qualityLine)
    }
}

/// `StartNotice`'s words, shown after 5 s (and 20 s) without a picture (same words in every app).
struct SlowSourceNote: View {
    let text: String
    var body: some View {
        Text(text)
            .bodyText(Metrics.pick(14, tv: 22))
            .foregroundStyle(Palette.muted)
            .multilineTextAlignment(.center)
            .accessibilityAddTraits(.updatesFrequently)
    }
}

/// Spinner, "cannot play" and error states shared by both players.
struct PlayerStatusView: View {
    let phase: PlaybackController.Phase
    let title: String
    /// `StartNotice`'s words under the spinner.
    var startNotice: String?
    /// "Step 2 of 3 · Fetching the first part" above the notice (nothing from an older server).
    var startStep: String?
    let onRetry: () -> Void
    let onClose: () -> Void

    var body: some View {
        VStack(spacing: Metrics.pick(18, tv: 32)) {
            switch phase {
            case .loading, .playing:
                ProgressView().controlSize(Metrics.isTV ? .large : .regular).tint(.white)
                if !title.isEmpty { Text(title).bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.soft) }
                if let startStep { SlowSourceNote(text: startStep) }
                if let startNotice { SlowSourceNote(text: startNotice) }
                // never a dead end: a way out while it loads
                if case .loading = phase { Button("Close", action: onClose).buttonStyle(SecondaryButtonStyle()) }
            case .unsupported(let message):
                Image(systemName: "film.stack").font(.system(size: Metrics.pick(34, tv: 64))).foregroundStyle(Palette.muted)
                Text("This file can't be played here")
                    .display(Metrics.pick(20, tv: 38), weight: 600)
                    .foregroundStyle(Palette.text)
                Text(message)
                    .bodyText(Metrics.pick(15, tv: 24))
                    .foregroundStyle(Palette.soft)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: Metrics.isTV ? 1000 : 480)
                Button("Close", action: onClose).buttonStyle(PrimaryButtonStyle())
            case .unavailable(let message):
                Image(systemName: "film.stack").font(.system(size: Metrics.pick(34, tv: 64))).foregroundStyle(Palette.muted)
                Text(message)
                    .display(Metrics.pick(20, tv: 38), weight: 600)
                    .foregroundStyle(Palette.text)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: Metrics.isTV ? 1000 : 480)
                Button("Close", action: onClose).buttonStyle(PrimaryButtonStyle())
            case .stopped(let message):
                Image(systemName: "stop.circle").font(.system(size: Metrics.pick(34, tv: 64))).foregroundStyle(Palette.muted)
                Text("Stream stopped")
                    .display(Metrics.pick(20, tv: 38), weight: 600)
                    .foregroundStyle(Palette.text)
                Text(message)
                    .bodyText(Metrics.pick(15, tv: 24))
                    .foregroundStyle(Palette.soft)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: Metrics.isTV ? 1000 : 480)
                Button("Back to the title", action: onClose).buttonStyle(PrimaryButtonStyle())
            case .restarting(let atMs, let slow):
                Circle().fill(Color.accentColor).frame(width: 14, height: 14)
                    .phaseAnimator([0.3, 1.0]) { c, o in c.opacity(o) } animation: { _ in .easeInOut(duration: 1.2) }
                    .accessibilityHidden(true)
                Text(slow ? ServerState.slowTitle : "Tachyon is restarting")
                    .display(Metrics.pick(22, tv: 40), weight: 600)
                    .foregroundStyle(Palette.text)
                Text(slow
                     ? ServerState.slowText(live: false, what: "this", at: Format.timecode(ms: atMs))
                     : "The server is being updated. As soon as it's back, this carries on from \(Format.timecode(ms: atMs)). No need to do anything.")
                    .bodyText(Metrics.pick(15, tv: 24))
                    .foregroundStyle(Palette.soft)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: Metrics.isTV ? 1000 : 480)
                Button("Leave the player", action: onClose).buttonStyle(SecondaryButtonStyle())
            case .failed(let message):
                Image(systemName: "exclamationmark.triangle").font(.system(size: Metrics.pick(34, tv: 64))).foregroundStyle(Palette.muted)
                Text("Playback failed")
                    .display(Metrics.pick(20, tv: 38), weight: 600)
                    .foregroundStyle(Palette.text)
                // plain words first; anything after a blank line is the technical code
                let parts = message.components(separatedBy: "\n\n")
                Text(parts[0])
                    .bodyText(Metrics.pick(15, tv: 24))
                    .foregroundStyle(Palette.soft)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: Metrics.isTV ? 1000 : 480)
                if parts.count > 1 {
                    Text(parts[1...].joined(separator: " "))
                        .bodyText(Metrics.pick(11, tv: 18))
                        .foregroundStyle(Palette.muted)
                }
                HStack {
                    Button("Try again", action: onRetry).buttonStyle(PrimaryButtonStyle())
                    Button("Close", action: onClose).buttonStyle(SecondaryButtonStyle())
                }
            }
        }
        .padding(24)
    }
}
