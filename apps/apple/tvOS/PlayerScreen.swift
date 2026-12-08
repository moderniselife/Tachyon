import SwiftUI
import AVKit
import TachyonKit

/// tvOS: AVPlayerViewController gives native Siri Remote handling (scrub, audio and subtitle menus).
struct PlayerScreen: View {
    @Environment(AppModel.self) private var app
    let titleId: String
    var queue: QueueCursor?
    var fileId: String?
    @State private var controller = PlaybackController()

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if controller.phase == .playing {
                if controller.countdown != nil {
                    NextUpView(controller: controller)
                } else {
                    NativePlayer(
                        player: controller.player,
                        skip: controller.skipAction,
                        label: controller.skipLabel,
                        versions: controller.versions,
                        currentFileId: controller.currentFileId,
                        onVersion: { id in Task { await controller.switchVersion(id) } }
                    ) {
                        controller.performSkip()
                    }
                    .ignoresSafeArea()
                }
            } else {
                PlayerStatusView(
                    phase: controller.phase,
                    title: controller.title,
                    onRetry: { Task { await controller.start(titleId: titleId, app: app, queue: queue, fileId: fileId) } },
                    onClose: { app.playbackEnded() }
                )
            }
        }
        .task { await controller.start(titleId: titleId, app: app, queue: queue, fileId: fileId) }
        .onDisappear { controller.stop() }
    }
}

private struct NativePlayer: UIViewControllerRepresentable {
    let player: AVPlayer
    let skip: SkipAction?
    let label: String
    let versions: [Version]
    let currentFileId: String?
    let onVersion: (String) -> Void
    let onSkip: () -> Void

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let vc = AVPlayerViewController()
        vc.player = player
        vc.showsPlaybackControls = true
        return vc
    }

    func updateUIViewController(_ vc: AVPlayerViewController, context: Context) {
        if vc.player !== player { vc.player = player }
        // "Version" in the transport bar: choosing one restarts it at the current position.
        if versions.count > 1 {
            let groups = VersionPicker.groups(versions)
            let sections: [UIMenuElement] = groups.map { g in
                let actions: [UIMenuElement] = g.versions.map { v in
                    UIAction(title: VersionPicker.text(v), state: v.fileId == currentFileId ? .on : .off) { _ in onVersion(v.fileId) }
                }
                return groups.count > 1 ? UIMenu(title: g.name, options: .displayInline, children: actions) : UIMenu(options: .displayInline, children: actions)
            }
            vc.transportBarCustomMenuItems = [UIMenu(title: "Version", image: UIImage(systemName: "film.stack"), children: sections)]
        } else if !vc.transportBarCustomMenuItems.isEmpty {
            vc.transportBarCustomMenuItems = []
        }
        // Skip Intro / Skip Credits / Next Episode appear as a contextual action on the player.
        if skip != nil {
            let action = UIAction(title: label, image: UIImage(systemName: skip?.symbol ?? "forward.fill")) { _ in onSkip() }
            vc.contextualActions = [action]
        } else if !vc.contextualActions.isEmpty {
            vc.contextualActions = []
        }
    }
}
