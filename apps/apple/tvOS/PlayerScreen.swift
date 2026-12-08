import SwiftUI
import AVKit
import TachyonKit

/// tvOS: AVPlayerViewController gives native Siri Remote handling (scrub, audio and subtitle menus).
struct PlayerScreen: View {
    @Environment(AppModel.self) private var app
    let titleId: String
    @State private var controller = PlaybackController()

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if controller.phase == .playing {
                if controller.countdown != nil {
                    NextUpView(controller: controller)
                } else {
                    NativePlayer(player: controller.player)
                        .ignoresSafeArea()
                }
            } else {
                PlayerStatusView(
                    phase: controller.phase,
                    title: controller.title,
                    onRetry: { Task { await controller.start(titleId: titleId, app: app) } },
                    onClose: { app.playbackEnded() }
                )
            }
        }
        .task { await controller.start(titleId: titleId, app: app) }
        .onDisappear { controller.stop() }
    }
}

private struct NativePlayer: UIViewControllerRepresentable {
    let player: AVPlayer

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let vc = AVPlayerViewController()
        vc.player = player
        vc.showsPlaybackControls = true
        return vc
    }

    func updateUIViewController(_ vc: AVPlayerViewController, context: Context) {
        if vc.player !== player { vc.player = player }
    }
}
