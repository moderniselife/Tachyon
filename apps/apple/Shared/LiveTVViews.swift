import SwiftUI
import AVKit
import Combine
import TachyonKit
import Observation

// MARK: - Live playback

@MainActor
@Observable
final class LiveController {
    enum Phase: Equatable {
        case loading
        case playing
        case failed(String)
        /// An admin stopped this stream: their message, and a way back to the channels.
        case stopped(String)
        /// The server went away (a restart or an update): the channel starts again by itself.
        case restarting
    }

    var phase: Phase = .loading
    /// While `.restarting`: true when the server is only slow to answer (busy), not restarting.
    var serverSlow = false
    /// Nothing has started after 5 s (then 20 s): `StartNotice`'s words show under the spinner.
    var startNotice: String?
    var session: LivePlaySession?
    /// The channel's name, kept through a restart for the "Tachyon is restarting" card.
    var channelName: String?
    let player = AVPlayer()

    @ObservationIgnored private var client: TachyonClient?
    @ObservationIgnored private weak var app: AppModel?
    @ObservationIgnored private var channelId: String?
    @ObservationIgnored private var waitTask: Task<Void, Never>?

    // Watch together on Live TV: everyone on the same channel; changing channel moves everyone.
    var party: Party?
    var partyNote: String?
    @ObservationIgnored private var partyTask: Task<Void, Never>?
    @ObservationIgnored private var lastPartyVersion: Int?
    @ObservationIgnored private var followingTo: String?
    @ObservationIgnored private var cancellables = Set<AnyCancellable>()
    /// Which start the watchdogs belong to (a retry or a new channel makes older ones moot).
    @ObservationIgnored private var attempt = 0

    func start(channelId: String, app: AppModel) async {
        guard let client = app.client else { return }
        self.client = client
        self.app = app
        // changing channel in a Live TV watch party moves everyone (unless it's the party moving us)
        if let code = ActiveParty.code, ActiveParty.live, followingTo != channelId, let p = party, p.channelId != channelId {
            Task { if let q = try? await client.partyChannel(code: code, channelId: channelId) { self.keepParty(q) } }
        }
        if followingTo == channelId { followingTo = nil }
        self.channelId = channelId
        if ActiveParty.code != nil, ActiveParty.live, partyTask == nil { partyLoop() }
        phase = .loading
        startNotice = nil
        attempt += 1
        let mine = attempt
        Task { [weak self] in
            let began = Date()
            while let self, self.attempt == mine {
                switch self.phase {
                case .loading, .playing where self.player.timeControlStatus == .waitingToPlayAtSpecifiedRate:
                    self.startNotice = StartNotice.message(elapsed: Date().timeIntervalSince(began), heavy: false)
                default: self.startNotice = nil; return
                }
                try? await Task.sleep(for: .milliseconds(500))
            }
        }
        PlatformAudio.activate(movie: true)
        // A start that never answers: give up after 75 s (the server allows 45 s and a retry).
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(75))
            guard let self, self.attempt == mine, self.phase == .loading else { return }
            self.phase = .failed("This channel didn't start. It may be off air or not working right now: try another channel.")
        }
        do {
            let live = try await client.playChannel(id: channelId)
            if Task.isCancelled || attempt != mine || phase != .loading {
                try? await client.stopLive(sessionId: live.id)
                return
            }
            guard let url = client.mediaURL(live.hlsUrl) else {
                try? await client.stopLive(sessionId: live.id)
                phase = .failed("The server returned an invalid stream address.")
                return
            }
            session = live
            channelName = live.channel.name
            let item = AVPlayerItem(url: url)
            player.replaceCurrentItem(with: item)
            item.publisher(for: \.status)
                .receive(on: DispatchQueue.main)
                .sink { [weak self] status in
                    Task { @MainActor in
                        if status == .failed { self?.failedOrRestarting(item.error?.localizedDescription ?? "The channel could not be played.", streamURL: url) }
                    }
                }
                .store(in: &cancellables)
            // stuck buffering for 10 s once it had started: maybe the server went away
            player.publisher(for: \.timeControlStatus)
                .receive(on: DispatchQueue.main)
                .sink { [weak self] status in
                    guard status == .waitingToPlayAtSpecifiedRate else { return }
                    Task { @MainActor [weak self] in
                        try? await Task.sleep(for: .seconds(10))
                        guard let self, self.attempt == mine, self.phase == .playing,
                              self.player.timeControlStatus == .waitingToPlayAtSpecifiedRate,
                              self.player.currentTime().seconds > 0.1, let client = self.client else { return }
                        let state = await client.serverState()
                        if state == .down { self.serverGone(slow: false) }
                    }
                }
                .store(in: &cancellables)
            phase = .playing
            player.play()
            // Started on the server but no picture arrives: say so after 25 s instead of a black screen.
            Task { [weak self] in
                try? await Task.sleep(for: .seconds(25))
                guard let self, self.attempt == mine, self.phase == .playing else { return }
                if self.player.currentTime().seconds <= 0.1 && self.player.timeControlStatus != .playing {
                    self.phase = .failed("\(live.channel.name) isn't sending a picture. Try another channel, or this one again in a minute.")
                    self.player.pause()
                }
            }
        } catch {
            if attempt != mine { return }
            if Task.isCancelled { return }
            app.handle(error)
            startNotice = nil
            if let e = error as? ApiError, case .channelUnavailable(let text) = e.playbackKind {
                phase = .failed(text)
            } else if let e = error as? ApiError, e.code == "tuner_busy" || e.status == 409 {
                phase = .failed("Every tuner is busy with other channels or recordings. Try again in a moment.")
            } else if let e = error as? ApiError, e.status == 502 {
                failedOrRestarting("The channel did not start. The tuner may be unreachable.")
            } else {
                failedOrRestarting(error.localizedDescription)
            }
        }
    }

    /// Something failed: a restart if the server isn't answering, otherwise a real failure.
    private func failedOrRestarting(_ reason: String, streamURL: URL? = nil) {
        guard let client else { phase = .failed(reason); return }
        Task { @MainActor in
            if let streamURL, let text = await client.stoppedMessage(forStream: streamURL) {
                self.player.pause()
                self.player.replaceCurrentItem(with: nil)
                self.cancellables.removeAll()
                self.session = nil
                self.phase = .stopped(text)
                return
            }
            let state = await client.serverState()
            if state == .up { self.phase = .failed(reason) } else { self.serverGone(slow: state == .slow) }
        }
    }

    /// Hold on "Tachyon is restarting" and check every few seconds; when the server answers, start
    /// the channel again (the old session went with the server).
    private func serverGone(slow: Bool) {
        serverSlow = slow
        if phase == .restarting { return }
        cancellables.removeAll()
        player.pause()
        player.replaceCurrentItem(with: nil)
        session = nil
        phase = .restarting
        waitTask?.cancel()
        waitTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(3))
                guard let self, let client = self.client, let app = self.app, let id = self.channelId else { return }
                let now = await client.serverState()
                self.serverSlow = now == .slow
                if now == .up {
                    await self.start(channelId: id, app: app)
                    return
                }
            }
        }
    }

    private func keepParty(_ p: Party) {
        party = p
        lastPartyVersion = p.version
        ActiveParty.version = p.version
    }

    func startParty() async {
        guard let client, let id = channelId else { return }
        partyNote = nil
        do {
            let p = try await client.createLiveParty(channelId: id)
            ActiveParty.set(p.code, titleId: "", version: p.version, live: true)
            keepParty(p)
            partyLoop()
        } catch {
            partyNote = error.localizedDescription
        }
    }

    func leaveParty() {
        guard let code = ActiveParty.code, ActiveParty.live else { return }
        ActiveParty.clear()
        partyTask?.cancel()
        partyTask = nil
        party = nil
        if let client { Task.detached { try? await client.leaveParty(code: code) } }
    }

    private func partyLoop() {
        partyTask?.cancel()
        partyTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                guard let self, let code = ActiveParty.code, ActiveParty.live, let client = self.client else { return }
                do {
                    let p = try await client.partyBeat(code: code, positionMs: 0, buffering: false)
                    guard p.isLive else { return }
                    let moved = p.channelId != nil && p.channelId != self.channelId
                    if let ch = p.channelId, moved, self.lastPartyVersion.map({ p.version > $0 }) ?? true, let app = self.app {
                        self.keepParty(p)
                        self.followingTo = ch
                        await self.start(channelId: ch, app: app)
                    } else if !moved || p.version >= (self.lastPartyVersion ?? 0) {
                        self.keepParty(p)
                    }
                } catch {
                    if let e = error as? ApiError, e.status == 404 {
                        ActiveParty.clear()
                        self.party = nil
                        self.partyNote = "The watch party has ended."
                        return
                    }
                }
                try? await Task.sleep(for: .seconds(3))
            }
        }
    }

    func stop() {
        // leaving Live TV leaves its watch party
        leaveParty()
        waitTask?.cancel()
        waitTask = nil
        cancellables.removeAll()
        player.pause()
        player.replaceCurrentItem(with: nil)
        if let client, let id = session?.id {
            session = nil
            Task.detached { try? await client.stopLive(sessionId: id) }
        }
        PlatformAudio.deactivate()
    }
}

#if !os(macOS)
/// AVPlayerViewController for live streams (native remote handling on tvOS, system controls on iOS).
struct NativeVideo: UIViewControllerRepresentable {
    let player: AVPlayer
    #if os(tvOS)
    /// Extra items in the Apple TV player's menu (Watch together).
    var menu: [UIMenuElement] = []
    #endif

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let vc = AVPlayerViewController()
        vc.player = player
        vc.showsPlaybackControls = true
        #if os(iOS)
        // swiping home while a channel plays shrinks it into Picture in Picture
        vc.allowsPictureInPicturePlayback = true
        vc.canStartPictureInPictureAutomaticallyFromInline = true
        #endif
        return vc
    }

    func updateUIViewController(_ vc: AVPlayerViewController, context: Context) {
        if vc.player !== player { vc.player = player }
        #if os(tvOS)
        vc.transportBarCustomMenuItems = menu
        #endif
    }
}
#endif

struct LivePlayerScreen: View {
    @Environment(AppModel.self) private var app
    let channelId: String
    @State private var controller = LiveController()
    @State private var partyOpen = false

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            switch controller.phase {
            case .playing:
                #if os(tvOS)
                NativeVideo(player: controller.player, menu: [
                    UIAction(title: controller.party.map { "Watch party \($0.code)" } ?? "Watch together", image: UIImage(systemName: "person.2")) { _ in partyOpen = true },
                ] + updateVoteMenuItems(app.updateNotice, app: app)).ignoresSafeArea()
                #else
                NativeVideo(player: controller.player).ignoresSafeArea()
                #endif
                #if os(iOS)
                VStack {
                    HStack(alignment: .top) {
                        Button { app.livePlaying = nil } label: {
                            Image(systemName: "chevron.down")
                                .font(.system(size: 20, weight: .semibold))
                                .foregroundStyle(.white)
                                .frame(width: 44, height: 44)
                                .background(Color.black.opacity(0.45), in: Circle())
                        }
                        .accessibilityLabel("Close player")
                        VStack(alignment: .leading, spacing: 2) {
                            Text(controller.session?.channel.name ?? "").bodyText(15, weight: 600, style: .headline).foregroundStyle(.white)
                            if let n = controller.session?.now {
                                Text(n.title).bodyText(13, style: .footnote).foregroundStyle(Palette.soft)
                            }
                        }
                        .padding(.top, 4)
                        Spacer()
                        Button { partyOpen = true } label: {
                            Image(systemName: controller.party == nil ? "person.2" : "person.2.fill")
                                .font(.system(size: 18, weight: .semibold))
                                .foregroundStyle(.white)
                                .frame(width: 44, height: 44)
                                .background(Color.black.opacity(0.45), in: Circle())
                        }
                        .accessibilityLabel(controller.party == nil ? "Watch together" : "Watch party \(controller.party?.code ?? "")")
                        if let ch = controller.session?.channel, let url = app.client?.liveChannelLink(id: ch.id) {
                            ShareLink(item: url, subject: Text(ch.name), message: Text("Watch \(ch.name) live on Tachyon")) {
                                Image(systemName: "square.and.arrow.up")
                                    .font(.system(size: 18, weight: .semibold))
                                    .foregroundStyle(.white)
                                    .frame(width: 44, height: 44)
                                    .background(Color.black.opacity(0.45), in: Circle())
                            }
                            .accessibilityLabel("Share this channel")
                        }
                    }
                    Spacer()
                }
                .padding(12)
                #endif
            case .loading:
                VStack(spacing: Metrics.pick(18, tv: 32)) {
                    ProgressView().controlSize(Metrics.isTV ? .large : .regular).tint(.white)
                    Text("Tuning in").bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.soft)
                    if let notice = controller.startNotice {
                        SlowSourceNote(text: notice)
                    } else {
                        Text("Some channels take up to 45 seconds to start.")
                            .bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted)
                    }
                    // always a way out while it tunes
                    Button("Cancel") { app.livePlaying = nil }
                        .buttonStyle(SecondaryButtonStyle())
                        .padding(.top, 8)
                }
            case .restarting:
                ServerRestartingCard(live: true, atMs: 0, title: controller.channelName, slow: controller.serverSlow) { app.livePlaying = nil }
            case .stopped(let message):
                VStack(spacing: Metrics.pick(18, tv: 32)) {
                    Image(systemName: "stop.circle").font(.system(size: Metrics.pick(32, tv: 56))).foregroundStyle(Palette.muted)
                    Text("Stream stopped").display(Metrics.pick(20, tv: 38), weight: 600).foregroundStyle(Palette.text)
                    Text(message).bodyText(Metrics.pick(15, tv: 26)).foregroundStyle(Palette.soft).multilineTextAlignment(.center)
                    Button("Back to the channels") { app.livePlaying = nil }
                        .buttonStyle(PrimaryButtonStyle())
                }
                .padding(32)
            case .failed(let message):
                VStack(spacing: Metrics.pick(18, tv: 32)) {
                    Image(systemName: "exclamationmark.triangle").font(.system(size: Metrics.pick(32, tv: 56))).foregroundStyle(Palette.muted)
                    Text(message).bodyText(Metrics.pick(15, tv: 26)).foregroundStyle(Palette.soft).multilineTextAlignment(.center)
                    HStack(spacing: 16) {
                        Button("Try again") { Task { await controller.start(channelId: channelId, app: app) } }
                            .buttonStyle(PrimaryButtonStyle())
                        Button("Close") { app.livePlaying = nil }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                }
                .padding(32)
            }
        }
        .overlay(alignment: .top) { RestartNoticeBanner() }
        .sheet(isPresented: $partyOpen) { LivePartySheet(controller: controller) }
        #if os(tvOS)
        // the remote's Back/Menu button leaves while it tunes or after it fails
        .onExitCommand { app.livePlaying = nil }
        #endif
        .task {
            NowWatching.shared.begin(controller.player, title: "Live TV") { app.livePlaying = nil }
            await controller.start(channelId: channelId, app: app)
        }
        .onChange(of: controller.session?.channel.name) { _, n in
            if let n { NowWatching.shared.retitle(controller.player, n) }
        }
        .onDisappear {
            NowWatching.shared.end(controller.player)
            controller.stop()
        }
    }
}

/// What the "restart coming" banner knows: the restart that is about to happen, the update vote and our own vote.
/// One per app (`AppModel.updateNotice`), so the Apple TV player's menu and the banner read the same thing.
@Observable @MainActor
final class UpdateNoticeModel {
    var restartAt: Date?
    var update: UpdateNotice?
    var myVote: String?

    /// Asks the server every 15 s while something plays; ends when the player goes away.
    func run(_ app: AppModel) async {
        while !Task.isCancelled {
            if let client = app.client { await refresh(client) }
            try? await Task.sleep(for: .seconds(15))
        }
    }

    func refresh(_ client: TachyonClient) async {
        guard let n = await client.serverNotice() else { return }
        restartAt = n.restartAt.map { Date(timeIntervalSince1970: TimeInterval($0)) }
        var u = n.update
        if u?.state == "voting", let mine = await client.updatePoll() {
            u = mine.update ?? u
            myVote = mine.myVote
        }
        update = u
    }

    func vote(_ choice: String, app: AppModel) {
        guard let client = app.client else { return }
        let before = myVote
        myVote = choice
        Task {
            if let r = await client.voteUpdate(choice) {
                if let u = r.update { update = u }
                myVote = r.myVote ?? choice
            } else {
                myVote = before // closed a moment ago: the next look at the server says so
            }
        }
    }

    /// Whether the choices are open right now.
    var votable: Bool { restartAt == nil && UpdateVoteLogic.canVote(update, now: Int(Date().timeIntervalSince1970)) }
}

/// While something plays: asks the server every 15 s whether it's about to restart for an update,
/// and if so says how long until it does (after that, "Tachyon is restarting" and it carries on).
/// While an update waits for a decision it shows the choices in the viewer's own time; a vote counts
/// together with Discord's. On iPhone and iPad they are buttons; on Apple TV the system player owns the
/// remote, so the same choices are in the player's "Server update" menu and the banner says so.
struct RestartNoticeBanner: View {
    @Environment(AppModel.self) private var app

    private var model: UpdateNoticeModel { app.updateNotice }

    var body: some View {
        // The once-a-second clock only exists while there is a notice to show: an always-on
        // TimelineView re-rendered this banner every second of every film and episode for nothing.
        Group {
            if model.restartAt != nil || model.update != nil {
                TimelineView(.periodic(from: .now, by: 1)) { ctx in
                    content(now: ctx.date)
                        .padding(.horizontal, Metrics.pick(16, tv: 28))
                        .padding(.vertical, Metrics.pick(10, tv: 16))
                        .background(Color.black.opacity(0.78), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                        .frame(maxWidth: Metrics.isTV ? 900 : 560)
                        .padding(.horizontal, Metrics.pick(12, tv: 0))
                        .padding(.top, Metrics.pick(16, tv: 40))
                        .accessibilityElement(children: .contain)
                        .accessibilityAddTraits(.updatesFrequently)
                }
            }
        }
        .allowsHitTesting(!Metrics.isTV && model.votable)
        .task { await model.run(app) }
    }

    @ViewBuilder
    private func content(now: Date) -> some View {
        let nowSecs = Int(now.timeIntervalSince1970)
        if let at = model.restartAt {
            let left = max(0, Int(at.timeIntervalSince(now).rounded()))
            note(left > 0
                 ? "Tachyon restarts for an update in \(left) s. You'll carry on right where you are."
                 : "Tachyon is restarting for an update. You'll carry on right where you are.")
        } else if let u = model.update, !UpdateVoteLogic.canVote(u, now: nowSecs) {
            note(UpdateVoteLogic.line(u, now: nowSecs))
        } else if let u = model.update {
            let picked = UpdateVoteLogic.selected(u, myVote: model.myVote)
            VStack(spacing: Metrics.pick(8, tv: 12)) {
                note(UpdateVoteLogic.line(u, now: nowSecs))
                if !u.summary.isEmpty {
                    Text(u.summary.prefix(2).joined(separator: " \u{00B7} "))
                        .bodyText(Metrics.pick(12, tv: 20)).foregroundStyle(Palette.muted)
                        .multilineTextAlignment(.center).lineLimit(2)
                }
                #if os(tvOS)
                Text("Open Server update in the player's menu to choose. Your vote counts with Discord's.")
                    .bodyText(20).foregroundStyle(Palette.soft).multilineTextAlignment(.center)
                #else
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 8)], spacing: 8) {
                    ForEach(u.choices, id: \.id) { c in
                        let on = picked == c.id
                        Button { model.vote(c.id, app: app) } label: {
                            Text(UpdateVoteLogic.buttonText(c))
                                .bodyText(13, weight: 600)
                                .lineLimit(1).minimumScaleFactor(0.8)
                                .foregroundStyle(on ? Color.black : Palette.text)
                                .frame(maxWidth: .infinity, minHeight: 36)
                                .padding(.horizontal, 8)
                                .background(on ? Palette.text : Color.white.opacity(0.14), in: Capsule())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(on ? .isSelected : [])
                    }
                }
                #endif
            }
        }
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .bodyText(Metrics.pick(14, tv: 24))
            .foregroundStyle(Palette.text)
            .multilineTextAlignment(.center)
    }
}

#if os(tvOS)
/// The vote as a menu in the Apple TV player's transport bar (the system player owns the remote, so a
/// button on the picture can't take focus). nil while there is nothing to vote on.
@MainActor func updateVoteMenu(_ model: UpdateNoticeModel, app: AppModel) -> UIMenu? {
    guard model.votable, let u = model.update else { return nil }
    let picked = UpdateVoteLogic.selected(u, myVote: model.myVote)
    let rows: [UIMenuElement] = u.choices.map { c in
        UIAction(title: UpdateVoteLogic.buttonText(c), state: picked == c.id ? .on : .off) { _ in model.vote(c.id, app: app) }
    }
    return UIMenu(title: "Server update", image: UIImage(systemName: "arrow.triangle.2.circlepath"), children: rows)
}

/// [updateVoteMenu] as a list for `NativeVideo(menu:)`: empty while nothing is open for a vote.
@MainActor func updateVoteMenuItems(_ model: UpdateNoticeModel, app: AppModel) -> [UIMenuElement] {
    guard let m = updateVoteMenu(model, app: app) else { return [] }
    return [m]
}
#endif

/// Watch together on Live TV: start a party, invite friends, see who's here, leave.
struct LivePartySheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let controller: LiveController
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
            if let p = controller.party {
                Text("Watch party").font(.title2.weight(.semibold))
                Text(p.code)
                    .font(.system(size: Metrics.pick(34, tv: 56), weight: .bold, design: .monospaced))
                    .tracking(6)
                    .accessibilityLabel("Code \(p.code.map(String.init).joined(separator: " "))")
                Text("Friends open the link, or choose Join a watch party (in My Stuff, or Browse on a TV) and type the code. Changing channel moves everyone.")
                    .foregroundStyle(Palette.ink2)
                ForEach(Array(p.members.enumerated()), id: \.offset) { _, m in
                    Text(m.name + (m.you ? " (you)" : "") + (m.host ? " \u{00B7} started it" : ""))
                }
                HStack(spacing: 12) {
                    #if os(iOS)
                    if let url = app.client?.partyLink(code: p.code) {
                        ShareLink(item: url, subject: Text("Watch together"), message: Text("Watch \(p.title) live with me on Tachyon (code \(p.code))")) {
                            Text("Invite")
                        }
                        .buttonStyle(PrimaryButtonStyle())
                    }
                    #endif
                    Button("Leave") { controller.leaveParty(); dismiss() }.buttonStyle(SecondaryButtonStyle())
                    Button("Close") { dismiss() }.buttonStyle(SecondaryButtonStyle())
                }
            } else {
                Text("Watch together").font(.title2.weight(.semibold))
                Text("Start a watch party and send the link to friends on this server. Everyone watches this channel together, and changing channel moves everyone.")
                    .foregroundStyle(Palette.ink2)
                if let n = controller.partyNote { Text(n).foregroundStyle(Palette.wait) }
                HStack(spacing: 12) {
                    Button(busy ? "Starting\u{2026}" : "Start a watch party") {
                        busy = true
                        Task { await controller.startParty(); busy = false }
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(busy)
                    Button("Close") { dismiss() }.buttonStyle(SecondaryButtonStyle())
                }
            }
        }
        .padding(Metrics.pick(24, tv: 60))
        .frame(maxWidth: Metrics.pick(520, tv: 900), alignment: .leading)
        .presentationDetents([.medium])
    }
}

/// "Tachyon is restarting", for the Live TV and YouTube players (the film and episode player has
/// its own in its status view): the stream comes back by itself when the server does.
struct ServerRestartingCard: View {
    let live: Bool
    let atMs: Int
    let title: String?
    var slow = false
    let onLeave: () -> Void

    var body: some View {
        VStack(spacing: Metrics.pick(16, tv: 28)) {
            Circle().fill(Color.accentColor).frame(width: 14, height: 14)
                .phaseAnimator([0.3, 1.0]) { c, o in c.opacity(o) } animation: { _ in .easeInOut(duration: 1.2) }
                .accessibilityHidden(true)
            Text(slow ? ServerState.slowTitle : "Tachyon is restarting")
                .display(Metrics.pick(22, tv: 40), weight: 600)
                .foregroundStyle(Palette.text)
            Text(slow
                 ? ServerState.slowText(live: live, what: title ?? (live ? "the channel" : "this"), at: Format.timecode(ms: atMs))
                 : live
                 ? "The server is being updated. As soon as it's back, \(title ?? "the channel") comes back on by itself. No need to do anything."
                 : "The server is being updated. As soon as it's back, \(title ?? "this") carries on from \(Format.timecode(ms: atMs)). No need to do anything.")
                .bodyText(Metrics.pick(15, tv: 24))
                .foregroundStyle(Palette.soft)
                .multilineTextAlignment(.center)
                .frame(maxWidth: Metrics.isTV ? 1000 : 480)
            Button("Leave the player", action: onLeave).buttonStyle(SecondaryButtonStyle())
        }
        .padding(32)
        .accessibilityElement(children: .contain)
    }
}

// MARK: - Live TV screen

private enum LiveTab: Hashable { case networks, guide, channels, recordings }

struct LiveTVView: View {
    @Environment(AppModel.self) private var app
    @State private var tab: LiveTab = .networks
    @State private var networks: [LiveNetwork] = []
    @State private var networksLoaded = false
    @State private var categories: [ChannelCategory] = []
    @State private var filter = ChannelFilter()
    @State private var search = ""
    @State private var items: [Channel] = []
    @State private var total = 0
    @State private var loaded = false
    @State private var loadingMore = false
    @State private var error: String?

    private static let page = 60

    /// Searching from the Networks tab lists the matching channels from every network.
    private var searching: Bool { tab == .networks && !filter.query.trimmingCharacters(in: .whitespaces).isEmpty }

    private var subtitle: String {
        let all = networks.reduce(0) { $0 + $1.channelCount }
        switch tab {
        case .networks where !searching:
            guard !networks.isEmpty else { return "" }
            return "\(networks.count) \(networks.count == 1 ? "network" : "networks") \u{00B7} \(all.formatted()) \(all == 1 ? "channel" : "channels") \u{00B7} on now across free-to-air and your own channels"
        case .recordings: return ""
        default: return total > 0 ? "\(total.formatted()) \(total == 1 ? "channel" : "channels")" : ""
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 20)) {
            ScreenTitle("Live TV", subtitle: subtitle)
            ChipBar(options: [(LiveTab.networks, "Networks"), (LiveTab.guide, "Guide"), (LiveTab.channels, "Channels"), (LiveTab.recordings, "Recordings")], selection: $tab)
            if tab == .guide || tab == .channels || searching {
                // A server can have 20,000 channels: pick a network (and a category), or search.
                if networks.count > 1, !searching {
                    ChipBar(options: [("", "All networks")] + networks.map { ($0.id, $0.name) }, selection: Binding(
                        get: { filter.network ?? "" },
                        set: { filter = ChannelFilter(network: $0.isEmpty ? nil : $0, category: nil, query: filter.query) }
                    ))
                }
                if categories.count > 1, !searching {
                    ChipBar(options: [("", "All")] + categories.prefix(24).map { ($0.name, "\($0.name) \($0.count)") }, selection: Binding(
                        get: { filter.category ?? "" },
                        set: { filter.category = $0.isEmpty ? nil : $0 }
                    ))
                }
            }
            if tab != .recordings { searchField }
            Group {
                switch tab {
                case .networks where !searching:
                    LiveNetworksView(networks: networks, loaded: networksLoaded)
                case .networks, .channels: ChannelsList(items: items, loaded: loaded, error: error, more: items.count < total, loadingMore: loadingMore, reload: { await reload() }, loadMore: { await loadMore() })
                case .guide: GuideView(channels: items)
                case .recordings: RecordingsView()
                }
            }
        }
        .ambientPage()
        .task(id: app.refreshToken) { await loadNetworks() }
        .task(id: filter) { if tab != .networks || searching { await reload() } }
        .task(id: tab) { if tab != .networks || searching { await reload() } }
        .onChange(of: tab) { _, t in if t == .networks { filter = ChannelFilter(query: filter.query) } }
        .task(id: filter.network) { await loadCategories() }
        .task(id: search) {
            // a moment after the last key
            try? await Task.sleep(for: .milliseconds(350))
            if !Task.isCancelled, search != filter.query { filter.query = search }
        }
    }

    private var searchField: some View {
        HStack(spacing: 12) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.muted).accessibilityHidden(true)
            TextField("Find a channel by name or number", text: $search)
                .bodyText(Metrics.pick(16, tv: 26))
                .foregroundStyle(Palette.text)
                #if os(iOS)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                #endif
                .accessibilityLabel("Find a channel")
            if total > 0, tab != .networks || searching { Text("\(total.formatted()) channels").bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted) }
        }
        .padding(.horizontal, Metrics.pick(14, tv: 24))
        .padding(.vertical, Metrics.pick(10, tv: 16))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 18), style: .continuous), weight: .thin)
        .frame(maxWidth: Metrics.isTV ? 1100 : .infinity, alignment: .leading)
        .padding(.horizontal, Metrics.gutter)
    }

    private func loadNetworks() async {
        guard let client = app.client else { return }
        networks = (try? await client.liveNetworks(preview: 12)) ?? []
        networksLoaded = true
        if tab != .networks || searching { await reload() }
    }

    private func loadCategories() async {
        guard let client = app.client, let n = filter.network else { categories = []; return }
        categories = (try? await client.channelCategories(network: n)) ?? []
    }

    private func reload() async {
        guard let client = app.client else { return }
        do {
            let r = try await client.channels(filter, offset: 0, limit: Self.page)
            if Task.isCancelled { return }
            items = r.items
            total = r.total
            error = nil
        } catch {
            if Task.isCancelled { return }
            self.error = error.localizedDescription
            app.handle(error)
        }
        loaded = true
    }

    private func loadMore() async {
        guard let client = app.client, !loadingMore, items.count < total else { return }
        loadingMore = true
        defer { loadingMore = false }
        let at = filter
        if let r = try? await client.channels(at, offset: items.count, limit: Self.page), at == filter {
            let have = Set(items.map(\.id))
            items += r.items.filter { !have.contains($0.id) }
            total = r.total
        }
    }
}

// MARK: - Channels

private struct ChannelsList: View {
    @Environment(AppModel.self) private var app
    let items: [Channel]
    let loaded: Bool
    let error: String?
    let more: Bool
    let loadingMore: Bool
    let reload: () async -> Void
    let loadMore: () async -> Void

    var body: some View {
        ScrollView {
            if let e = error, items.isEmpty {
                ErrorBanner(message: e) { Task { await reload() } }
            } else if !loaded {
                Spinner()
            } else if items.isEmpty {
                ErrorBanner(message: "No channels here. Add a tuner on the server, or try another search.")
            } else {
                LazyVStack(spacing: Metrics.pick(6, tv: 12)) {
                    ForEach(items) { c in
                        Button { app.playLive(c.id) } label: { ChannelRow(channel: c) }
                            .buttonStyle(FocusRingStyle(radius: 14))
                            #if os(iOS)
                            .contextMenu {
                                if let url = app.client?.liveChannelLink(id: c.id) {
                                    ShareLink(item: url, subject: Text(c.name), message: Text("Watch \(c.name) live on Tachyon")) {
                                        Label("Share channel", systemImage: "square.and.arrow.up")
                                    }
                                }
                            }
                            #endif
                            .onAppear {
                                // near the end of what came: the next page
                                if more, c.id == items[max(0, items.count - 10)].id { Task { await loadMore() } }
                            }
                    }
                    if loadingMore { Spinner() }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 8)
                .padding(.bottom, 40)
            }
        }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
    }
}

struct ChannelRow: View {
    @Environment(AppModel.self) private var app
    let channel: Channel
    @State private var logoLoaded = false

    var body: some View {
        HStack(spacing: Metrics.pick(12, tv: 24)) {
            ZStack {
                Palette.surface2
                Text(channel.number).bodyText(Metrics.pick(14, tv: 22), weight: 600).foregroundStyle(Palette.muted).opacity(logoLoaded ? 0 : 1)
                CachedImage(url: app.client?.mediaURL(channel.logo, width: 160), loaded: $logoLoaded)
                    .padding(4)
            }
            .frame(width: Metrics.pick(64, pad: 76, tv: 120), height: Metrics.pick(44, pad: 52, tv: 80))
            .clipShape(RoundedRectangle(cornerRadius: 8))
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    HealthDot(health: channel.health)
                    Text(channel.number).foregroundStyle(Palette.muted)
                    Text(channel.name).foregroundStyle(Palette.text).lineLimit(1)
                    if channel.hd { Text("HD").foregroundStyle(Palette.muted).bodyText(Metrics.pick(10, tv: 16), weight: 700, style: .caption2) }
                    if let r = channel.region { Text(r).foregroundStyle(Palette.muted).bodyText(Metrics.pick(11, tv: 17), style: .caption2).lineLimit(1) }
                    // which tuner it comes from: several tuners can carry the same channel
                    if !channel.tunerName.isEmpty { Text(channel.tunerName).foregroundStyle(Palette.muted).bodyText(Metrics.pick(11, tv: 17), style: .caption2).lineLimit(1) }
                }
                .bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline)
                if let now = channel.now {
                    Text(now.title).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft).lineLimit(1)
                    ProgressBar(value: now.fraction(at: Date()), height: Metrics.pick(3, tv: 5)).clipShape(Capsule())
                        .frame(maxWidth: Metrics.pick(220, tv: 400))
                }
                if let next = channel.next {
                    HStack(spacing: 4) {
                        Text("Next").foregroundStyle(Palette.muted)
                        if let s = next.startDate { Text(s, style: .time).foregroundStyle(Palette.muted) }
                        Text(next.title).foregroundStyle(Palette.muted).lineLimit(1)
                    }
                    .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                }
            }
            Spacer(minLength: 4)
            Image(systemName: "play.fill").foregroundStyle(Palette.muted).accessibilityHidden(true)
        }
        .padding(Metrics.pick(8, tv: 14))
        .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Channel \(channel.number), \(channel.name)\(channel.region.map { ", \($0)" } ?? ""), from \(channel.tunerName)\(channel.health.map { ", \($0.text)" } ?? "")\(channel.now.map { ", now \($0.title)" } ?? "")")
        .accessibilityHint("Watches live")
    }
}

// MARK: - Guide grid

private struct GuideCell: Identifiable {
    let programme: Programme
    let x: Double
    let width: Double
    var id: String { programme.id }
}

private struct GuideRow: Identifiable {
    let channel: Channel
    let cells: [GuideCell]
    var id: String { channel.id }
}

private struct GuideSelection: Identifiable {
    let programme: Programme
    let channel: Channel
    var id: String { programme.id }
}

struct GuideView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    let channels: [Channel]
    @State private var layout = GuideLayout.window(now: Date(), pointsPerMinute: Metrics.pick(4, pad: 5, tv: 7))
    @State private var rows: [GuideRow] = []
    @State private var loading = false
    @State private var error: String?
    @State private var selected: GuideSelection?

    private var rowHeight: CGFloat { Metrics.pick(56, pad: 64, tv: 104) }
    private var labelWidth: CGFloat { Metrics.pick(84, pad: 110, tv: 230) }
    private static let maxChannels = 80

    var body: some View {
        Group {
            if channels.isEmpty {
                ErrorBanner(message: "No channels to show.")
            } else if rows.isEmpty, loading {
                Spinner()
            } else if rows.isEmpty, let error {
                ErrorBanner(message: error) { Task { await load() } }
            } else {
                grid
            }
        }
        .task(id: channels.map(\.id)) { await load() }
        .sheet(item: $selected) { sel in
            ProgrammeSheet(programme: sel.programme, channel: sel.channel)
                .environment(app)
                .environment(\.accent, accent)
                .preferredColorScheme(.dark)
        }
    }

    private var grid: some View {
        ScrollView(.vertical) {
            HStack(alignment: .top, spacing: 0) {
                // Channel column
                VStack(spacing: 4) {
                    Color.clear.frame(height: Metrics.pick(30, tv: 50))
                    ForEach(rows) { row in
                        VStack(spacing: 0) {
                            HStack(spacing: 4) {
                                HealthDot(health: row.channel.health)
                                Text(row.channel.number).bodyText(Metrics.pick(12, tv: 20), weight: 700, style: .caption1).foregroundStyle(Palette.muted)
                            }
                            Text(row.channel.name).bodyText(Metrics.pick(12, tv: 20), weight: 500, style: .caption1).foregroundStyle(Palette.text).lineLimit(1)
                        }
                        .frame(width: labelWidth - 6, height: rowHeight)
                        .glassSurface(shape: RoundedRectangle(cornerRadius: 8, style: .continuous), weight: .thick)
                        .accessibilityElement(children: .combine)
                    }
                }
                .padding(.leading, Metrics.pick(8, pad: 12, tv: 40))
                .frame(width: labelWidth + Metrics.pick(8, pad: 12, tv: 40), alignment: .leading)

                ScrollViewReader { proxy in
                    ScrollView(.horizontal, showsIndicators: false) {
                        VStack(alignment: .leading, spacing: 4) {
                            ticks.id("ticks")
                            ForEach(rows) { row in rowView(row) }
                        }
                        .overlay(alignment: .topLeading) {
                            if let x = layout.nowX(now: Date()) {
                                Rectangle().fill(accent).frame(width: 2).offset(x: x).allowsHitTesting(false).accessibilityHidden(true)
                            }
                        }
                        .padding(.trailing, Metrics.gutter)
                    }
                    .onAppear {
                        proxy.scrollTo("now", anchor: .leading)
                    }
                    .scrollClipDisabled()
                }
            }
            .padding(.bottom, 40)
        }
        #if os(iOS)
        .refreshable { await load() }
        #endif
    }

    private var ticks: some View {
        ZStack(alignment: .topLeading) {
            ForEach(layout.ticks(), id: \.x) { t in
                Text(t.date, style: .time)
                    .bodyText(Metrics.pick(12, tv: 20), weight: 600, style: .caption1)
                    .foregroundStyle(Palette.muted)
                    .offset(x: t.x + 6, y: 4)
            }
            if let x = layout.nowX(now: Date()) {
                Color.clear.frame(width: 1, height: 1).id("now").padding(.leading, max(0, x - 40))
            }
        }
        .frame(width: layout.totalWidth, height: Metrics.pick(30, tv: 50), alignment: .topLeading)
        .accessibilityHidden(true)
    }

    private func rowView(_ row: GuideRow) -> some View {
        ZStack(alignment: .topLeading) {
            if row.cells.isEmpty {
                Text("No guide data").bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.muted).padding(.leading, 8)
                    .frame(height: rowHeight)
            }
            ForEach(row.cells) { cell in
                Button { selected = GuideSelection(programme: cell.programme, channel: row.channel) } label: {
                    cellLabel(cell.programme)
                        .frame(width: max(8, cell.width - 4), height: rowHeight, alignment: .leading)
                }
                .buttonStyle(FocusRingStyle(radius: 8))
                .offset(x: cell.x)
            }
        }
        .frame(width: layout.totalWidth, height: rowHeight, alignment: .topLeading)
    }

    private func cellLabel(_ p: Programme) -> some View {
        let live = p.isOnAir(at: Date())
        return VStack(alignment: .leading, spacing: 2) {
            Text(p.title)
                .bodyText(Metrics.pick(12, tv: 20), weight: 600, style: .caption1)
                .foregroundStyle(Palette.text)
                .lineLimit(1)
            HStack(spacing: 4) {
                if p.isRecordingScheduled {
                    Image(systemName: "record.circle").foregroundStyle(Color(hex: "#F87171"))
                }
                if let s = p.startDate { Text(s, style: .time) }
                if p.isNew { Text("NEW") }
            }
            .bodyText(Metrics.pick(10, tv: 16), style: .caption2)
            .foregroundStyle(Palette.muted)
            .lineLimit(1)
        }
        .padding(.horizontal, 8)
        .frame(maxHeight: .infinity, alignment: .leading)
        .background(live ? Palette.surface2 : Palette.surface, in: RoundedRectangle(cornerRadius: 8))
        .clipped()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(p.title)\(p.startDate.map { ", starts \($0.formatted(date: .omitted, time: .shortened))" } ?? "")\(live ? ", on now" : "")")
    }

    private func load() async {
        guard let client = app.client, !channels.isEmpty else { return }
        loading = true
        defer { loading = false }
        let l = GuideLayout.window(now: Date(), pointsPerMinute: Metrics.pick(4, pad: 5, tv: 7))
        let shown = Array(channels.prefix(Self.maxChannels))
        do {
            let g = try await client.guide(start: l.windowStart, end: l.windowEnd, channelIds: shown.map(\.id))
            if Task.isCancelled { return }
            let byChannel = Dictionary(uniqueKeysWithValues: g.channels.map { ($0.channelId, $0.programmes) })
            layout = l
            rows = shown.map { c in
                let cells: [GuideCell] = (byChannel[c.id] ?? []).compactMap { p in
                    guard let s = p.startDate, let e = p.stopDate, let f = l.frame(start: s, stop: e) else { return nil }
                    return GuideCell(programme: p, x: f.x, width: f.width)
                }
                return GuideRow(channel: c, cells: cells)
            }
            error = nil
        } catch {
            if Task.isCancelled { return }
            self.error = error.localizedDescription
            app.handle(error)
        }
    }
}

struct ProgrammeSheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let programme: Programme
    let channel: Channel
    @State private var message: String?
    @State private var busy = false

    private var canRecord: Bool { app.liveStatus?.canRecord ?? false }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 24)) {
                Text(programme.title)
                    .display(Metrics.pick(26, tv: 52), weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                if let sub = programme.subtitle { Text(sub).bodyText(Metrics.pick(16, tv: 28), weight: 500).foregroundStyle(Palette.soft) }
                HStack(spacing: 8) {
                    Text(channel.name)
                    if let s = programme.startDate, let e = programme.stopDate {
                        Text("\(s.formatted(date: .omitted, time: .shortened)) \u{2013} \(e.formatted(date: .omitted, time: .shortened))")
                    }
                    if let ep = programme.episodeNum { Text(ep) }
                    if programme.isNew { Text("New") }
                }
                .bodyText(Metrics.pick(14, tv: 22), style: .subheadline)
                .foregroundStyle(Palette.muted)
                if let d = programme.description { Text(d).bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.soft) }
                if let state = programme.recordingState, state != .other {
                    Label(state.label, systemImage: "record.circle").bodyText(Metrics.pick(14, tv: 22), weight: 600).foregroundStyle(Color(hex: "#F87171"))
                }
                HStack(spacing: Metrics.pick(10, tv: 18)) {
                    if programme.isOnAir(at: Date()) {
                        Button {
                            dismiss()
                            app.playLive(channel.id)
                        } label: { Label("Watch live", systemImage: "play.fill") }
                            .buttonStyle(PrimaryButtonStyle())
                    }
                    if canRecord, !programme.isRecordingScheduled {
                        Button { Task { await record() } } label: { Label("Record", systemImage: "record.circle") }
                            .buttonStyle(SecondaryButtonStyle())
                            .disabled(busy)
                        Button { Task { await recordSeries() } } label: { Label("Record series", systemImage: "repeat") }
                            .buttonStyle(SecondaryButtonStyle())
                            .disabled(busy)
                    }
                    Button("Close") { dismiss() }
                        .buttonStyle(SecondaryButtonStyle())
                }
                if let message {
                    Text(message).bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.soft)
                }
            }
            .padding(Metrics.pick(20, tv: 60))
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .ambientPage()
    }

    private func record() async {
        guard let client = app.client else { return }
        busy = true
        defer { busy = false }
        do {
            let r = try await client.record(programmeId: programme.id)
            message = r.state == .conflict ? "Scheduled with a conflict: \(r.detail ?? "no free tuner at that time")." : "Recording scheduled."
        } catch {
            message = error.localizedDescription
            app.handle(error)
        }
    }

    private func recordSeries() async {
        guard let client = app.client else { return }
        busy = true
        defer { busy = false }
        do {
            let rule = try await client.recordSeries(programmeId: programme.id)
            message = "Recording every episode of \(rule.label)."
        } catch {
            message = error.localizedDescription
            app.handle(error)
        }
    }
}

// MARK: - Recordings

struct RecordingsView: View {
    @Environment(AppModel.self) private var app
    @State private var recordings = Loadable<[Recording]>()
    @State private var rules = Loadable<[RecordingRule]>()

    private func group(_ states: [RecordingState]) -> [Recording] {
        (recordings.value ?? []).filter { states.contains($0.state) }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(16, tv: 28)) {
                if recordings.value == nil, recordings.error == nil {
                    Spinner()
                } else if let e = recordings.error, recordings.value == nil {
                    ErrorBanner(message: e) { Task { await reload() } }
                } else {
                    section("Recording and upcoming", group([.recording, .scheduled, .conflict]))
                    section("Recorded", group([.recorded]))
                    section("Failed or cancelled", group([.failed, .cancelled, .other]))
                    if (recordings.value ?? []).isEmpty {
                        ErrorBanner(message: "No recordings yet. Open the guide, pick a programme and choose Record.")
                    }
                    if let rs = rules.value, !rs.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            SectionTitle("Series rules")
                            ForEach(rs) { rule in
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(rule.label).bodyText(Metrics.pick(15, tv: 24), weight: 600).foregroundStyle(Palette.text).lineLimit(1)
                                        Text(rule.newOnly ? "New episodes only" : "All episodes").bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
                                    }
                                    Spacer()
                                    Button { Task { await deleteRule(rule) } } label: { Image(systemName: "trash") }
                                        .buttonStyle(SecondaryButtonStyle())
                                        .accessibilityLabel("Delete rule \(rule.label)")
                                }
                                .padding(Metrics.pick(8, tv: 14))
                                .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
                            }
                        }
                    }
                }
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 8)
            .padding(.bottom, 40)
        }
        .task(id: app.refreshToken) { await reload() }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
    }

    @ViewBuilder
    private func section(_ title: String, _ items: [Recording]) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                SectionTitle(title)
                ForEach(items) { r in
                    HStack(spacing: Metrics.pick(8, tv: 16)) {
                        Button {
                            if r.isPlayable, let id = r.titleId { app.play(id) }
                        } label: { RecordingRow(recording: r) }
                        .buttonStyle(FocusRingStyle(radius: 14))
                        .disabled(!r.isPlayable)
                        Button { Task { await delete(r) } } label: { Image(systemName: "trash") }
                            .buttonStyle(SecondaryButtonStyle())
                            .accessibilityLabel(r.state == .recorded ? "Delete recording \(r.title)" : "Cancel recording \(r.title)")
                    }
                }
            }
        }
    }

    private func reload() async {
        await recordings.run(app: app) { try await $0.recordings() }
        await rules.run(app: app) { try await $0.rules() }
    }

    private func delete(_ r: Recording) async {
        guard let client = app.client else { return }
        do {
            try await client.deleteRecording(id: r.id)
            await reload()
        } catch {
            app.notice = error.localizedDescription
            app.handle(error)
        }
    }

    private func deleteRule(_ r: RecordingRule) async {
        guard let client = app.client else { return }
        do {
            try await client.deleteRule(id: r.id)
            await reload()
        } catch {
            app.notice = error.localizedDescription
            app.handle(error)
        }
    }
}

private struct RecordingRow: View {
    let recording: Recording

    private var stateColor: Color {
        switch recording.state {
        case .recording: return Color(hex: "#F87171")
        case .conflict, .failed: return Color(hex: "#F0B35A")
        default: return Palette.muted
        }
    }

    var body: some View {
        HStack(spacing: Metrics.pick(12, tv: 24)) {
            VStack(alignment: .leading, spacing: 3) {
                Text(recording.title).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(1)
                if let s = recording.subtitle { Text(s).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft).lineLimit(1) }
                HStack(spacing: 6) {
                    Text(recording.channelName)
                    if let d = recording.startDate { Text(d.formatted(date: .abbreviated, time: .shortened)) }
                }
                .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                .foregroundStyle(Palette.muted)
                if let detail = recording.detail, !detail.isEmpty {
                    Text(detail).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(stateColor).lineLimit(2)
                }
            }
            Spacer(minLength: 4)
            Text(recording.state.label).bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .caption1).foregroundStyle(stateColor)
            if recording.isPlayable { Image(systemName: "play.fill").foregroundStyle(Palette.muted) }
        }
        .padding(Metrics.pick(10, tv: 16))
        .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(recording.title), \(recording.state.label), \(recording.channelName)")
    }
}

/// A channel's health: a tiny bar from red (never starts) to green (always does), with a dot
/// where this channel sits. Easier to read than a colour alone, the same width on every row, and
/// an empty grey bar for a channel not checked yet.
struct HealthDot: View {
    let health: ChannelHealth?

    var body: some View {
        let w: CGFloat = Metrics.pick(24, tv: 38), h: CGFloat = Metrics.pick(4, tv: 6), dot: CGFloat = Metrics.pick(9, tv: 14)
        let checked = (health?.samples ?? 0) > 0
        ZStack(alignment: .leading) {
            Capsule()
                .fill(checked
                    ? AnyShapeStyle(LinearGradient(colors: [Color(red: 1, green: 0.353, blue: 0.306), Color(red: 0.914, green: 0.769, blue: 0.416), Color(red: 0.482, green: 0.847, blue: 0.643)], startPoint: .leading, endPoint: .trailing).opacity(0.6))
                    : AnyShapeStyle(Color.white.opacity(0.16)))
                .frame(width: w, height: h)
            if checked, let hl = health {
                Circle()
                    .fill(Color(hue: hl.hue, saturation: 0.72, brightness: 0.85))
                    .overlay(Circle().stroke(Color(red: 0.043, green: 0.047, blue: 0.063), lineWidth: 2))
                    .frame(width: dot, height: dot)
                    .offset(x: CGFloat(hl.position) * w - dot / 2)
            }
        }
        .frame(width: w, height: dot)
        .accessibilityElement()
        .accessibilityLabel(health.map { $0.samples > 0 ? $0.text : "Not checked yet" } ?? "Not checked yet")
    }
}
