import SwiftUI
import TachyonKit

/// Hosts the video player over the whole app (iPhone, iPad, Mac). Full screen it is the player; shrunk it is a
/// small window you can drag around while you browse. It is one view either way, so the stream, the
/// subtitles and the progress reports carry on without a restart.
struct PlayerHost: View {
    @Environment(AppModel.self) private var app
    /// Where the user dragged the window to, from its resting corner.
    @State private var dragged = CGSize.zero
    @GestureState private var dragging = CGSize.zero

    private let margin: CGFloat = 12

    var body: some View {
        if let target = app.playing {
            let mini = app.playerMinimized
            GeometryReader { geo in
                let size = miniSize(in: geo.size)
                let center = miniCenter(in: geo.size, size: size, extra: dragging)
                PlayerScreen(titleId: target.titleId, queue: target.queue, fileId: target.fileId)
                    .id(target.id)
                    .frame(width: mini ? size.width : geo.size.width, height: mini ? size.height : geo.size.height)
                    .clipShape(RoundedRectangle(cornerRadius: mini ? 14 : 0, style: .continuous))
                    .overlay {
                        if mini {
                            RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(.white.opacity(0.18), lineWidth: 1)
                                .allowsHitTesting(false)
                        }
                    }
                    .shadow(color: .black.opacity(mini ? 0.5 : 0), radius: 12, y: 4)
                    .position(x: mini ? center.x : geo.size.width / 2, y: mini ? center.y : geo.size.height / 2)
                    .gesture(mini ? dragGesture(in: geo.size, size: size) : nil)
                    .accessibilityElement(children: .contain)
                    .accessibilityAddTraits(mini ? [] : .isModal)
            }
            .ignoresSafeArea(edges: mini ? [] : .all)
            .environment(\.accent, app.accentColor)
            .preferredColorScheme(.dark)
            .onChange(of: mini) { _, _ in dragged = .zero }
        }
    }

    private func miniSize(in area: CGSize) -> CGSize {
        let w: CGFloat = area.width >= 700 ? 340 : 210
        return CGSize(width: w, height: (w * 9 / 16).rounded())
    }

    /// The corner it rests in: bottom right, above the tab bar (and the music bar when music plays).
    private func restCenter(in area: CGSize, size: CGSize) -> CGPoint {
        #if os(iOS)
        let tabBar: CGFloat = area.width >= 700 ? 0 : 56
        #else
        let tabBar: CGFloat = 0
        #endif
        let music: CGFloat = app.music.current != nil ? 64 : 0
        return CGPoint(
            x: area.width - margin - size.width / 2,
            y: area.height - margin - tabBar - music - size.height / 2
        )
    }

    /// Where it sits now: its corner plus how far it was dragged, kept inside the screen.
    private func miniCenter(in area: CGSize, size: CGSize, extra: CGSize = .zero) -> CGPoint {
        let rest = restCenter(in: area, size: size)
        let x = rest.x + dragged.width + extra.width
        let y = rest.y + dragged.height + extra.height
        return CGPoint(
            x: min(max(x, margin + size.width / 2), area.width - margin - size.width / 2),
            y: min(max(y, margin + size.height / 2), area.height - margin - size.height / 2)
        )
    }

    private func dragGesture(in area: CGSize, size: CGSize) -> some Gesture {
        DragGesture(minimumDistance: 6)
            .updating($dragging) { value, state, _ in state = value.translation }
            .onEnded { value in
                // Store where it landed (inside the screen), so it never rests off the edge.
                let landed = miniCenter(in: area, size: size, extra: value.translation)
                let rest = restCenter(in: area, size: size)
                dragged = CGSize(width: landed.width(from: rest), height: landed.height(from: rest))
            }
    }
}

private extension CGPoint {
    func width(from o: CGPoint) -> CGFloat { x - o.x }
    func height(from o: CGPoint) -> CGFloat { y - o.y }
}

/// Play or pause, expand and close on the small window.
struct MiniPlayerControls: View {
    let controller: PlaybackController
    let onExpand: () -> Void
    let onClose: () -> Void

    var body: some View {
        ZStack {
            if controller.isBuffering { ProgressView().tint(.white) }
            VStack {
                HStack {
                    Button(action: onExpand) { glyph("arrow.up.left.and.arrow.down.right") }
                        .accessibilityLabel("Expand player")
                    Spacer()
                    Button(action: onClose) { glyph("xmark") }
                        .accessibilityLabel("Close player")
                }
                Spacer()
                HStack {
                    Button { controller.togglePlay() } label: { glyph(controller.isPlaying ? "pause.fill" : "play.fill") }
                        .accessibilityLabel(controller.isPlaying ? "Pause" : "Play")
                    Spacer()
                }
            }
            .padding(6)
            VStack {
                Spacer()
                ProgressView(value: min(controller.currentSeconds, max(controller.durationSeconds, 1)), total: max(controller.durationSeconds, 1))
                    .progressViewStyle(.linear)
                    .tint(.white)
                    .scaleEffect(y: 0.6)
                    .allowsHitTesting(false)
            }
        }
        .buttonStyle(.plain)
    }

    private func glyph(_ name: String) -> some View {
        Image(systemName: name)
            .font(.system(size: 13, weight: .bold))
            .foregroundStyle(.white)
            .frame(width: 30, height: 30)
            .background(.black.opacity(0.55), in: Circle())
            .contentShape(Circle())
    }
}

/// The small window while the stream is still starting, or has stopped: say so briefly and offer a way out.
struct MiniPlayerStatus: View {
    let phase: PlaybackController.Phase
    let onExpand: () -> Void
    let onClose: () -> Void

    var body: some View {
        ZStack {
            Color.black
            switch phase {
            case .loading, .playing:
                ProgressView().tint(.white)
            default:
                Text("Playback stopped")
                    .bodyText(12, weight: 600, style: .caption1)
                    .foregroundStyle(Palette.soft)
            }
            VStack {
                HStack {
                    Button(action: onExpand) {
                        Image(systemName: "arrow.up.left.and.arrow.down.right").frame(width: 30, height: 30)
                    }
                    .accessibilityLabel("Expand player")
                    Spacer()
                    Button(action: onClose) {
                        Image(systemName: "xmark").frame(width: 30, height: 30)
                    }
                    .accessibilityLabel("Close player")
                }
                Spacer()
            }
            .font(.system(size: 13, weight: .bold))
            .foregroundStyle(.white)
            .buttonStyle(.plain)
            .padding(6)
        }
    }
}
