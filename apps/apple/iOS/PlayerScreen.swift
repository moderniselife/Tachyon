import SwiftUI
import AVFoundation
import AVKit
import TachyonKit

/// iPhone and iPad player: AVPlayerLayer with a custom controls overlay.
struct PlayerScreen: View {
    @Environment(AppModel.self) private var app
    @Environment(\.foldPosture) private var posture
    @Environment(\.toolbarEdge) private var toolbarEdge
    @Environment(\.verticalSizeClass) private var vSize
    let titleId: String
    var queue: QueueCursor?
    var fileId: String?
    @State private var controller = PlaybackController()
    @State private var controlsVisible = true
    @State private var hideTask: Task<Void, Never>?
    /// A menu (or the share sheet from one) was opened from the controls: they stay up until the
    /// video is tapped. Hiding them took the menu away mid-choice (the watch party's Invite).
    @State private var holdControls = false
    @State private var scrubbing = false
    @State private var scrubValue = 0.0
    @State private var showFind = false
    @State private var showConnection = false
    /// Stats for nerds: hidden until the player's stats button is pressed.
    @State private var showStats = false
    /// The width the controls have, and whether the folded buttons ("more") are showing, for a narrow screen.
    @State private var barWidth: CGFloat = 0
    @State private var moreOpen = false
    @State private var pip = PiPHolder()
    @State private var autoRetried = false
    /// True when a ready-made controller is injected (UI snapshots); skips contacting the server.
    private let isPreview: Bool

    init(titleId: String, queue: QueueCursor? = nil, fileId: String? = nil, preview: PlaybackController? = nil) {
        self.titleId = titleId
        self.queue = queue
        self.fileId = fileId
        self.isPreview = preview != nil
        _controller = State(initialValue: preview ?? PlaybackController())
    }

    /// Shrunk to the small window over the app (see `PlayerHost`): the same player, same stream.
    private var mini: Bool { app.playerMinimized }

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            switch controller.phase {
            case .playing where posture == .tabletop && !mini:
                tabletop
            case .playing:
                PlayerLayerView(player: controller.player, pip: pip)
                    .ignoresSafeArea()
                    .overlay(alignment: .top) { DubNoteBanner(controller: controller) }
                    .contentShape(Rectangle())
                    .onTapGesture { if mini { expand() } else { toggleControls() } }
                    .accessibilityHidden(true)
                if mini {
                    MiniPlayerControls(controller: controller, onExpand: expand, onClose: { app.playbackEnded() })
                }
                if let cue = controller.currentCue, !mini {
                    subtitleOverlay(cue)
                }
                if controller.isBuffering {
                    VStack(spacing: 12) {
                        ProgressView().controlSize(.large).tint(.white)
                        if let n = controller.startNotice { SlowSourceNote(text: n) }
                    }
                }
                if controlsVisible, !mini { controls.transition(.opacity) }
                if controller.skipAction != nil, controller.countdown == nil, !mini {
                    skipButton
                }
                if controller.countdown != nil, !mini {
                    NextUpView(controller: controller)
                }
                if showStats, !mini {
                    // as tall as the room between the top bar and the scrubber (never more), scrolling when the numbers are longer
                    PlayerStatsPanel(controller: controller) { showStats = false }
                        .frame(maxWidth: 440)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        .padding(.horizontal, 16)
                        .padding(.top, collapsed && moreOpen ? 190 : 72)
                        .padding(.bottom, vSize == .compact ? 76 : 130)
                }
            default:
                if mini {
                    MiniPlayerStatus(phase: controller.phase, onExpand: expand, onClose: { app.playbackEnded() })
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
        }
        .overlay(alignment: .top) { if !mini { RestartNoticeBanner() } }
        .overlay(alignment: .top) { if !mini { EpisodeNoteBanner(controller: controller) } }
        .overlay(alignment: .top) { if !mini { QualityNoticeBanner(controller: controller) } }
        // "Are you still watching?" / "Sleep timer ended. Playback paused."
        .overlay {
            if let q = controller.question, !mini {
                PlayerQuestionView(controller: controller, question: q, onClose: { app.playbackEnded() })
            }
        }
        .onChange(of: controller.question) { _, q in if q != nil, mini { expand() } }
        .hideSystemOverlays(!mini)
        #if os(macOS)
        // Mouse and keyboard: moving the pointer shows the controls; Space plays or pauses,
        // the arrow keys skip 10 seconds, Escape closes the player.
        .onContinuousHover { phase in
            if case .active = phase { showControls() }
        }
        .focusable()
        .focusEffectDisabled()
        .onKeyPress(.space) { controller.togglePlay(); showControls(); return .handled }
        .onKeyPress(.leftArrow) { controller.skip(by: -10); showControls(); return .handled }
        .onKeyPress(.rightArrow) { controller.skip(by: 10); showControls(); return .handled }
        .onExitCommand { if showStats { showStats = false } else { app.playbackEnded() } }
        #endif
        .task {
            guard !isPreview else { return }
            NowWatching.shared.begin(controller.player, title: controller.title) { app.playbackEnded() }
            await controller.start(titleId: titleId, app: app, queue: queue, fileId: fileId)
        }
        .onChange(of: controller.title) { _, t in NowWatching.shared.retitle(controller.player, t) }
        .onChange(of: controller.phase) { _, phase in
            guard case .failed = phase else { return }
            pip.detach()
            // A stream that failed to start (a slow first segment, a dropped connection) gets one
            // more go on its own before the error stays up.
            if !autoRetried {
                autoRetried = true
                Task { await controller.retry(app: app, fallbackTitleId: titleId, queue: queue, fileId: fileId) }
            }
        }
        .onChange(of: controlsVisible) { _, shown in PlaybackDiagnostics.shared.controls(shown) }
        .onChange(of: pip.isActive) { _, on in
            PlaybackDiagnostics.shared.pipActive = on
            PlaybackDiagnostics.shared.pip(on ? "pip-start" : "pip-end")
        }
        .onChange(of: controller.isPlaying) { _, playing in
            if playing { scheduleHide() } else { showControls() }
        }
        .onDisappear {
            hideTask?.cancel()
            pip.detach()
            NowWatching.shared.end(controller.player)
            controller.stop()
        }
        .sheet(isPresented: $showConnection, onDismiss: { if controller.phase == .playing { controller.player.play() } }) {
            ConnectionTestSheet(titleId: controller.currentTitleId ?? titleId) { showConnection = false }
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
                .presentationDetents([.medium, .large])
        }
        .sheet(isPresented: $showFind) {
            FindSubtitlesView(controller: controller) { showFind = false }
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
                .presentationDetents([.medium, .large])
        }
    }

    // MARK: Controls

    private var controls: some View {
        ZStack {
            LinearGradient(colors: [.black.opacity(0.45), .clear, .black.opacity(0.55)], startPoint: .top, endPoint: .bottom)
                .ignoresSafeArea()
                .allowsHitTesting(false)
            VStack(spacing: 0) {
                if toolbarEdge == .top {
                    topBar
                    Spacer()
                } else {
                    // Toolbars on the bottom edge (iOS 27.1 `toolbarVerticalEdge`): everything gathers there.
                    Spacer()
                    topBar.padding(.bottom, 8)
                }
                transport.padding(.bottom, 8)
                scrubber
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
        }
        .background(GeometryReader { geo in
            Color.clear.onChange(of: geo.size.width, initial: true) { _, w in barWidth = w }
        })
        .onChange(of: controlsVisible) { _, on in if !on { moreOpen = false } }
    }

    /// Half-folded (tabletop): the video fills the top half, the controls the bottom half, so nothing
    /// sits across the hinge. Same controller, so playback carries on through the change of pose.
    private var tabletop: some View {
        FoldSplit(axis: .vertical, primaryFraction: 0.5) {
            ZStack {
                Color.black
                PlayerLayerView(player: controller.player, pip: pip)
                    .contentShape(Rectangle())
                    .onTapGesture { controller.togglePlay() }
                    .accessibilityHidden(true)
                if let cue = controller.currentCue { subtitleOverlay(cue, lift: 12) }
                if controller.isBuffering { ProgressView().controlSize(.large).tint(.white) }
            }
        } secondary: {
            VStack(alignment: .leading, spacing: 14) {
                HStack(alignment: .top) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(controller.title).bodyText(18, weight: 600, style: .headline).foregroundStyle(.white).lineLimit(2)
                        if !controller.subtitle.isEmpty {
                            Text(controller.subtitle).bodyText(13, style: .footnote).foregroundStyle(Palette.soft).lineLimit(1)
                        }
                        Text(factsLine).bodyText(12, style: .caption1).foregroundStyle(Palette.muted).lineLimit(1)
                    }
                    Spacer(minLength: 8)
                    Button { app.playbackEnded() } label: {
                        Image(systemName: "chevron.down")
                            .font(.system(size: 20, weight: .semibold))
                            .frame(width: 44, height: 44)
                            .foregroundStyle(.white)
                    }
                    .accessibilityLabel("Close player")
                }
                HStack { Spacer(); transport; Spacer() }
                scrubber
                if controller.skipAction != nil, controller.countdown == nil {
                    Button { controller.performSkip() } label: {
                        Label(controller.skipLabel, systemImage: controller.skipAction?.symbol ?? "forward.fill")
                    }
                    .buttonStyle(SecondaryButtonStyle())
                }
                Spacer(minLength: 0)
            }
            .padding(16)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .background(Color.black)
        }
    }

    private var hasTrackMenus: Bool {
        true
            || !controller.subtitleOptions.isEmpty || !controller.externalSubtitles.isEmpty || controller.subtitlesEnabled
            || app.showCastButton || pip.isPossible
    }

    @ViewBuilder private var topBar: some View {
        if collapsed {
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .top, spacing: 8) {
                    titleCapsule
                    Spacer(minLength: 8)
                    Button {
                        withAnimation { moreOpen.toggle() }
                        holdOpen()
                    } label: {
                        Image(systemName: moreOpen ? "chevron.up" : "ellipsis")
                            .frame(width: 44, height: 44).foregroundStyle(.white)
                    }
                    .playerChrome(Circle())
                    .accessibilityLabel(moreOpen ? "Fewer options" : "More options")
                }
                if moreOpen {
                    WrapLayout(spacing: 0) { trackButtons }
                        .padding(4)
                        .playerChrome(RoundedRectangle(cornerRadius: 26))
                        .frame(maxWidth: .infinity, alignment: .trailing)
                        .transition(.opacity)
                }
            }
        } else {
            HStack(alignment: .top, spacing: 8) {
                titleCapsule
                Spacer(minLength: 8)
                HStack(spacing: 0) { trackButtons }
                    .opacity(hasTrackMenus ? 1 : 0)
                    .padding(.horizontal, hasTrackMenus ? 4 : 0)
                    .playerChrome(Capsule())
                    .frame(width: hasTrackMenus ? nil : 0)
            }
        }
    }

    /// Whether the buttons fold behind a "more" button: an iPhone held upright, or a narrow window.
    private var collapsed: Bool { PlayerBarLayout.collapses(width: Double(barWidth)) }

    private var titleCapsule: some View {
        HStack(spacing: 4) {
            Button { minimise() } label: {
                Image(systemName: "chevron.down")
                    .font(.system(size: 20, weight: .semibold))
                    .frame(width: 44, height: 44)
                    .foregroundStyle(.white)
            }
            .accessibilityLabel("Minimise player")
            Button { app.playbackEnded() } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 18, weight: .semibold))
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
                if let p = controller.party.party {
                    Label(p.members.count > 1 ? "\(p.members.count) watching together" : "Watch party \(p.code) \u{00B7} waiting for friends", systemImage: "person.2.fill")
                        .bodyText(12, style: .caption1).foregroundStyle(.white).lineLimit(1)
                }
            }
            .padding(.trailing, 16)
            }
            .playerChrome(Capsule())
    }

    @ViewBuilder private var trackButtons: some View {
            if controller.versions.count > 1 {
                let groups = VersionPicker.groups(controller.versions)
                Menu {
                    ForEach(groups) { g in
                        if groups.count > 1 {
                            Section(g.name) { versionRows(g) }
                        } else {
                            versionRows(g)
                        }
                    }
                } label: {
                    Image(systemName: "film.stack").frame(width: 44, height: 44).foregroundStyle(.white)
                }
                .accessibilityLabel("Version")
                .simultaneousGesture(TapGesture().onEnded { holdOpen() })
            }
            Menu {
                if controller.audioOptions.count > 1 {
                    Section("Track") {
                        ForEach(controller.audioOptions) { opt in
                            Button {
                                controller.selectAudio(opt.id)
                            } label: {
                                Label(opt.name, systemImage: controller.selectedAudio == opt.id ? "checkmark" : "")
                            }
                        }
                    }
                }
                DubMenuSection(controller: controller)
                Section("Speed") {
                    ForEach(controller.speedOptions, id: \.self) { r in
                        Button {
                            controller.setSpeed(r)
                        } label: {
                            Label(PlayerSpeed.label(r), systemImage: controller.speed == r ? "checkmark" : "")
                        }
                    }
                }
            } label: {
                Image(systemName: controller.speed == 1 ? "speaker.wave.2" : "gauge.with.dots.needle.67percent")
                    .frame(width: 44, height: 44).foregroundStyle(.white)
            }
            .accessibilityLabel("Audio and speed")
                .simultaneousGesture(TapGesture().onEnded { holdOpen() })
            .accessibilityValue(PlayerSpeed.label(controller.speed))
            if let q = controller.session?.quality {
                let chosen = PlayerQuality.chosen(q)
                Menu {
                    if q.automatic {
                        Button { Task { await controller.backToOriginal() } } label: {
                            Label("Back to original quality", systemImage: "arrow.uturn.backward")
                        }
                        Divider()
                    }
                    Button { Task { await controller.chooseQuality("auto") } } label: {
                        Label("Auto: original unless it can\u{2019}t keep up", systemImage: chosen == "auto" ? "checkmark" : "")
                    }
                    ForEach(q.options) { o in
                        Button { Task { await controller.chooseQuality(o.id) } } label: {
                            Label(o.label, systemImage: chosen == o.id ? "checkmark" : "")
                        }
                    }
                } label: {
                    Image(systemName: "slider.horizontal.3").frame(width: 44, height: 44).foregroundStyle(.white)
                }
                .accessibilityLabel("Quality")
                .accessibilityValue(q.automatic ? "Lowered automatically" : q.options.first { $0.id == chosen }?.label ?? "Auto")
                .simultaneousGesture(TapGesture().onEnded { holdOpen() })
            }
            if controller.chapters.count > 1 {
                Menu {
                    let now = ChapterLogic.index(at: Int(controller.currentSeconds * 1000), in: controller.chapters)
                    ForEach(Array(controller.chapters.enumerated()), id: \.offset) { i, c in
                        Button {
                            controller.seek(toSeconds: Double(c.startMs) / 1000)
                            scheduleHide()
                        } label: {
                            Label("\(ChapterLogic.name(c, index: i)) \u{00B7} \(Format.timecode(ms: c.startMs))", systemImage: now == i ? "checkmark" : "")
                        }
                    }
                } label: {
                    Image(systemName: "list.bullet.rectangle").frame(width: 44, height: 44).foregroundStyle(.white)
                }
                .accessibilityLabel("Chapters")
                .simultaneousGesture(TapGesture().onEnded { holdOpen() })
            }
            if !controller.subtitleOptions.isEmpty || !controller.externalSubtitles.isEmpty || controller.subtitlesEnabled {
                Menu {
                    if controller.selectedExternal != nil {
                        // Subtitles out of step with the picture: move them (first, so they're right there after picking a track).
                        Section("Timing: \(SubtitleTiming.label(controller.subtitleOffsetMs))") {
                            Button { controller.nudgeSubtitles(by: -SubtitleTiming.step) } label: {
                                Label("Show earlier", systemImage: "backward")
                            }
                            Button { controller.nudgeSubtitles(by: SubtitleTiming.step) } label: {
                                Label("Show later", systemImage: "forward")
                            }
                            if controller.subtitleOffsetMs != 0 {
                                Button { controller.nudgeSubtitles(by: 0) } label: {
                                    Label("Reset timing", systemImage: "arrow.uturn.backward")
                                }
                            }
                        }
                        Divider()
                    }
                    Button {
                        controller.selectSubtitle(nil)
                        controller.selectExternalSubtitle(nil)
                    } label: {
                        Label("Off", systemImage: (controller.selectedSubtitle == nil && controller.selectedExternal == nil) ? "checkmark" : "")
                    }
                    ForEach(controller.subtitleOptions) { opt in
                        Button {
                            controller.selectSubtitle(opt.id)
                        } label: {
                            Label(opt.name, systemImage: controller.selectedSubtitle == opt.id ? "checkmark" : "")
                        }
                    }
                    if !controller.externalSubtitles.isEmpty {
                        Divider()
                        ForEach(Array(controller.externalSubtitles.enumerated()), id: \.offset) { i, track in
                            Button {
                                controller.selectExternalSubtitle(i)
                            } label: {
                                Label(track.displayName, systemImage: controller.selectedExternal == i ? "checkmark" : "")
                            }
                        }
                    }
                    if controller.subtitlesEnabled {
                        Divider()
                        Button {
                            showFind = true
                        } label: {
                            Label("Find subtitles\u{2026}", systemImage: "magnifyingglass")
                        }
                    }
                } label: {
                    Image(systemName: "captions.bubble").frame(width: 44, height: 44).foregroundStyle(.white)
                }
                .accessibilityLabel("Subtitles")
                .simultaneousGesture(TapGesture().onEnded { holdOpen() })
            }
            SleepTimerMenu(controller: controller, onOpen: holdOpen)
            partyMenu
            Button {
                // paused, so the picture does not use the bandwidth being measured
                controller.player.pause()
                showConnection = true
            } label: {
                Image(systemName: "network").frame(width: 44, height: 44).foregroundStyle(.white)
            }
            .accessibilityLabel("Test playback connection")
            Button {
                showStats.toggle()
            } label: {
                Image(systemName: "chart.xyaxis.line").frame(width: 44, height: 44).foregroundStyle(showStats ? Palette.accentDefault : .white)
            }
            .accessibilityLabel("Stats for nerds")
            .accessibilityAddTraits(showStats ? .isSelected : [])
            if app.showCastButton {
                AirPlayButton()
                    .frame(width: 44, height: 44)
                    .accessibilityLabel("AirPlay")
            }
            if pip.isPossible {
                Button { pip.start() } label: {
                    Image(systemName: "pip.enter").frame(width: 44, height: 44).foregroundStyle(.white)
                }
                .accessibilityLabel("Picture in Picture")
            }
    }

    /// Watch together: start a party, or see its code and who's here, invite, leave.
    private var partyMenu: some View {
        let p = controller.party.party
        return Menu {
            if let p {
                Section("Watch party \(p.code)") {
                    ForEach(p.members, id: \.self) { m in
                        Text(m.name + (m.you ? " (you)" : "") + (m.host ? " \u{00B7} started it" : "") + (m.buffering ? " \u{00B7} loading" : ""))
                    }
                }
                if let url = app.client?.partyLink(code: p.code) {
                    ShareLink(item: url, subject: Text("Watch together"), message: Text("Watch \(p.displayTitle) with me on Tachyon (code \(p.code))")) {
                        Label("Invite", systemImage: "square.and.arrow.up")
                    }
                }
                Button(role: .destructive) { controller.party.leave() } label: {
                    Label("Leave the party", systemImage: "rectangle.portrait.and.arrow.right")
                }
            } else {
                Button {
                    Task {
                        do { try await controller.party.start() } catch { controller.party.note = error.localizedDescription }
                    }
                } label: {
                    Label("Start a watch party", systemImage: "person.2")
                }
                if let note = controller.party.note { Text(note) }
            }
        } label: {
            Image(systemName: p == nil ? "person.2" : "person.2.fill").frame(width: 44, height: 44).foregroundStyle(.white)
        }
        .accessibilityLabel(p.map { "Watch party, \($0.members.count) watching" } ?? "Watch together")
        .simultaneousGesture(TapGesture().onEnded { holdOpen() })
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
        .playerChrome(Capsule())
    }

    private var scrubber: some View {
        let duration = max(controller.durationSeconds, 1)
        return VStack(spacing: 2) {
            if scrubbing {
                let ms = Int(scrubValue * 1000)
                let chapter = ChapterLogic.label(at: ms, in: controller.chapters)
                if let manifest = controller.trickplay {
                    TrickplayPreview(manifest: manifest, positionMs: ms, chapter: chapter)
                        .padding(.bottom, 6)
                } else {
                    Text([chapter, Format.timecode(ms: ms)].compactMap { $0 }.joined(separator: " \u{00B7} "))
                        .bodyText(12, weight: 600, style: .caption1)
                        .monospacedDigit()
                        .foregroundStyle(.white)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Color.black.opacity(0.6), in: Capsule())
                        .padding(.bottom, 6)
                }
            }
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
            .overlay { chapterTicks(duration: duration) }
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
        .padding(.horizontal, 20)
        .padding(.vertical, 10)
        .playerChrome(RoundedRectangle(cornerRadius: Radius.panel, style: .continuous))
    }

    /// Chapter starts as thin marks over the slider track (the track is inset by about the thumb radius).
    private func chapterTicks(duration: Double) -> some View {
        GeometryReader { geo in
            let inset: CGFloat = 14
            let width = max(0, geo.size.width - inset * 2)
            ForEach(Array(ChapterLogic.ticks(controller.chapters, durationMs: Int(duration * 1000)).enumerated()), id: \.offset) { _, t in
                Rectangle()
                    .fill(Color.black.opacity(0.7))
                    .frame(width: 2, height: 8)
                    .position(x: inset + width * CGFloat(t), y: geo.size.height / 2)
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private var skipButton: some View {
        VStack {
            Spacer()
            HStack {
                Spacer()
                Button {
                    controller.performSkip()
                } label: {
                    Label(controller.skipLabel, systemImage: controller.skipAction?.symbol ?? "forward.fill")
                }
                .buttonStyle(SecondaryButtonStyle())
                .padding(.bottom, controlsVisible ? 190 : 24)
                .accessibilityLabel(controller.skipLabel)
            }
        }
        .padding(.horizontal, 16)
    }

    @ViewBuilder
    private func versionRows(_ g: VersionPicker.Group) -> some View {
        ForEach(g.versions) { v in
            Button {
                Task { await controller.switchVersion(v.fileId) }
            } label: {
                Label(VersionPicker.text(v), systemImage: controller.currentFileId == v.fileId ? "checkmark" : "film")
            }
        }
    }

    private func subtitleOverlay(_ text: String, lift: CGFloat? = nil) -> some View {
        VStack {
            Spacer()
            Text(text)
                .bodyText(18, weight: 500, style: .body)
                .foregroundStyle(.white)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
                .background(Color.black.opacity(0.6), in: RoundedRectangle(cornerRadius: 6))
                .padding(.bottom, lift ?? (controlsVisible ? 200 : 36))
                .padding(.horizontal, 40)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func toggleControls() {
        controller.userInteracted()
        holdControls = false
        if controlsVisible { withAnimation { controlsVisible = false } } else { showControls() }
    }

    /// Shrinks the player to the small window; the video carries on and you can browse.
    private func minimise() {
        withAnimation(.spring(response: 0.35, dampingFraction: 0.85)) { app.playerMinimized = true }
    }

    private func expand() {
        withAnimation(.spring(response: 0.35, dampingFraction: 0.85)) { app.playerMinimized = false }
    }

    private func holdOpen() {
        controller.userInteracted()
        holdControls = true
        hideTask?.cancel()
    }

    private func showControls() {
        withAnimation { controlsVisible = true }
        scheduleHide()
    }

    private func scheduleHide() {
        hideTask?.cancel()
        guard controller.isPlaying, !holdControls else { return }
        hideTask = Task {
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            if !Task.isCancelled { withAnimation { controlsVisible = false } }
        }
    }
}

#if os(macOS)
/// AirPlay route picker (the system button); the player allows external playback.
struct AirPlayButton: NSViewRepresentable {
    func makeNSView(context: Context) -> AVRoutePickerView {
        let v = AVRoutePickerView()
        v.isRoutePickerButtonBordered = false
        return v
    }

    func updateNSView(_ v: AVRoutePickerView, context: Context) {}
}

/// The video surface: a layer-backed view holding the player's layer.
final class PlayerNSView: NSView {
    let playerLayer = AVPlayerLayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer = CALayer()
        layer?.backgroundColor = NSColor.black.cgColor
        playerLayer.videoGravity = .resizeAspect
        playerLayer.frame = bounds
        playerLayer.autoresizingMask = [.layerWidthSizable, .layerHeightSizable]
        layer?.addSublayer(playerLayer)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override func layout() {
        super.layout()
        playerLayer.frame = bounds
    }
}

struct PlayerLayerView: NSViewRepresentable {
    let player: AVPlayer
    var pip: PiPHolder?

    func makeNSView(context: Context) -> PlayerNSView {
        let v = PlayerNSView()
        v.playerLayer.player = player
        pip?.attach(v.playerLayer)
        return v
    }

    func updateNSView(_ v: PlayerNSView, context: Context) {
        if v.playerLayer.player !== player { v.playerLayer.player = player }
    }
}
#else
/// AirPlay route picker (the system button); the player allows external playback.
struct AirPlayButton: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let v = AVRoutePickerView()
        v.tintColor = .white
        v.activeTintColor = .white
        v.prioritizesVideoDevices = true
        return v
    }

    func updateUIView(_ uiView: AVRoutePickerView, context: Context) {}
}

/// The video surface. In the background, without Picture in Picture, it lets go of the player so
/// the sound carries on (iOS pauses a player whose video is still on a layer).
final class PlayerUIView: UIView {
    override class var layerClass: AnyClass { AVPlayerLayer.self }
    var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
    weak var player: AVPlayer?
    weak var pip: PiPHolder?
    private var observers: [NSObjectProtocol] = []

    func watchAppState() {
        let nc = NotificationCenter.default
        observers.append(nc.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
            // Picture in Picture may be starting on its own (swiping home): give it a moment.
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) {
                guard let self, UIApplication.shared.applicationState == .background else { return }
                if self.pip?.running != true { self.playerLayer.player = nil }
            }
        })
        observers.append(nc.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
            guard let self, let player = self.player else { return }
            if self.playerLayer.player !== player { self.playerLayer.player = player }
        })
    }

    deinit {
        for o in observers { NotificationCenter.default.removeObserver(o) }
    }
}

struct PlayerLayerView: UIViewRepresentable {
    let player: AVPlayer
    var pip: PiPHolder?

    func makeUIView(context: Context) -> PlayerUIView {
        let v = PlayerUIView()
        v.backgroundColor = .black
        v.player = player
        v.pip = pip
        v.playerLayer.player = player
        v.playerLayer.videoGravity = .resizeAspect
        v.watchAppState()
        pip?.attach(v.playerLayer)
        return v
    }

    func updateUIView(_ uiView: PlayerUIView, context: Context) {
        uiView.player = player
        if uiView.playerLayer.player !== player, UIApplication.shared.applicationState != .background { uiView.playerLayer.player = player }
    }
}
#endif

/// Picture in Picture for the custom player: started from the button, or on its own when the app
/// goes to the background while a video plays.
@MainActor
@Observable
final class PiPHolder: NSObject, AVPictureInPictureControllerDelegate {
    var isPossible = false
    var isActive = false
    @ObservationIgnored private var controller: AVPictureInPictureController?
    @ObservationIgnored private var possible: NSKeyValueObservation?

    func attach(_ layer: AVPlayerLayer) {
        guard AVPictureInPictureController.isPictureInPictureSupported(), controller?.playerLayer !== layer else { return }
        // A new video surface (the next episode, a reopened stream): let go of the controller made for
        // the old one first, or it lingers, still set to start Picture in Picture on its own.
        if controller != nil { detach() }
        guard let c = AVPictureInPictureController(playerLayer: layer) else { return }
        PlaybackDiagnostics.shared.pip("pip-attach")
        c.delegate = self
        #if os(iOS)
        c.canStartPictureInPictureAutomaticallyFromInline = true
        #endif
        possible = c.observe(\.isPictureInPicturePossible, options: [.initial, .new]) { [weak self] c, _ in
            let ok = c.isPictureInPicturePossible
            Task { @MainActor in self?.isPossible = ok }
        }
        controller = c
    }

    func start() {
        controller?.startPictureInPicture()
    }

    /// Nothing is playing (the stream failed, or the player is closing): Picture in Picture must
    /// not start on its own for a player with no picture, so it lets go of the layer.
    func detach() {
        guard let c = controller else { return }
        PlaybackDiagnostics.shared.pip("pip-detach")
        #if os(iOS)
        c.canStartPictureInPictureAutomaticallyFromInline = false
        #endif
        if c.isPictureInPictureActive { c.stopPictureInPicture() }
        c.delegate = nil
        possible = nil
        controller = nil
        isPossible = false
        isActive = false
    }

    /// Picture in Picture is on, or on its way (the delegate's word can arrive a moment late).
    var running: Bool {
        isActive || controller?.isPictureInPictureActive == true
    }

    nonisolated func pictureInPictureControllerWillStartPictureInPicture(_ c: AVPictureInPictureController) {
        Task { @MainActor in self.isActive = true }
    }

    nonisolated func pictureInPictureControllerDidStopPictureInPicture(_ c: AVPictureInPictureController) {
        Task { @MainActor in self.isActive = false }
    }

    nonisolated func pictureInPictureController(_ c: AVPictureInPictureController, failedToStartPictureInPictureWithError error: Error) {
        Task { @MainActor in self.isActive = false }
    }

    nonisolated func pictureInPictureController(_ c: AVPictureInPictureController, restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completion: @escaping (Bool) -> Void) {
        // The player screen stays open under Picture in Picture, so there is nothing to rebuild.
        completion(true)
    }
}

/// Scrub thumbnail cut from the trickplay sheet for `positionMs`.
struct TrickplayPreview: View {
    @Environment(AppModel.self) private var app
    let manifest: TrickplayManifest
    let positionMs: Int
    var chapter: String?
    @State private var sheets: [Int: UIImage] = [:]

    var body: some View {
        let tile = manifest.locate(positionMs: positionMs)
        ZStack {
            Color.black
            if let tile, let img = sheets[tile.sheet], let crop = cropped(img, tile) {
                Image(uiImage: crop).resizable().scaledToFill()
            }
        }
        .frame(width: 160, height: 160 * CGFloat(manifest.tileHeight) / CGFloat(max(1, manifest.tileWidth)))
        .clipShape(RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Color.white.opacity(0.3), lineWidth: 1))
        .overlay(alignment: .bottom) {
            Text([chapter, Format.timecode(ms: positionMs)].compactMap { $0 }.joined(separator: " \u{00B7} "))
                .lineLimit(1)
                .minimumScaleFactor(0.7)
                .bodyText(11, weight: 600, style: .caption2)
                .monospacedDigit()
                .foregroundStyle(.white)
                .padding(.horizontal, 5)
                .background(Color.black.opacity(0.6), in: Capsule())
                .padding(.bottom, 3)
        }
        .task(id: tile?.sheet) { await loadSheet(tile?.sheet) }
        .accessibilityHidden(true)
    }

    private func cropped(_ image: UIImage, _ tile: TrickplayTile) -> UIImage? {
        let rect = CGRect(x: tile.column * manifest.tileWidth, y: tile.row * manifest.tileHeight, width: manifest.tileWidth, height: manifest.tileHeight)
        guard let cg = image.cgImage?.cropping(to: rect) else { return nil }
        return UIImage(cgImage: cg)
    }

    private func loadSheet(_ n: Int?) async {
        guard let n, sheets[n] == nil, let url = app.client?.mediaURL(manifest.sheetPath(n)) else { return }
        if let data = await ImageCache.shared.data(for: url), let img = UIImage(data: data) {
            sheets[n] = img
        }
    }
}

private extension View {
    /// The player's controls sit on a flat dark tint, not glass: glass over moving video makes the
    /// system compositor sample every frame, and on a long, high-bitrate film that work is what
    /// the screen server ran out of memory doing (a respring). Same look, a fraction of the cost.
    func playerChrome<S: Shape>(_ shape: S) -> some View {
        background(Color.black.opacity(0.55), in: shape)
            .overlay(shape.stroke(Color.white.opacity(0.12), lineWidth: 0.5))
    }
}
