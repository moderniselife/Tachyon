import SwiftUI
import AVFoundation
#if canImport(UIKit)
import UIKit
#endif
import AVKit
import Combine
import TachyonKit
import Observation

struct MediaOption: Identifiable, Hashable {
    let id: Int          // index into the AVMediaSelectionGroup
    let name: String
}

/// Owns the AVPlayer and the server play session: resume position, 10 s progress reports,
/// stop on exit, audio/subtitle selection and the next-episode countdown.
@MainActor
@Observable
final class PlaybackController {
    /// AirPlay (and the CarPlay screen as a video route). CarPlay turns it off to play sound only.
    @ObservationIgnored var allowsExternalPlayback = true
    enum Phase: Equatable {
        case loading
        case playing
        case unsupported(String)
        case failed(String)
        /// The title can't be played at all (it's gone from the library): the words from the server, and only Close.
        case unavailable(String)
        /// An admin stopped this stream: their message (or the default words), and Close back to the title page.
        case stopped(String)
        /// The server went away (a restart or an update): playback carries on from here when it's back.
        case restarting(atMs: Int, slow: Bool)
    }

    var phase: Phase = .loading
    /// Nothing has started playing 5 s (then 20 s) after asking: the words from `StartNotice`, shown with the spinner.
    var startNotice: String?
    /// "Step 2 of 3 · Fetching the first part" while the server starts the stream (nil from an older server).
    var startStep: String?
    @ObservationIgnored private var slowTask: Task<Void, Never>?
    var session: PlaySession?
    var title = ""
    var subtitle = ""
    var currentSeconds: Double = 0
    var durationSeconds: Double = 0
    var isPlaying = false
    var isBuffering = false
    var startedInMs: Int?
    var next: EpisodeCard?
    var showNextCard = false
    /// Why the episode that just started isn't the obvious next one; shown for about 5 s.
    var episodeNote: String?
    @ObservationIgnored private var skippedNote: String?
    @ObservationIgnored private var startNotes = StartNotes()
    var countdown: Int?
    /// "Are you still watching?" or a halt (sleep timer, no answer) is on screen over the player.
    var question: PlayerQuestion?
    /// The player's sleep timer (per play: dropped when the player is left).
    var sleepTimer = SleepTimer()
    var audioOptions: [MediaOption] = []
    var subtitleOptions: [MediaOption] = []
    var selectedAudio: Int?
    var selectedSubtitle: Int?
    var modeLabel = ""
    /// A server play queue (playlist, collection) this item belongs to.
    var queue: QueueCursor?
    /// Skip Intro, Skip Credits or Next Episode for the current position.
    var skipAction: SkipAction?
    /// External WebVTT subtitles (drawn by the custom iOS player).
    var externalSubtitles: [SubtitleTrack] = []
    var selectedExternal: Int?
    var currentCue: String?
    /// Moves the external subtitles to match the picture: positive shows them later.
    var subtitleOffsetMs = 0
    /// Playback speed (voices keep their pitch). Kept when the stream restarts.
    var speed: Float = 1
    @ObservationIgnored private var diagnosticsHDR = "?"
    static let speeds: [Float] = [0.5, 0.75, 1, 1.25, 1.5, 2]
    /// The course whose lesson is playing (kept for the next lessons the player moves on to by itself).
    private(set) var courseId: String?
    /// What the speed menu offers: more steps for a course, where people play lectures faster.
    var speedOptions: [Float] { courseId == nil ? Self.speeds : CourseLogic.speeds }

    let player = AVPlayer()
    /// Watch together.
    let party = WatchParty()
    /// The stream is open and its resume position applied (a party can steer it).
    @ObservationIgnored private(set) var partyReady = false
    var partyTitleId: String? { currentTitleId }

    @ObservationIgnored weak var app: AppModel?
    @ObservationIgnored var client: TachyonClient?
    @ObservationIgnored private var cancellables = Set<AnyCancellable>()
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var progressTask: Task<Void, Never>?
    @ObservationIgnored private var countdownTask: Task<Void, Never>?
    @ObservationIgnored private var sleepTask: Task<Void, Never>?
    @ObservationIgnored private var askTask: Task<Void, Never>?
    /// Episodes that started by themselves in a row (Settings > Playback > Ask if I'm still watching).
    @ObservationIgnored private var stillWatching = StillWatching.load()
    @ObservationIgnored private var activity = PlayerActivityGuess()
    @ObservationIgnored private var noteTask: Task<Void, Never>?
    @ObservationIgnored var audioGroup: AVMediaSelectionGroup?
    @ObservationIgnored private var legibleGroup: AVMediaSelectionGroup?
    @ObservationIgnored private var didSeekToStart = false
    @ObservationIgnored private var requestedAt = Date()
    @ObservationIgnored private var finished = false
    /// Counts stop() calls: a start that was asked for before one (the person left the player while
    /// the play request was out) must not begin playing after it.
    @ObservationIgnored private var stopCount = 0
    /// A start that gets no answer never leaves a spinner on screen: see startWatchdog.
    @ObservationIgnored private var startWatchdog: Task<Void, Never>?
    @ObservationIgnored private var cues: [VTTCue] = []
    @ObservationIgnored private var cueTask: Task<Void, Never>?
    @ObservationIgnored var currentTitleId: String?
    @ObservationIgnored private var pendingSubtitleBefore: [Int]?
    @ObservationIgnored private var subtitleSupportLoaded = false
    /// Which versions of this title failed to open, and what to try next (see StreamRecovery).
    @ObservationIgnored private var recovery = StreamRecovery()
    @ObservationIgnored private var pendingCap: StreamCap?
    // Picture quality (see PlayQuality): the level asked for this play, why, and the stalls the server judges.
    @ObservationIgnored private var qualityOverride: String?
    @ObservationIgnored private var qualityWhy: String?
    @ObservationIgnored private var stalls = StallMeter()
    @ObservationIgnored private var lastSeekAt = Date.distantPast
    @ObservationIgnored private var qualityTask: Task<Void, Never>?
    /// The server says playback has been smooth: a sentence offering the way back to the original.
    var raiseOffer: String?
    @ObservationIgnored private var lastFailureMs = 0

    /// "Find subtitles..." is offered only when the server has OpenSubtitles set up (GET /subtitles/status).
    var subtitlesEnabled = false
    /// The profile's preferred subtitle language (GET /preferences).
    var preferredSubtitleLanguage: String?

    // AI dubbing (see PlaybackDubbing.swift)
    /// What this profile may be dubbed into; nil until asked, and when the server has dubbing off.
    var dubOffer: DubLanguages?
    /// The language being heard from the dub right now; nil while it is the original sound.
    var dubLanguage: String?
    var dubMix = "duck"
    /// The language this profile has saved (the dub that plays by itself).
    var dubDefault: String?
    var dubStatus: DubStatus?
    var dubWasReady = false
    /// Something the dub picker could not do, in plain words.
    var dubProblem: String?
    @ObservationIgnored var dubPoll: Task<Void, Never>?
    @ObservationIgnored var dubSupportLoaded = false
    @ObservationIgnored var dubAutoDone = false
    @ObservationIgnored var dubExpecting = false
    @ObservationIgnored var dubRunning: (session: String, language: String, mix: String)?
    @ObservationIgnored var dubSelectionObserver: NSObjectProtocol?

    /// All versions of the title when it has more than one.
    var versions: [Version] { session?.versions ?? [] }
    var currentFileId: String? { session?.fileId ?? VersionPicker.defaultVersion(versions)?.fileId }

    var hasNext: Bool { next != nil || (queue?.hasNext ?? false) }
    var trickplay: TrickplayManifest? { session?.trickplay }
    var chapters: [Chapter] { session?.chapters ?? [] }

    // MARK: Start

    /// `fileId` plays one specific version; `startMs` resumes there (switching version mid-playback).
    func start(titleId: String, app: AppModel, queue: QueueCursor? = nil, fileId: String? = nil, startMs: Int? = nil) async {
        self.app = app
        applyCourseContext(app.playing)
        PlaybackDiagnostics.shared.event("player-start")
        if currentTitleId != titleId { stallReloads = 0; recovery.reset(); qualityOverride = nil; qualityWhy = nil }
        currentTitleId = titleId
        guard let client = app.client else { return }
        self.client = client
        partyReady = false
        party.attach(self, client: client)
        loadSubtitleSupport(client: client)
        loadDubSupport(client: client)
        resetForNewItem()
        self.queue = queue
        requestedAt = Date()
        configureAudioSession()
        let stopsBefore = stopCount
        armStartWatchdog(for: titleId)
        armSlowNotice(for: titleId)
        do {
            // Always send the Apple capability profile: AVPlayer cannot open MKV, so the server must
            // answer with an HLS remux (hlsUrl) for those files.
            // Quality: a pick in the player (or the level the server advised) overrides Settings > Streaming quality;
            // otherwise Auto: the original, with the Settings cap, and the server may advise a step down.
            let askedQuality = qualityOverride ?? PlayerQuality.saved ?? "auto"
            let cap = pendingCap ?? (askedQuality == "auto" ? StreamQuality.currentCap() : .none)
            pendingCap = nil
            let s = try await client.play(id: titleId, profile: .apple(cap: cap), fileId: fileId, startMs: startMs, quality: askedQuality, qualityReason: qualityWhy)
            if Task.isCancelled || stopsBefore != stopCount {
                try? await client.stop(sessionId: s.id, positionMs: 0)
                return
            }
            begin(session: s, client: client)
        } catch {
            // left the player meanwhile: nothing to show
            if stopsBefore != stopCount { return }
            if Task.isCancelled {
                // Cancelled without leaving (it used to happen on the next episode: the countdown's own
                // task was cancelled by the stop() before it): don't sit on the spinner.
                phase = .failed("Couldn't start. Try again.")
                return
            }
            // nothing answering: the server is restarting, so wait for it instead of failing
            let state = await client.serverState()
            if state != .up {
                serverGone(atMs: startMs ?? positionMs, slow: state == .slow)
                return
            }
            app.handle(error)
            slowTask?.cancel()
            startNotice = nil
            if let e = error as? ApiError {
                switch e.playbackKind {
                case .titleMissing(let text), .channelUnavailable(let text): phase = .unavailable(text); return
                case .streamStopped(let text): phase = .stopped(text); return
                case .other: break
                }
            }
            phase = .failed(error.localizedDescription)
        }
    }

    /// While nothing is playing yet: after 5 s and again after 20 s say it can take a while (the spinner stays,
    /// and it keeps trying). The words and timing are `StartNotice`'s.
    private func armSlowNotice(for titleId: String) {
        slowTask?.cancel()
        startNotice = nil
        startStep = nil
        let began = Date()
        slowTask = Task { [weak self] in
            var lastStage = Date.distantPast
            var stageDone = false   // ready, or an older server with no such route
            while !Task.isCancelled {
                guard let self, self.currentTitleId == titleId else { return }
                switch self.phase {
                case .loading, .playing where self.player.timeControlStatus == .waitingToPlayAtSpecifiedRate:
                    // loading, or the stream is open but no picture has arrived yet
                    let heavy = self.session.map { StartNotice.isHeavy(session: $0) } ?? false
                    self.startNotice = StartNotice.message(elapsed: Date().timeIntervalSince(began), heavy: heavy, resumed: self.resumed)
                    if !stageDone, let id = self.session?.id, let client = self.client, Date().timeIntervalSince(lastStage) >= 1.5 {
                        lastStage = Date()
                        if let st = try? await client.startStage(sessionId: id), let line = st.line {
                            if self.currentTitleId == titleId { self.startStep = line }
                            stageDone = st.ready
                        } else {
                            stageDone = true
                        }
                    }
                default:
                    self.startNotice = nil
                    self.startStep = nil
                    return
                }
                try? await Task.sleep(nanoseconds: 500_000_000)
            }
        }
    }

    // MARK: A start that never answers

    /// 30 seconds with no answer from the play request (nothing arrived, nothing failed): say so, with
    /// Try again and Close, instead of an endless spinner. If the answer comes later it still plays.
    private func armStartWatchdog(for titleId: String) {
        startWatchdog?.cancel()
        startWatchdog = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 30_000_000_000)
            guard !Task.isCancelled, let self, self.currentTitleId == titleId, case .loading = self.phase else { return }
            self.phase = .failed("Tachyon didn't answer in time. Check your connection and try again.")
        }
    }

    /// Try again after a failure: the episode that is current now (the next one after an autoplay),
    /// not the one the player was first opened on.
    func retry(app: AppModel, fallbackTitleId: String, queue: QueueCursor?, fileId: String?) async {
        if let id = currentTitleId {
            // after a failed stream: a lighter version, from where it stopped; never the same one again
            if recovery.failures > 0 {
                let p = recovery.plan(versions: versions, failedFileId: currentFileId, userCap: StreamQuality.currentCap())
                pendingCap = p.cap
                await start(titleId: id, app: app, queue: self.queue ?? queue, fileId: p.fileId, startMs: lastFailureMs > 0 ? lastFailureMs : nil)
            } else {
                await start(titleId: id, app: app, queue: self.queue ?? queue, fileId: nil)
            }
        }
        else { await start(titleId: fallbackTitleId, app: app, queue: queue, fileId: fileId) }
    }

    // MARK: Server restarts

    @ObservationIgnored private var waitTask: Task<Void, Never>?
    @ObservationIgnored private var stallTask: Task<Void, Never>?
    @ObservationIgnored private var resumeTask: Task<Void, Never>?
    @ObservationIgnored private var lastControlStatus: AVPlayer.TimeControlStatus = .paused
    /// After a restart the new session starts at the same place: `StartNotice` says so instead of "Still starting".
    @ObservationIgnored private var resumed = false
    @ObservationIgnored private var resumeTries = 0
    @ObservationIgnored private var reopenTask: Task<Void, Never>?
    /// A restart warning was shown during this play: silence from the player then means the session is gone.
    @ObservationIgnored private var warnedOfRestart = false
    @ObservationIgnored private var warnTask: Task<Void, Never>?
    @ObservationIgnored private var streamURL: URL?

    /// The session is gone (the server said `session_ended`, or nothing came for 10 s after a restart warning):
    /// open a new one at the same place, backing off, and give up after a few tries.
    private func resumeSession(endedByServer: Bool, silent: Double) {
        guard reopenTask == nil else { return }
        switch ResumeAfterRestart.decide(endedByServer: endedByServer, warned: warnedOfRestart, silent: silent, tries: resumeTries, positionMs: positionMs) {
        case .wait: return
        case .giveUp:
            phase = .failed(ResumeAfterRestart.giveUp)
        case .restart(let atMs, let delay):
            resumeTries += 1
            resumed = true
            reopenTask = Task { [weak self] in
                try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000))
                guard let self, !Task.isCancelled else { return }
                self.reopenTask = nil
                guard let app = self.app, let id = self.currentTitleId else { return }
                await self.start(titleId: id, app: app, queue: self.queue, fileId: self.currentFileId, startMs: atMs)
            }
        }
    }

    /// While playing: ask now and then whether a restart is coming, and remember that it was.
    private func watchForRestartWarning(client: TachyonClient) {
        warnTask?.cancel()
        warnTask = Task { [weak self] in
            while !Task.isCancelled {
                if let n = await client.serverNotice(), n.restartAt != nil { self?.warnedOfRestart = true }
                try? await Task.sleep(nanoseconds: 15_000_000_000)
            }
        }
    }
    /// Times this play was reopened after the stream stopped coming (see the stall watch).
    @ObservationIgnored private var stallReloads = 0

    /// Hold here and check every few seconds; when the server answers, start a new session at `atMs`
    /// (the old one went with the server).
    private func serverGone(atMs: Int, slow: Bool = false) {
        if case .restarting = phase { phase = .restarting(atMs: atMs, slow: slow); return }
        player.pause()
        phase = .restarting(atMs: atMs, slow: slow)
        waitTask?.cancel()
        waitTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 3_000_000_000)
                guard let self, let client = self.client, let app = self.app, let id = self.currentTitleId else { return }
                let now = await client.serverState()
                if now != .up {
                    if case .restarting = self.phase { self.phase = .restarting(atMs: atMs, slow: now == .slow) }
                    continue
                }
                let file = self.currentFileId
                self.resumed = true
                await self.start(titleId: id, app: app, queue: self.queue, fileId: file, startMs: atMs)
                return
            }
        }
    }

    /// The stream failed: a restart if the server isn't answering, otherwise a real failure.
    private func failedOrRestarting(_ reason: String, atMs: Int, streamURL url: URL? = nil) {
        guard let client else { phase = .failed(reason); return }
        let failedFile = currentFileId
        Task {
            let state = await client.serverState()
            guard state == .up else { serverGone(atMs: atMs, slow: state == .slow); return }
            // the server is there but this stream's session died with the last run: a new one, same place
            if let url, await client.sessionEnded(forStream: url) { resumeSession(endedByServer: true, silent: 0); return }
            lastFailureMs = atMs
            recovery.recordFailure(fileId: failedFile)
            // once on its own, with a lighter version and the same position, before showing the failure
            guard recovery.canRetryAutomatically, let app, let id = currentTitleId else { phase = .failed(reason); return }
            let p = recovery.plan(versions: versions, failedFileId: failedFile, userCap: StreamQuality.currentCap())
            pendingCap = p.cap
            await start(titleId: id, app: app, queue: queue, fileId: p.fileId, startMs: atMs > 0 ? atMs : nil)
        }
    }

    private func configureAudioSession() {
        PlatformAudio.activate(movie: true)
    }

    private func resetForNewItem() {
        phase = .loading
        slowTask?.cancel()
        startNotice = nil
        startStep = nil
        session = nil
        currentSeconds = 0
        durationSeconds = 0
        isPlaying = false
        startedInMs = nil
        next = nil
        showNextCard = false
        episodeNote = nil
        noteTask?.cancel()
        countdown = nil
        question = nil
        activity.reset()
        skipAction = nil
        audioOptions = []
        subtitleOptions = []
        selectedAudio = nil
        selectedSubtitle = nil
        externalSubtitles = []
        selectedExternal = nil
        resetDub()
        subtitleOffsetMs = 0
        currentCue = nil
        cues = []
        cueTask?.cancel()
        didSeekToStart = false
        finished = false
        teardownPlayback()
    }

    private func begin(session s: PlaySession, client: TachyonClient) {
        session = s
        if let note = startNotes.text(episode: skippedNote, conversion: s.note) { showEpisodeNote(note) }
        skippedNote = nil
        PlaybackDiagnostics.shared.episodeBegan()
        watchForRestartWarning(client: client)
        stalls = StallMeter()
        raiseOffer = nil
        watchQuality()
        PlaybackDiagnostics.shared.startSampling(owner: self) { [weak self] in self?.diagnosticsSnapshot() }
        next = queue == nil ? s.next : nil
        externalSubtitles = (s.subtitles ?? []).filter { ($0.url ?? "").isEmpty == false }
        // A subtitle was just downloaded: select the track it added.
        if let before = pendingSubtitleBefore {
            pendingSubtitleBefore = nil
            if let t = SubtitleLogic.pickDownloaded(before: before, after: s.subtitles ?? []),
               let i = externalSubtitles.firstIndex(where: { $0.index == t.index }) {
                selectExternalSubtitle(i)
            }
        } else if selectedExternal == nil, let i = externalSubtitles.firstIndex(where: { $0.default == true }) {
            // the server marks the one to show (the profile's "always show subtitles" language)
            selectExternalSubtitle(i)
        }
        // Loud titles are turned down (never up); AirPlay is allowed.
        player.volume = LoudnessLogic.factor(s.loudness, enabled: app?.evenOutVolume ?? true)
        player.allowsExternalPlayback = allowsExternalPlayback
        durationSeconds = Double(s.durationMs ?? 0) / 1000
        if let e = s.title.episode {
            title = e.showTitle
            subtitle = [e.code, e.title].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
        } else {
            title = s.title.title
            subtitle = ""
        }
        switch PlaybackPlanner.plan(session: s, client: client) {
        case .unsupported(let message):
            phase = .unsupported(message)
            let id = s.id
            Task { try? await client.stop(sessionId: id, positionMs: s.startMs) }
            session = nil
        case .play(let url, let isHLS):
            modeLabel = isHLS ? ((s.method ?? "").isEmpty ? "HLS" : (s.method ?? "").capitalized + " (HLS)") : "Direct play"
            attach(url: url)
            // Ask to play now: the player shows its loading spinner (not a play button) and starts
            // by itself once ready. An HLS stream already begins at the resume point (the playlist
            // says where); a plain file resuming part-way waits for the seek instead.
            if isHLS || s.startMs <= 5_000 { player.play() }
            phase = .playing
            startProgressReports()
            installNowPlaying(art: s.title.art, client: client)
        }
    }

    /// After play is pressed on a paused player, checks every second that the picture moves. Not moving after 5 s:
    /// ask the player to play right now; after 12 s: open the stream again from here (a new session, like the
    /// stall watch below, at most twice a play).
    private func watchResume() {
        resumeTask?.cancel()
        let from = player.currentTime().seconds
        resumeTask = Task { [weak self] in
            var nudged = false
            var elapsed = 0.0
            while elapsed < 40 {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                elapsed += 1
                guard let self, !Task.isCancelled, self.player.timeControlStatus != .paused else { return }
                let now = self.player.currentTime().seconds
                let moved = self.player.timeControlStatus == .playing && abs(now - from) > 0.4
                switch ResumeWatch.next(elapsed: elapsed, moved: moved, nudged: nudged) {
                case .wait: if moved { return }
                case .nudge:
                    nudged = true
                    self.player.playImmediately(atRate: self.speed)
                case .reopen:
                    guard self.stallReloads < 2, let app = self.app, let id = self.currentTitleId else { return }
                    self.stallReloads += 1
                    await self.start(titleId: id, app: app, queue: self.queue, fileId: self.currentFileId, startMs: Int(now * 1000))
                    return
                }
            }
        }
    }

    /// A lesson starts at its course's saved speed once per course; a title outside a course goes back to normal speed.
    private func applyCourseContext(_ target: PlayTarget?) {
        let course = target?.courseId
        if course != courseId {
            speed = course == nil ? 1 : CourseLogic.startSpeed(target?.courseSpeed)
            player.defaultRate = speed
        }
        courseId = course
    }

    func setSpeed(_ r: Float) {
        speed = r
        if let course = courseId, let client {
            // remembered for the course: the next lesson, and the next visit, start at it
            Task { try? await r == 1 ? client.resetCourseSpeed(id: course) : client.setCourseSpeed(id: course, speed: Double(r)) }
        }
        player.defaultRate = r
        if player.timeControlStatus != .paused { player.rate = r }
    }

    private func attach(url: URL) {
        streamURL = url
        let item = AVPlayerItem(url: url)
        item.audioTimePitchAlgorithm = .spectral
        player.defaultRate = speed
        #if os(tvOS)
        item.navigationMarkerGroups = ChapterMarkers.groups(session?.chapters ?? [], durationMs: session?.durationMs)
        #endif
        player.replaceCurrentItem(with: item)

        item.publisher(for: \.status)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] status in
                Task { @MainActor in self?.itemStatusChanged(status) }
            }
            .store(in: &cancellables)

        player.publisher(for: \.timeControlStatus)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] status in
                Task { @MainActor in
                    guard let self else { return }
                    self.isPlaying = status == .playing
                    self.isBuffering = status == .waitingToPlayAtSpecifiedRate
                    // play pressed after a pause: make sure it starts (see ResumeWatch)
                    if status == .paused { self.resumeTask?.cancel() }
                    else if self.lastControlStatus == .paused, self.currentSeconds > 0 { self.watchResume() }
                    self.lastControlStatus = status
                    self.trackStall(status)
                    // stuck loading mid-play for a while: if the server has gone, that's why
                    self.stallTask?.cancel()
                    if self.isBuffering, self.currentSeconds > 0 {
                        self.stallTask = Task { [weak self] in
                            try? await Task.sleep(nanoseconds: 10_000_000_000)
                            guard let self, !Task.isCancelled, self.isBuffering, let client = self.client else { return }
                            await self.reportQuality()
                            // slow: a busy server, the picture is only waiting and carries on by itself
                            let state = await client.serverState()
                            if state == .slow { return }
                            if state == .down { self.serverGone(atMs: self.positionMs); return }
                            // the session died with the server's restart: the stream's address says so, or a restart was announced
                            if let url = self.streamURL, await client.sessionEnded(forStream: url) {
                                self.resumeSession(endedByServer: true, silent: 0)
                                return
                            }
                            if self.warnedOfRestart { self.resumeSession(endedByServer: false, silent: ResumeAfterRestart.silence); return }
                            // the server is fine but the stream has stopped coming: after 25 s in all,
                            // open it again from here (a fresh session), at most twice a play
                            try? await Task.sleep(nanoseconds: 15_000_000_000)
                            guard !Task.isCancelled, self.isBuffering, self.stallReloads < 2,
                                  let app = self.app, let id = self.currentTitleId else { return }
                            self.stallReloads += 1
                            let at = self.positionMs
                            await self.start(titleId: id, app: app, queue: self.queue, fileId: self.currentFileId, startMs: at)
                        }
                    }
                    self.refreshNowPlaying()
                    if status == .playing { self.resumed = false; self.resumeTries = 0 }
                    if status == .playing, self.startedInMs == nil {
                        self.startedInMs = Int(Date().timeIntervalSince(self.requestedAt) * 1000)
                    }
                }
            }
            .store(in: &cancellables)

        // watch together: the viewer's play / pause / seek, from any control
        player.publisher(for: \.rate)
            .removeDuplicates()
            .receive(on: DispatchQueue.main)
            .sink { [weak self] rate in
                Task { @MainActor in
                    guard let self else { return }
                    self.party.localRate(rate)
                    // a pause or play with the remote (the player draws its own controls on Apple TV)
                    if self.currentSeconds > 3, self.activity.observe(seconds: self.currentSeconds, playing: rate > 0) { self.stillWatching.interact() }
                }
            }
            .store(in: &cancellables)
        NotificationCenter.default.publisher(for: AVPlayerItem.timeJumpedNotification, object: item)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in
                Task { @MainActor in self?.party.localSeek() }
            }
            .store(in: &cancellables)

        NotificationCenter.default.publisher(for: .AVPlayerItemDidPlayToEndTime, object: item)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in
                Task { @MainActor in self?.itemEnded() }
            }
            .store(in: &cancellables)

        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.5, preferredTimescale: 600), queue: .main) { [weak self] time in
            let seconds = time.seconds
            Task { @MainActor in self?.timeUpdated(seconds) }
        }
    }

    private func itemStatusChanged(_ status: AVPlayerItem.Status) {
        guard let item = player.currentItem else { return }
        switch status {
        case .readyToPlay:
            let d = item.duration.seconds
            if d.isFinite, d > 0 { durationSeconds = d }
            Task { await loadMediaOptions(item: item) }
            Task { await seekToStartAndPlay() }
        case .failed:
            let ns = item.error as NSError?
            let reason = PlaybackErrorText.streamFailed(domain: ns?.domain, code: ns?.code)
            let at = positionMs
            let failedURL = streamURL
            // let go of the failed stream: nothing for the lock screen, PiP or AirPlay to hold on to
            player.pause()
            player.replaceCurrentItem(with: nil)
            #if os(iOS)
            if nowPlayingInstalled {
                NowPlayingCenter.clear()
                nowPlayingInstalled = false
            }
            #endif
            failedOrRestarting(reason, atMs: at, streamURL: failedURL)
        default:
            break
        }
    }

    private func seekToStartAndPlay() async {
        guard !didSeekToStart else { return }
        didSeekToStart = true
        if let start = session?.startMs, start > 5_000 {
            let target = CMTime(seconds: Double(start) / 1000, preferredTimescale: 600)
            _ = await player.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero)
        }
        player.play()
        partyReady = true
    }

    /// The watch party moved on to another title (the next episode): open it here too.
    func followParty(to titleId: String) {
        guard let app else { return }
        Task { await start(titleId: titleId, app: app) }
    }

    private func timeUpdated(_ seconds: Double) {
        guard seconds.isFinite else { return }
        currentSeconds = seconds
        if seconds > 3, activity.observe(seconds: seconds, playing: player.rate > 0) { stillWatching.interact() }
        if abs(seconds - nowPlayingAt) >= 10 { refreshNowPlaying() }
        if let item = player.currentItem {
            let d = item.duration.seconds
            if d.isFinite, d > 0, d != durationSeconds { durationSeconds = d }
        }
        if next != nil, durationSeconds > 0 {
            let show = durationSeconds - seconds <= 30
            if show != showNextCard { showNextCard = show }
        }
        let ms = Int(seconds * 1000)
        let duration = durationSeconds > 0 ? Int(durationSeconds * 1000) : session?.durationMs
        let action = SkipLogic.action(markers: session?.markers, positionMs: ms, durationMs: duration, hasNext: hasNext)
        if action != skipAction { skipAction = action }
        if !cues.isEmpty {
            let text = WebVTT.cue(at: ms - subtitleOffsetMs, in: cues)?.text
            if text != currentCue { currentCue = text }
        }
    }

    // MARK: Skip buttons

    /// Button text: "Next: S02 E05" when the next episode is known.
    var skipLabel: String {
        guard let a = skipAction else { return "" }
        if a == .nextEpisode, courseId != nil { return "Next lesson" }
        if a == .nextEpisode, let n = next { return "Next: \(n.code)" }
        return a.label
    }

    func performSkip() {
        guard let a = skipAction else { return }
        switch a {
        case .skipIntro(let toMs):
            seek(toSeconds: Double(toMs) / 1000)
        case .skipCredits(let toMs):
            if let toMs { seek(toSeconds: Double(toMs) / 1000 - 0.5) } else if durationSeconds > 1 { seek(toSeconds: durationSeconds - 0.5) }
        case .nextEpisode:
            Task { await playNext() }
        }
        skipAction = nil
    }

    // MARK: External subtitles

    /// Shows the subtitles `by` ms later (negative: earlier), within ±60 s; 0 resets.
    func nudgeSubtitles(by ms: Int) {
        subtitleOffsetMs = ms == 0 ? 0 : max(-60_000, min(60_000, subtitleOffsetMs + ms))
        let ms = Int(player.currentTime().seconds * 1000)
        if !cues.isEmpty, ms >= 0 { currentCue = WebVTT.cue(at: ms - subtitleOffsetMs, in: cues)?.text }
    }

    /// `nil` turns external subtitles off.
    func selectExternalSubtitle(_ index: Int?) {
        cueTask?.cancel()
        selectedExternal = index
        currentCue = nil
        cues = []
        guard let index, externalSubtitles.indices.contains(index) else { return }
        // Only one subtitle source at a time.
        if selectedSubtitle != nil { selectSubtitle(nil) }
        guard let client, let url = client.mediaURL(externalSubtitles[index].url) else { return }
        cueTask = Task { [weak self] in
            do {
                let (data, _) = try await URLSession.shared.data(from: url)
                if Task.isCancelled { return }
                let text = String(decoding: data, as: UTF8.self)
                let parsed = WebVTT.parse(text)
                await MainActor.run { self?.cues = parsed }
            } catch {
                await MainActor.run { self?.selectedExternal = nil }
            }
        }
    }

    // MARK: Audio and subtitles

    /// What the diagnostics file notes about the stream every 15 s (no titles).
    func diagnosticsSnapshot() -> PlaybackSnapshot {
        let item = player.currentItem
        let size = item?.presentationSize
        let indicated = item?.accessLog()?.events.last?.indicatedBitrate ?? 0
        return PlaybackSnapshot(
            width: size.map { Int($0.width) }, height: size.map { Int($0.height) },
            codec: session?.video?.codec, hdr: diagnosticsHDR, mode: modeLabel,
            bitrateKbps: indicated > 0 ? Int(indicated / 1000) : session?.video?.bitrateKbps,
            subtitlesOn: selectedSubtitle != nil || selectedExternal != nil,
            playing: isPlaying
        )
    }

    private func loadMediaOptions(item: AVPlayerItem) async {
        let asset = item.asset
        if let tracks = try? await asset.load(.tracks) {
            let video = tracks.filter { $0.mediaType == .video }
            diagnosticsHDR = video.isEmpty ? "?" : (video.contains { $0.hasMediaCharacteristic(.containsHDRVideo) } ? "yes" : "no")
        }
        let audio = try? await asset.loadMediaSelectionGroup(for: .audible)
        let legible = try? await asset.loadMediaSelectionGroup(for: .legible)
        audioGroup = audio
        legibleGroup = legible
        if let g = audioGroup {
            audioOptions = g.options.enumerated().map { MediaOption(id: $0.offset, name: $0.element.displayName) }
            selectedAudio = selectedIndex(in: g, item: item)
        }
        if let g = legibleGroup {
            subtitleOptions = g.options.enumerated().map { MediaOption(id: $0.offset, name: $0.element.displayName) }
            selectedSubtitle = selectedIndex(in: g, item: item)
        }
        dubMediaOptionsLoaded(item: item)
    }

    func selectedIndex(in group: AVMediaSelectionGroup, item: AVPlayerItem) -> Int? {
        guard let selected = item.currentMediaSelection.selectedMediaOption(in: group) else { return nil }
        return group.options.firstIndex { $0 === selected }
    }

    func selectAudio(_ id: Int) {
        guard let g = audioGroup, let item = player.currentItem, g.options.indices.contains(id) else { return }
        item.select(g.options[id], in: g)
        selectedAudio = id
    }

    /// `nil` turns subtitles off.
    func selectSubtitle(_ id: Int?) {
        guard let g = legibleGroup, let item = player.currentItem else { return }
        if let id, g.options.indices.contains(id) {
            item.select(g.options[id], in: g)
        } else {
            item.select(nil, in: g)
        }
        selectedSubtitle = id
        if id != nil, selectedExternal != nil { selectExternalSubtitle(nil) }
    }

    // MARK: OpenSubtitles

    private func loadSubtitleSupport(client: TachyonClient) {
        guard !subtitleSupportLoaded else { return }
        subtitleSupportLoaded = true
        Task { [weak self] in
            let enabled = (try? await client.subtitlesEnabled()) ?? false
            let preferred = try? await client.preferredSubtitleLanguage()
            await MainActor.run {
                self?.subtitlesEnabled = enabled
                self?.preferredSubtitleLanguage = preferred
            }
        }
    }

    /// Profile preference, else the device language, else English.
    func defaultSubtitleLanguage() -> String {
        SubtitleLogic.defaultLanguage(preferred: preferredSubtitleLanguage, device: Locale.preferredLanguages.first)
    }

    func searchSubtitles(language: String) async throws -> [SubtitleHit] {
        guard let client, let id = currentTitleId else { return [] }
        return try await client.searchSubtitles(titleId: id, language: language)
    }

    /// Downloads `hit` for the file being played, restarts the play session at the current position and
    /// selects the new track. Returns an error message, or nil on success.
    func downloadSubtitle(_ hit: SubtitleHit) async -> String? {
        guard let client, let app, let id = currentTitleId, let s = session else { return "Playback is not ready." }
        let before = (s.subtitles ?? []).compactMap { $0.index }
        do {
            try await client.downloadSubtitle(titleId: id, osFileId: hit.osFileId, language: hit.language, fileId: s.fileId)
        } catch {
            return SubtitleLogic.errorMessage(error)
        }
        let pos = positionMs
        let q = queue
        let fileId = s.fileId
        stop()
        pendingSubtitleBefore = before
        await start(titleId: id, app: app, queue: q, fileId: fileId, startMs: pos)
        return nil
    }

    // MARK: Picture quality

    /// The quality line shown over the picture while the server has lowered it (or says it can go back up).
    var qualityLine: String? {
        guard let q = session?.quality, q.automatic else { return nil }
        return raiseOffer ?? q.message ?? "Playing in lower quality to keep it smooth."
    }

    /// A freeze that lasts is a stall; a seek's wait or a pause is not.
    private func trackStall(_ status: AVPlayer.TimeControlStatus) {
        let now = Date().timeIntervalSinceReferenceDate
        switch status {
        case .waitingToPlayAtSpecifiedRate:
            if currentSeconds > 0, Date().timeIntervalSince(lastSeekAt) > 3 { stalls.begin(at: now) } else { stalls.cancel() }
        case .playing:
            if stalls.end(at: now) { Task { await reportQuality() } }
        default:
            stalls.cancel()
        }
    }

    /// While playing, every 15 s: a line too slow for the original is noticed before the picture freezes.
    private func watchQuality() {
        qualityTask?.cancel()
        qualityTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 15_000_000_000)
                guard let self, !Task.isCancelled else { return }
                if self.player.timeControlStatus != .paused { await self.reportQuality() }
            }
        }
    }

    /// Tells the server how the stream is going (stalls, AVPlayer's own line estimate, the buffer) and follows its advice.
    func reportQuality() async {
        guard let client, let s = session, PlayerQuality.advisable(s.quality) else { return }
        let item = player.currentItem
        let observed = item?.accessLog()?.events.last?.observedBitrate ?? 0
        let t = player.currentTime().seconds
        var ahead: Int?
        if let item, t.isFinite {
            ahead = 0
            for r in item.loadedTimeRanges.map(\.timeRangeValue) where r.start.seconds <= t + 0.25 && r.end.seconds >= t {
                ahead = max(0, Int((r.end.seconds - t) * 1000))
            }
        }
        let totals = stalls.totals(at: Date().timeIntervalSinceReferenceDate)
        guard let a = try? await client.sessionQuality(
            sessionId: s.id, stalls: totals.stalls, bufferingMs: totals.bufferingMs,
            bandwidthKbps: observed > 0 ? Int(observed / 1000) : nil, bufferAheadMs: ahead
        ), session?.id == s.id else { return }
        switch a.action {
        case "lower":
            if let level = a.level { await restartAtQuality(level, why: a.cause ?? "connection") }
        case "raise":
            raiseOffer = a.message ?? "Playback has been smooth. You can go back to the original quality."
        default:
            if a.cause == "storage", let m = a.message { showEpisodeNote(m) }
        }
    }

    private func restartAtQuality(_ level: String, why: String?) async {
        guard let app, let id = currentTitleId else { return }
        qualityOverride = level
        qualityWhy = why
        let pos = positionMs
        let q = queue
        let file = currentFileId
        stop()
        // its own task: the report that asked for this restart runs in a task that stop() cancels
        await Task { @MainActor in await self.start(titleId: id, app: app, queue: q, fileId: file, startMs: pos) }.value
    }

    /// A pick in the player's Quality menu: remembered on this device, and the stream restarts here.
    func chooseQuality(_ id: String) async {
        guard id != PlayerQuality.chosen(session?.quality) || session?.quality?.automatic == true else { return }
        PlayerQuality.save(id)
        await restartAtQuality(id == "auto" ? (PlayerQuality.saved ?? "auto") : id, why: nil)
    }

    /// The one-press way back after the server lowered the quality (not remembered: only for this play).
    func backToOriginal() async { await restartAtQuality("original", why: nil) }

    // MARK: Version

    /// Another version of the same title: a new play session that resumes at the current position.
    func switchVersion(_ fileId: String) async {
        guard let app, let id = currentTitleId, fileId != currentFileId else { return }
        let pos = positionMs
        let q = queue
        stop()
        await start(titleId: id, app: app, queue: q, fileId: fileId, startMs: pos)
    }

    // MARK: Transport

    func togglePlay() {
        userInteracted()
        if player.timeControlStatus == .paused { player.play() } else { player.pause() }
    }

    func seek(toSeconds s: Double) {
        lastSeekAt = Date()
        stalls.cancel()
        let t = CMTime(seconds: max(0, s), preferredTimescale: 600)
        currentSeconds = max(0, s)
        player.seek(to: t, toleranceBefore: .zero, toleranceAfter: .zero)
    }

    func skip(by seconds: Double) {
        userInteracted()
        let target = currentSeconds + seconds
        seek(toSeconds: durationSeconds > 0 ? min(target, durationSeconds - 1) : target)
    }

    // MARK: Progress reports and stop

    var positionMs: Int { Int(currentSeconds * 1000) }

    private func startProgressReports() {
        progressTask?.cancel()
        progressTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
                if Task.isCancelled { return }
                await self?.reportProgress()
            }
        }
    }

    private func reportProgress() async {
        guard let client, let id = session?.id, phase == .playing else { return }
        do {
            try await client.progress(sessionId: id, positionMs: positionMs, paused: !isPlaying)
        } catch let e as ApiError where e.isStreamStopped {
            // An admin ended this stream: show their message and let go (the session is already over on the server).
            if case .streamStopped(let text) = e.playbackKind { streamWasStopped(text) }
        } catch {}
    }

    private func streamWasStopped(_ text: String) {
        guard session != nil else { return }
        session = nil
        stopCount += 1
        startWatchdog?.cancel()
        waitTask?.cancel()
        stallTask?.cancel()
        resumeTask?.cancel()
        reopenTask?.cancel(); reopenTask = nil
        teardownPlayback()
        slowTask?.cancel()
        startNotice = nil
        PlaybackDiagnostics.shared.stopSampling(owner: self)
        #if os(iOS)
        if nowPlayingInstalled {
            NowPlayingCenter.clear()
            nowPlayingInstalled = false
        }
        #endif
        phase = .stopped(text)
    }

    private func teardownPlayback() {
        cancelDubWork()
        progressTask?.cancel()
        progressTask = nil
        cueTask?.cancel()
        countdownTask?.cancel()
        countdownTask = nil
        cancellables.removeAll()
        if let timeObserver {
            player.removeTimeObserver(timeObserver)
            self.timeObserver = nil
        }
        player.pause()
        player.replaceCurrentItem(with: nil)
    }

    /// Reports the final position and releases the player. Safe to call more than once.
    /// Leaving the player leaves the watch party.
    func stop() {
        stopCount += 1
        askTask?.cancel()
        startWatchdog?.cancel()
        startWatchdog = nil
        party.leave()
        waitTask?.cancel()
        stallTask?.cancel()
        resumeTask?.cancel()
        reopenTask?.cancel(); reopenTask = nil
        warnTask?.cancel(); warnTask = nil
        qualityTask?.cancel(); qualityTask = nil
        warnedOfRestart = false; resumed = false; resumeTries = 0
        if let client, let s = session {
            let pos = finished ? (s.durationMs ?? positionMs) : positionMs
            let id = s.id
            session = nil
            // Home's Continue watching and the title pages read again once the server has the place
            // (asking before it has it brought back the old one).
            Task { [weak app] in
                _ = await Task.detached { try? await client.stop(sessionId: id, positionMs: pos) }.value
                app?.refreshToken += 1
            }
        }
        teardownPlayback()
        PlaybackDiagnostics.shared.stopSampling(owner: self)
        #if os(iOS)
        if nowPlayingInstalled {
            NowPlayingCenter.clear()
            nowPlayingInstalled = false
        }
        #endif
        PlatformAudio.deactivate()
    }

    // MARK: Lock screen and Control Centre (iPhone and iPad; tvOS's own player does this)

    @ObservationIgnored private var nowPlayingInstalled = false
    @ObservationIgnored private var nowPlayingArt: UIImage?
    @ObservationIgnored private var nowPlayingAt: Double = -100

    private func installNowPlaying(art: Art, client: TachyonClient) {
        #if os(iOS)
        NowPlayingCenter.install(RemoteHandlers(
            play: { [weak self] in self?.player.play() },
            pause: { [weak self] in self?.player.pause() },
            toggle: { [weak self] in self?.togglePlay() },
            seek: { [weak self] t in self?.seek(toSeconds: t) },
            skipForward: { [weak self] in self?.skip(by: 30) },
            skipBackward: { [weak self] in self?.skip(by: -15) }
        ))
        nowPlayingInstalled = true
        nowPlayingArt = nil
        refreshNowPlaying()
        let raw = art.thumb ?? art.backdrop ?? art.poster
        Task { [weak self] in
            let img = await NowPlayingCenter.loadArtwork(client: client, raw: raw)
            guard let self, self.nowPlayingInstalled else { return }
            self.nowPlayingArt = img
            self.refreshNowPlaying()
        }
        #endif
    }

    private func refreshNowPlaying() {
        #if os(iOS)
        guard nowPlayingInstalled else { return }
        nowPlayingAt = currentSeconds
        NowPlayingCenter.update(title: subtitle.isEmpty ? title : subtitle, artist: subtitle.isEmpty ? "" : title, album: nil,
                                duration: durationSeconds, elapsed: currentSeconds, rate: isPlaying ? 1 : 0, artwork: nowPlayingArt)
        #endif
    }

    // MARK: Next episode

    private func itemEnded() {
        finished = true
        if sleepTimer.stopsAtEnd() {
            halt(SleepWords.ended, ended: queue != nil || next != nil)
            return
        }
        if queue != nil {
            Task { await autoAdvance() }
            return
        }
        guard next != nil else {
            app?.playbackEnded()
            return
        }
        startCountdown(from: 10)
    }

    private func startCountdown(from seconds: Int) {
        countdown = seconds
        countdownTask?.cancel()
        countdownTask = Task { [weak self] in
            var left = seconds
            while left > 0 {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                if Task.isCancelled { return }
                left -= 1
                await MainActor.run { self?.countdown = left }
            }
            // playNext() stops the player, which cancels countdownTask: this very task. Cancelled, the
            // next episode's play request failed at once and the screen stayed on its spinner (no request
            // ever reached the server). So let go of it first.
            await MainActor.run { self?.countdownTask = nil }
            await self?.autoAdvance()
        }
    }

    // MARK: Sleep timer and "Are you still watching?"

    /// The next episode starts by itself: after enough of them in a row with nobody pressing anything, ask first.
    private func autoAdvance() async {
        stillWatching.apply(StillWatching.load())
        if stillWatching.shouldAsk {
            countdown = nil
            question = .stillWatching(episodes: stillWatching.autoplayed)
            askTask?.cancel()
            askTask = Task { [weak self] in
                try? await Task.sleep(nanoseconds: UInt64(StillWatching.answerSeconds) * 1_000_000_000)
                guard !Task.isCancelled else { return }
                self?.halt(SleepWords.noAnswer, ended: true)
            }
            return
        }
        stillWatching.autoplayStarted()
        await playNext()
    }

    /// The person did something in the player: the count of episodes that started by themselves begins again.
    func userInteracted() { stillWatching.interact() }

    /// "Keep watching": carry on with the next one.
    func keepWatching() {
        askTask?.cancel()
        question = nil
        stillWatching.interact()
        Task { await playNext() }
    }

    /// A film or other single item says "When it ends" for the end-of-item choice.
    var isFilm: Bool { session?.title.episode == nil && next == nil && queue == nil }

    func setSleep(_ c: SleepChoice) {
        sleepTimer.set(c)
        sleepTask?.cancel()
        guard c.minutes > 0 else { return }
        sleepTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 5_000_000_000)
                guard let self, !Task.isCancelled else { return }
                if self.sleepTimer.isDue() { self.halt(SleepWords.ended, ended: self.finished); return }
            }
        }
    }

    /// Pause, save the place and end the play session on the server (nothing keeps running); the screen says why and
    /// offers to carry on. `ended`: the episode was over already, so carrying on means the next one.
    private func halt(_ message: String, ended: Bool) {
        if case .halted = question { return }
        let at = positionMs
        askTask?.cancel()
        sleepTask?.cancel()
        sleepTimer.clear()
        countdownTask?.cancel()
        countdownTask = nil
        countdown = nil
        player.pause()
        stop()
        question = .halted(message: message, atMs: at, ended: ended)
    }

    /// "Resume" after a halt: a new session from where it stopped, or the next episode when the last one had ended.
    func resumeAfterHalt(app: AppModel) async {
        guard case .halted(_, let atMs, let ended)? = question else { return }
        question = nil
        stillWatching.interact()
        if ended { await playNext(); return }
        guard let id = currentTitleId else { return }
        await start(titleId: id, app: app, queue: queue, startMs: atMs)
    }

    func cancelCountdown() {
        countdownTask?.cancel()
        countdownTask = nil
        countdown = nil
        app?.playbackEnded()
    }

    /// Moves a server play queue (playlist, collection) to its next entry.
    private func advanceQueue() async {
        guard var cursor = queue, let client, let app else { return }
        stop()
        do {
            let step = try await client.queueNext(id: cursor.id)
            if let id = cursor.apply(step) {
                await start(titleId: id, app: app, queue: cursor)
            } else {
                app.playbackEnded()
            }
        } catch {
            app.handle(error)
            app.playbackEnded()
        }
    }

    func playNext() async {
        question = nil
        if queue != nil {
            finished = true
            await advanceQueue()
            return
        }
        guard let next, let app else { return }
        let id = next.id
        let note = next.note
        stop()
        skippedNote = note // begin() shows it, with what the server converts
        // Its own task, so nothing that cancels the caller (the countdown) can cancel the start.
        await Task { @MainActor in await self.start(titleId: id, app: app) }.value
        skippedNote = nil
    }

    /// Shows the server's note about the new episode for about 5 seconds.
    private func showEpisodeNote(_ note: String?) {
        noteTask?.cancel()
        guard let note, !note.isEmpty else { return }
        episodeNote = note
        noteTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 5_000_000_000)
            if Task.isCancelled { return }
            self?.episodeNote = nil
        }
    }
}

#if os(tvOS)
/// Chapter marks for AVPlayerItem: the native tvOS player shows them (AVNavigationMarkersGroup is tvOS only).
enum ChapterMarkers {
    static func groups(_ chapters: [Chapter], durationMs: Int?) -> [AVNavigationMarkersGroup] {
        guard chapters.count > 1 else { return [] }
        let timed: [AVTimedMetadataGroup] = chapters.enumerated().map { i, c in
            let item = AVMutableMetadataItem()
            item.identifier = .commonIdentifierTitle
            item.value = ChapterLogic.name(c, index: i) as NSString
            item.extendedLanguageTag = "und"
            let next = i + 1 < chapters.count ? chapters[i + 1].startMs : (durationMs ?? c.startMs + 1_000)
            let end = max(c.endMs ?? next, c.startMs + 1)
            let range = CMTimeRange(start: CMTime(value: CMTimeValue(c.startMs), timescale: 1000), duration: CMTime(value: CMTimeValue(end - c.startMs), timescale: 1000))
            return AVTimedMetadataGroup(items: [item], timeRange: range)
        }
        return [AVNavigationMarkersGroup(title: nil, timedNavigationMarkers: timed)]
    }
}
#endif
