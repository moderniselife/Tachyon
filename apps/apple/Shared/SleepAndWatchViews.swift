import SwiftUI
import TachyonKit

/// What is asked of the person over the player.
enum PlayerQuestion: Equatable {
    /// "Are you still watching?" after this many episodes started by themselves.
    case stillWatching(episodes: Int)
    /// Playback was stopped (sleep timer, nobody answered): the words, where it stopped, and whether the episode had ended.
    case halted(message: String, atMs: Int, ended: Bool)
}

/// "Are you still watching?" and the sleep timer's "Sleep timer ended. Playback paused." Full screen, calm,
/// the first button has the focus (the Apple TV remote's one click answers it).
struct PlayerQuestionView: View {
    let controller: PlaybackController
    let question: PlayerQuestion
    let onClose: () -> Void
    @Environment(AppModel.self) private var app
    @FocusState private var firstFocused: Bool

    var body: some View {
        ZStack {
            Color.black.opacity(0.88).ignoresSafeArea()
            VStack(spacing: Metrics.pick(18, tv: 32)) {
                switch question {
                case .stillWatching(let n):
                    Text("Are you still watching?")
                        .display(Metrics.pick(24, tv: 44), weight: 600)
                        .foregroundStyle(Palette.text)
                        .multilineTextAlignment(.center)
                    Text("The last \(n) episodes started by themselves. Playback stops in a minute if nobody answers.")
                        .bodyText(Metrics.pick(15, tv: 26))
                        .foregroundStyle(Palette.soft)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: Metrics.isTV ? 1000 : 460)
                    HStack(spacing: 16) {
                        Button("Keep watching") { controller.keepWatching() }
                            .buttonStyle(PrimaryButtonStyle())
                            .focused($firstFocused)
                        Button("Stop", action: onClose).buttonStyle(SecondaryButtonStyle())
                    }
                case .halted(let message, _, let ended):
                    Text(message)
                        .display(Metrics.pick(24, tv: 44), weight: 600)
                        .foregroundStyle(Palette.text)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: Metrics.isTV ? 1200 : 460)
                    HStack(spacing: 16) {
                        if !ended || controller.next != nil || controller.queue != nil {
                            Button(ended ? "Play next episode" : "Resume") { Task { await controller.resumeAfterHalt(app: app) } }
                                .buttonStyle(PrimaryButtonStyle())
                                .focused($firstFocused)
                            Button("Leave", action: onClose).buttonStyle(SecondaryButtonStyle())
                        } else {
                            Button("Leave", action: onClose).buttonStyle(PrimaryButtonStyle()).focused($firstFocused)
                        }
                    }
                }
            }
            .padding(24)
        }
        .accessibilityElement(children: .contain)
        .onAppear { firstFocused = true }
    }
}

/// The player's Sleep timer button (iPhone, iPad and the Mac app).
struct SleepTimerMenu: View {
    let controller: PlaybackController
    var onOpen: () -> Void = {}

    var body: some View {
        Menu {
            ForEach(SleepChoice.allCases) { c in
                Button {
                    controller.setSleep(c)
                } label: {
                    Label(c.label(film: controller.isFilm), systemImage: controller.sleepTimer.choice == c ? "checkmark" : "")
                }
            }
        } label: {
            Image(systemName: controller.sleepTimer.choice == .off ? "moon.zzz" : "moon.zzz.fill")
                .frame(width: 44, height: 44).foregroundStyle(.white)
        }
        .accessibilityLabel(controller.sleepTimer.label() ?? "Sleep timer")
        .simultaneousGesture(TapGesture().onEnded { onOpen() })
    }
}
