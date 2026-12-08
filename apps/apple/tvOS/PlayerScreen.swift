import SwiftUI
import AVKit
import TachyonKit

/// tvOS: AVPlayerViewController gives native Siri Remote handling (scrub, audio and subtitle menus).
struct PlayerScreen: View {
    @Environment(AppModel.self) private var app
    let titleId: String
    var queue: QueueCursor?
    @State private var controller = PlaybackController()

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if controller.phase == .playing {
                if controller.countdown != nil {
                    NextUpView(controller: controller)
                } else {
                    NativePlayer(player: controller.player, skip: controller.skipAction, label: controller.skipLabel) {
                        controller.performSkip()
                    }
                    .ignoresSafeArea()
                }
            } else {
                PlayerStatusView(
                    phase: controller.phase,
                    title: controller.title,
                    onRetry: { Task { await controller.start(titleId: titleId, app: app, queue: queue) } },
                    onClose: { app.playbackEnded() }
                )
            }
        }
        .task { await controller.start(titleId: titleId, app: app, queue: queue) }
        .onDisappear { controller.stop() }
    }
}

private struct NativePlayer: UIViewControllerRepresentable {
    let player: AVPlayer
    let skip: SkipAction?
    let label: String
    let onSkip: () -> Void

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let vc = AVPlayerViewController()
        vc.player = player
        vc.showsPlaybackControls = true
        return vc
    }

    func updateUIViewController(_ vc: AVPlayerViewController, context: Context) {
        if vc.player !== player { vc.player = player }
        // Skip Intro / Skip Credits / Next Episode appear as a contextual action on the player.
        if skip != nil {
            let action = UIAction(title: label, image: UIImage(systemName: skip?.symbol ?? "forward.fill")) { _ in onSkip() }
            vc.contextualActions = [action]
        } else if !vc.contextualActions.isEmpty {
            vc.contextualActions = []
        }
    }
}
