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
    @State private var showFind = false
    @State private var showConnection = false
    /// Stats for nerds: hidden until the transport bar's Stats menu turns it on.
    @State private var showStats = false

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if controller.phase == .playing {
                if let q = controller.question {
                    PlayerQuestionView(controller: controller, question: q, onClose: { app.playbackEnded() })
                } else if controller.countdown != nil {
                    NextUpView(controller: controller)
                } else {
                    NativePlayer(
                        player: controller.player,
                        skip: controller.skipAction,
                        label: controller.skipLabel,
                        versions: controller.versions,
                        currentFileId: controller.currentFileId,
                        chapters: controller.chapters,
                        subtitles: controller.externalSubtitles,
                        selectedSubtitle: controller.selectedExternal,
                        cue: controller.currentCue,
                        canFindSubtitles: controller.subtitlesEnabled,
                        subtitleOffset: controller.subtitleOffsetMs,
                        speed: controller.speed,
                        speedOptions: controller.speedOptions,
                        dubLanguages: controller.dubAvailable ? controller.dubLanguageChoices : [],
                        dubMixes: controller.dubMixChoices,
                        dubLanguage: controller.dubLanguage,
                        dubMix: controller.dubMix,
                        dubLine: controller.dubStateLine,
                        onDub: { controller.chooseDub(language: $0) },
                        onDubMix: { controller.chooseDubMix($0) },
                        onSpeed: { controller.setSpeed($0) },
                        sleepChoice: controller.sleepTimer.choice,
                        sleepFilm: controller.isFilm,
                        onSleep: { controller.setSleep($0) },
                        quality: controller.session?.quality,
                        onQuality: { id in Task { await controller.chooseQuality(id) } },
                        onOriginalQuality: { Task { await controller.backToOriginal() } },
                        onNudge: { controller.nudgeSubtitles(by: $0) },
                        onVersion: { id in Task { await controller.switchVersion(id) } },
                        onChapter: { ms in controller.seek(toSeconds: Double(ms) / 1000) },
                        onSubtitle: { controller.selectExternalSubtitle($0) },
                        onFind: { controller.player.pause(); showFind = true },
                        onConnectionTest: { controller.player.pause(); showConnection = true },
                        statsOn: showStats,
                        onStats: { showStats.toggle() },
                        party: controller.party.party,
                        onPartyStart: { Task { try? await controller.party.start() } },
                        onPartyLeave: { controller.party.leave() },
                        updateMenu: updateVoteMenu(app.updateNotice, app: app)
                    ) {
                        controller.performSkip()
                    }
                    .ignoresSafeArea()
                    .overlay(alignment: .topLeading) {
                        if showStats {
                            // not focusable and not touchable: the remote keeps driving the system player under it
                            PlayerStatsPanel(controller: controller)
                                .frame(width: 1700)
                                .frame(maxHeight: 940)
                                .padding(.leading, 80)
                                .padding(.top, 60)
                                .allowsHitTesting(false)
                        }
                    }
                }
            } else {
                PlayerStatusView(
                    phase: controller.phase,
                    title: controller.title,
                    startNotice: controller.startNotice,
                    startStep: controller.startStep,
                    onRetry: { Task { await controller.retry(app: app, fallbackTitleId: titleId, queue: queue, fileId: fileId) } },
                    onClose: { app.playbackEnded() }
                )
            }
        }
        .overlay(alignment: .top) { RestartNoticeBanner() }
        .overlay(alignment: .bottom) {
            if controller.phase == .playing, let n = controller.startNotice {
                SlowSourceNote(text: n).padding(.bottom, 80).allowsHitTesting(false)
            }
        }
        .overlay(alignment: .top) { EpisodeNoteBanner(controller: controller) }
        .overlay(alignment: .top) { QualityNoticeBanner(controller: controller) }
        .overlay(alignment: .top) { DubNoteBanner(controller: controller) }
        .task { await controller.start(titleId: titleId, app: app, queue: queue, fileId: fileId) }
        .onDisappear { controller.stop() }
        .fullScreenCover(isPresented: $showConnection, onDismiss: {
            if controller.phase == .playing { controller.player.play() }
        }) {
            ConnectionTestSheet(titleId: controller.currentTitleId ?? titleId) { showConnection = false }
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        .fullScreenCover(isPresented: $showFind, onDismiss: {
            if controller.phase == .playing { controller.player.play() }
        }) {
            FindSubtitlesView(controller: controller) { showFind = false }
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
    }
}

private struct NativePlayer: UIViewControllerRepresentable {
    let player: AVPlayer
    let skip: SkipAction?
    let label: String
    let versions: [Version]
    let currentFileId: String?
    let chapters: [Chapter]
    let subtitles: [SubtitleTrack]
    let selectedSubtitle: Int?
    let cue: String?
    let canFindSubtitles: Bool
    let subtitleOffset: Int
    let speed: Float
    let speedOptions: [Float]
    let dubLanguages: [DubLanguage]
    let dubMixes: [DubMixChoice]
    let dubLanguage: String?
    let dubMix: String
    let dubLine: String?
    let onDub: (String?) -> Void
    let onDubMix: (String) -> Void
    let onSpeed: (Float) -> Void
    let sleepChoice: SleepChoice
    let sleepFilm: Bool
    let onSleep: (SleepChoice) -> Void
    let quality: PlayQuality?
    let onQuality: (String) -> Void
    let onOriginalQuality: () -> Void
    let onNudge: (Int) -> Void
    let onVersion: (String) -> Void
    let onChapter: (Int) -> Void
    let onSubtitle: (Int?) -> Void
    let onFind: () -> Void
    let onConnectionTest: () -> Void
    let statsOn: Bool
    let onStats: () -> Void
    let party: Party?
    let onPartyStart: () -> Void
    let onPartyLeave: () -> Void
    /// The server update vote (while one is open), first in the menus so it is easy to find.
    let updateMenu: UIMenu?
    let onSkip: () -> Void

    final class Coordinator {
        var label: UILabel?
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let vc = AVPlayerViewController()
        vc.player = player
        vc.showsPlaybackControls = true
        // External WebVTT subtitles are drawn over the picture (AVPlayer has no sidecar track for them).
        if let overlay = vc.contentOverlayView {
            let label = UILabel()
            label.numberOfLines = 0
            label.textAlignment = .center
            label.textColor = .white
            label.font = .systemFont(ofSize: 44, weight: .medium)
            label.backgroundColor = UIColor.black.withAlphaComponent(0.6)
            label.isHidden = true
            label.translatesAutoresizingMaskIntoConstraints = false
            overlay.addSubview(label)
            NSLayoutConstraint.activate([
                label.centerXAnchor.constraint(equalTo: overlay.centerXAnchor),
                label.bottomAnchor.constraint(equalTo: overlay.bottomAnchor, constant: -110),
                label.widthAnchor.constraint(lessThanOrEqualTo: overlay.widthAnchor, multiplier: 0.8),
            ])
            context.coordinator.label = label
        }
        return vc
    }

    func updateUIViewController(_ vc: AVPlayerViewController, context: Context) {
        if vc.player !== player { vc.player = player }
        context.coordinator.label?.text = cue
        context.coordinator.label?.isHidden = (cue ?? "").isEmpty
        // Custom menus in the transport bar: Version, Chapters, Subtitles.
        var menus: [UIMenuElement] = []
        if let updateMenu { menus.append(updateMenu) }
        if versions.count > 1 {
            let groups = VersionPicker.groups(versions)
            let sections: [UIMenuElement] = groups.map { g in
                let actions: [UIMenuElement] = g.versions.map { v in
                    UIAction(title: VersionPicker.text(v), state: v.fileId == currentFileId ? .on : .off) { _ in onVersion(v.fileId) }
                }
                return groups.count > 1 ? UIMenu(title: g.name, options: .displayInline, children: actions) : UIMenu(options: .displayInline, children: actions)
            }
            menus.append(UIMenu(title: "Version", image: UIImage(systemName: "film.stack"), children: sections))
        }
        if chapters.count > 1 {
            let actions: [UIMenuElement] = chapters.enumerated().map { i, c in
                UIAction(title: "\(ChapterLogic.name(c, index: i)) \u{00B7} \(Format.timecode(ms: c.startMs))") { _ in onChapter(c.startMs) }
            }
            menus.append(UIMenu(title: "Chapters", image: UIImage(systemName: "list.bullet.rectangle"), children: actions))
        }
        if !subtitles.isEmpty || canFindSubtitles {
            var actions: [UIMenuElement] = []
            if selectedSubtitle != nil {
                // Subtitles out of step with the picture: move them (first, so they're right there after picking a track).
                var timing: [UIMenuElement] = [
                    UIAction(title: "Show earlier", image: UIImage(systemName: "backward")) { _ in onNudge(-SubtitleTiming.step) },
                    UIAction(title: "Show later", image: UIImage(systemName: "forward")) { _ in onNudge(SubtitleTiming.step) },
                ]
                if subtitleOffset != 0 {
                    timing.append(UIAction(title: "Reset timing", image: UIImage(systemName: "arrow.uturn.backward")) { _ in onNudge(0) })
                }
                actions.append(UIMenu(title: "Timing: \(SubtitleTiming.label(subtitleOffset))", options: .displayInline, children: timing))
            }
            actions.append(UIAction(title: "Off", state: selectedSubtitle == nil ? .on : .off) { _ in onSubtitle(nil) })
            for (i, t) in subtitles.enumerated() {
                actions.append(UIAction(title: t.displayName, state: selectedSubtitle == i ? .on : .off) { _ in onSubtitle(i) })
            }
            if canFindSubtitles {
                actions.append(UIAction(title: "Find subtitles\u{2026}", image: UIImage(systemName: "magnifyingglass")) { _ in onFind() })
            }
            menus.append(UIMenu(title: "Subtitles", image: UIImage(systemName: "captions.bubble"), children: actions))
        }
        if !dubLanguages.isEmpty {
            // AI dubbing: the language to hear (the stream's own audio menu lists the dub tracks too), and the mix.
            var rows: [UIMenuElement] = [UIAction(title: "Original sound", state: dubLanguage == nil ? .on : .off) { _ in onDub(nil) }]
            rows += dubLanguages.map { l in
                UIAction(title: l.name, state: dubLanguage.map { DubLogic.sameLanguage($0, l.code) } == true ? .on : .off) { _ in onDub(l.code) }
            }
            let mixRows: [UIMenuElement] = dubMixes.map { m in
                UIAction(title: m.name, state: dubMix == m.id ? .on : .off) { _ in onDubMix(m.id) }
            }
            var sections: [UIMenuElement] = [
                UIMenu(title: "Dub into\u{2026}", options: .displayInline, children: rows),
                UIMenu(title: "Dub sound", options: .displayInline, children: mixRows),
            ]
            if let dubLine {
                sections.append(UIMenu(options: .displayInline, children: [UIAction(title: dubLine, attributes: .disabled) { _ in }]))
            }
            menus.append(UIMenu(title: "Dub", image: UIImage(systemName: "person.wave.2"), children: sections))
        }
        // Quality: Auto keeps the original unless it can't keep up; a step down by the server has its one-press way back first.
        if let quality {
            let chosen = PlayerQuality.chosen(quality)
            var rows: [UIMenuElement] = []
            if quality.automatic {
                rows.append(UIAction(title: "Back to original quality", image: UIImage(systemName: "arrow.uturn.backward")) { _ in onOriginalQuality() })
            }
            rows.append(UIAction(title: "Auto", subtitle: "Original unless it can\u{2019}t keep up", state: chosen == "auto" ? .on : .off) { _ in onQuality("auto") })
            rows += quality.options.map { o in
                UIAction(title: o.label, state: chosen == o.id ? .on : .off) { _ in onQuality(o.id) }
            }
            menus.append(UIMenu(title: "Quality", image: UIImage(systemName: "slider.horizontal.3"), children: rows))
        }
        let speeds: [UIMenuElement] = speedOptions.map { r in
            UIAction(title: PlayerSpeed.label(r), state: r == speed ? .on : .off) { _ in onSpeed(r) }
        }
        // Watch together: friends type the code (Tachyon on their phone, TV or the web's /party page).
        if let party {
            var rows: [UIMenuElement] = party.members.map { m in
                UIAction(title: m.name + (m.you ? " (you)" : "") + (m.host ? " \u{00B7} started it" : ""), attributes: .disabled) { _ in }
            }
            rows.append(UIAction(title: "Leave the party", image: UIImage(systemName: "rectangle.portrait.and.arrow.right"), attributes: .destructive) { _ in onPartyLeave() })
            menus.append(UIMenu(title: "Party \(party.code)", image: UIImage(systemName: "person.2.fill"), children: rows))
        } else {
            menus.append(UIMenu(title: "Watch together", image: UIImage(systemName: "person.2"), children: [
                UIAction(title: "Start a watch party", image: UIImage(systemName: "person.2")) { _ in onPartyStart() },
            ]))
        }
        menus.append(UIMenu(title: "Connection", image: UIImage(systemName: "network"), children: [
            UIAction(title: "Test playback connection", image: UIImage(systemName: "network")) { _ in onConnectionTest() },
        ]))
        menus.append(UIMenu(title: "Stats for nerds", image: UIImage(systemName: "chart.xyaxis.line"), children: [
            UIAction(title: statsOn ? "Hide stats" : "Show stats", image: UIImage(systemName: "chart.xyaxis.line"), state: statsOn ? .on : .off) { _ in onStats() },
        ]))
        menus.append(UIMenu(title: "Speed", image: UIImage(systemName: "gauge.with.dots.needle.67percent"), children: speeds))
        let sleeps: [UIMenuElement] = SleepChoice.allCases.map { c in
            UIAction(title: c.label(film: sleepFilm), state: c == sleepChoice ? .on : .off) { _ in onSleep(c) }
        }
        menus.append(UIMenu(title: "Sleep timer", image: UIImage(systemName: "moon.zzz"), children: sleeps))
        if !menus.isEmpty || !vc.transportBarCustomMenuItems.isEmpty {
            vc.transportBarCustomMenuItems = menus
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
