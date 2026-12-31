import SwiftUI
import AVKit
import Combine
import TachyonKit
import Observation
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#endif

// MARK: - Playing

/// Plays a YouTube video the server remuxes into HLS, saving where the profile got to.
@MainActor
@Observable
final class YouTubeController {
    /// Nothing has started after 5 s (then 20 s): `StartNotice`'s words show under the spinner.
    var startNotice: String?
    enum Phase: Equatable {
        case loading
        case playing
        case failed(String)
        /// An admin stopped this stream: their message, and a way back.
        case stopped(String)
        /// The server went away (a restart or an update): the video carries on by itself.
        case restarting
    }

    var phase: Phase = .loading
    /// While `.restarting`: true when the server is only slow to answer (busy), not restarting.
    var serverSlow = false
    var play: YouTubePlay?
    /// Kept through a restart: the title for the card, where it was, whether it's a live stream.
    var title: String?
    var lastSeconds: Double = 0
    var wasLive = false
    let player = AVPlayer()

    @ObservationIgnored private var client: TachyonClient?
    @ObservationIgnored private weak var app: AppModel?
    @ObservationIgnored private var videoId: String?
    @ObservationIgnored private var waitTask: Task<Void, Never>?
    @ObservationIgnored private var cancellables = Set<AnyCancellable>()
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var lastReport = Date.distantPast

    func start(videoId: String, app: AppModel, restart: Bool = false) async {
        guard let client = app.client else { return }
        self.client = client
        self.app = app
        self.videoId = videoId
        phase = .loading
        startNotice = nil
        let began = Date()
        Task { [weak self] in
            while let self, self.videoId == videoId, self.phase == .loading {
                self.startNotice = StartNotice.message(elapsed: Date().timeIntervalSince(began), heavy: false)
                try? await Task.sleep(for: .milliseconds(500))
            }
            self?.startNotice = nil
        }
        PlatformAudio.activate(movie: true)
        // after a server restart: carry on from where it was
        let from = (!wasLive && lastSeconds > 0) ? lastSeconds : nil
        do {
            let p = try await client.youtubePlay(videoId, restart: restart && from == nil, startS: from)
            if Task.isCancelled {
                try? await client.youtubeStop(session: p.id)
                return
            }
            guard let url = client.mediaURL(p.hlsUrl) else {
                try? await client.youtubeStop(session: p.id)
                phase = .failed("The server returned an invalid stream address.")
                return
            }
            play = p
            title = p.video.title
            wasLive = p.live
            let item = AVPlayerItem(url: url)
            #if os(tvOS)
            item.externalMetadata = [Self.meta(.commonIdentifierTitle, p.video.title), Self.meta(.iTunesMetadataTrackSubTitle, p.video.channel ?? "YouTube")]
            #endif
            player.replaceCurrentItem(with: item)
            item.publisher(for: \.status)
                .receive(on: DispatchQueue.main)
                .sink { [weak self] status in
                    Task { @MainActor in
                        if status == .failed { self?.failedOrRestarting(item.error?.localizedDescription ?? "The video could not be played.", streamURL: url) }
                    }
                }
                .store(in: &cancellables)
            NotificationCenter.default.publisher(for: .AVPlayerItemDidPlayToEndTime, object: item)
                .receive(on: DispatchQueue.main)
                .sink { [weak self] _ in Task { @MainActor in self?.report(force: true, ended: true) } }
                .store(in: &cancellables)
            timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 5, preferredTimescale: 1), queue: .main) { [weak self] _ in
                Task { @MainActor in self?.tick() }
            }
            phase = .playing
            player.play()
        } catch {
            if Task.isCancelled { return }
            app.handle(error)
            failedOrRestarting(error.localizedDescription)
        }
    }

    /// Every 5 s: remember where it is, save progress now and then, and notice a stall that may be
    /// the server going away.
    @ObservationIgnored private var stalledTicks = 0
    private func tick() {
        let t = player.currentTime().seconds
        if t.isFinite, t > 0, player.rate > 0, !wasLive { lastSeconds = t }
        report(force: false)
        if phase == .playing, player.timeControlStatus == .waitingToPlayAtSpecifiedRate, t > 0.1 {
            stalledTicks += 1
            if stalledTicks == 2, let client {
                Task { @MainActor in if await client.serverState() == .down { self.serverGone(slow: false) } }
            }
        } else {
            stalledTicks = 0
        }
    }

    /// Something failed: a restart if the server isn't answering, otherwise a real failure.
    private func failedOrRestarting(_ reason: String, streamURL: URL? = nil) {
        let t = player.currentTime().seconds
        if t.isFinite, t > 0, !wasLive { lastSeconds = t }
        guard let client else { phase = .failed(reason); return }
        Task { @MainActor in
            if let streamURL, let text = await client.stoppedMessage(forStream: streamURL) { self.stoppedByAdmin(text); return }
            let state = await client.serverState()
            if state == .up { self.phase = .failed(reason) } else { self.serverGone(slow: state == .slow) }
        }
    }

    /// Hold on "Tachyon is restarting" and check every few seconds; when the server answers, start
    /// the video again where it was (the old session went with the server).
    private func serverGone(slow: Bool) {
        serverSlow = slow
        if phase == .restarting { return }
        if let o = timeObserver { player.removeTimeObserver(o) }
        timeObserver = nil
        cancellables.removeAll()
        player.pause()
        player.replaceCurrentItem(with: nil)
        play = nil
        stalledTicks = 0
        phase = .restarting
        waitTask?.cancel()
        waitTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(3))
                guard let self, let client = self.client, let app = self.app, let id = self.videoId else { return }
                let now = await client.serverState()
                self.serverSlow = now == .slow
                if now == .up {
                    await self.start(videoId: id, app: app)
                    return
                }
            }
        }
    }

    #if os(tvOS)
    private static func meta(_ id: AVMetadataIdentifier, _ value: String) -> AVMetadataItem {
        let m = AVMutableMetadataItem()
        m.identifier = id
        m.value = value as NSString
        m.extendedLanguageTag = "und"
        return m
    }
    #endif

    /// Saves the position every 15 seconds while playing (and when asked).
    private func report(force: Bool, ended: Bool = false) {
        guard let client, let p = play, !p.live else { return }
        let t = player.currentTime().seconds
        guard t.isFinite, t > 0 else { return }
        if !force && (player.rate == 0 || Date().timeIntervalSince(lastReport) < 15) { return }
        lastReport = Date()
        let duration = p.durationMs.map { Double($0) / 1000 }
        let pos = ended ? (duration ?? t) : t
        Task { [weak self] in
            do {
                try await client.youtubeProgress(p.video.id, positionS: pos, durationS: duration)
            } catch let e as ApiError where e.isStreamStopped {
                if case .streamStopped(let text) = e.playbackKind { await MainActor.run { self?.stoppedByAdmin(text) } }
            } catch {}
        }
    }

    /// An admin ended this stream: show their message and let go of the player.
    private func stoppedByAdmin(_ text: String) {
        if case .stopped = phase { return }
        waitTask?.cancel()
        if let o = timeObserver { player.removeTimeObserver(o) }
        timeObserver = nil
        cancellables.removeAll()
        player.pause()
        player.replaceCurrentItem(with: nil)
        play = nil
        phase = .stopped(text)
    }

    func stop() {
        waitTask?.cancel()
        waitTask = nil
        report(force: true)
        if let o = timeObserver { player.removeTimeObserver(o) }
        timeObserver = nil
        cancellables.removeAll()
        player.pause()
        player.replaceCurrentItem(with: nil)
        if let client, let id = play?.id {
            play = nil
            Task.detached { try? await client.youtubeStop(session: id) }
        }
        PlatformAudio.deactivate()
    }
}

struct YouTubePlayerScreen: View {
    @Environment(AppModel.self) private var app
    let videoId: String
    var restart = false
    @State private var controller = YouTubeController()

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            switch controller.phase {
            case .playing:
                #if os(tvOS)
                NativeVideo(player: controller.player, menu: updateVoteMenuItems(app.updateNotice, app: app)).ignoresSafeArea()
                #else
                NativeVideo(player: controller.player).ignoresSafeArea()
                #endif
                #if os(iOS)
                VStack {
                    HStack(alignment: .top) {
                        Button { app.youtubePlaying = nil } label: {
                            Image(systemName: "chevron.down")
                                .font(.system(size: 20, weight: .semibold))
                                .foregroundStyle(.white)
                                .frame(width: 44, height: 44)
                                .background(Color.black.opacity(0.45), in: Circle())
                        }
                        .accessibilityLabel("Close player")
                        VStack(alignment: .leading, spacing: 2) {
                            Text(controller.play?.video.title ?? "").bodyText(15, weight: 600, style: .headline).foregroundStyle(.white).lineLimit(2)
                            if let c = controller.play?.video.channel {
                                Text(c).bodyText(13, style: .footnote).foregroundStyle(Palette.soft)
                            }
                        }
                        .padding(.top, 4)
                        Spacer()
                    }
                    Spacer()
                }
                .padding(12)
                #endif
            case .loading:
                VStack(spacing: Metrics.pick(18, tv: 32)) {
                    ProgressView().controlSize(Metrics.isTV ? .large : .regular).tint(.white)
                    Text("Getting the video from YouTube").bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.soft)
                    if let notice = controller.startNotice { SlowSourceNote(text: notice) }
                }
            case .restarting:
                ServerRestartingCard(live: controller.wasLive, atMs: Int(controller.lastSeconds * 1000), title: controller.title, slow: controller.serverSlow) { app.youtubePlaying = nil }
            case .stopped(let message):
                VStack(spacing: Metrics.pick(18, tv: 32)) {
                    Image(systemName: "stop.circle").font(.system(size: Metrics.pick(32, tv: 56))).foregroundStyle(Palette.muted)
                    Text("Stream stopped").display(Metrics.pick(20, tv: 38), weight: 600).foregroundStyle(Palette.text)
                    Text(message).bodyText(Metrics.pick(15, tv: 26)).foregroundStyle(Palette.soft).multilineTextAlignment(.center)
                    Button("Close") { app.youtubePlaying = nil }
                        .buttonStyle(PrimaryButtonStyle())
                }
                .padding(32)
            case .failed(let message):
                VStack(spacing: Metrics.pick(18, tv: 32)) {
                    Image(systemName: "exclamationmark.triangle").font(.system(size: Metrics.pick(32, tv: 56))).foregroundStyle(Palette.muted)
                    Text(message).bodyText(Metrics.pick(15, tv: 26)).foregroundStyle(Palette.soft).multilineTextAlignment(.center)
                    HStack(spacing: 16) {
                        Button("Try again") { Task { await controller.start(videoId: videoId, app: app) } }
                            .buttonStyle(PrimaryButtonStyle())
                        Button("Close") { app.youtubePlaying = nil }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                }
                .padding(32)
            }
        }
        .overlay(alignment: .top) { RestartNoticeBanner() }
        .task {
            NowWatching.shared.begin(controller.player, title: "YouTube") { app.youtubePlaying = nil }
            await controller.start(videoId: videoId, app: app, restart: restart)
        }
        .onChange(of: controller.play?.video.title) { _, t in
            if let t { NowWatching.shared.retitle(controller.player, t) }
        }
        .onDisappear {
            NowWatching.shared.end(controller.player)
            controller.stop()
            app.refreshToken += 1
        }
    }
}

// MARK: - Cards

struct YouTubeCard: View {
    let item: YouTubeItem
    var width: CGFloat?
    @State private var loaded = false

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(6, tv: 10)) {
            Color.white.opacity(0.06)
                .aspectRatio(16 / 9, contentMode: .fit)
                .overlay { CachedImage(url: URL(string: item.thumbnail), loaded: $loaded) }
                .overlay(alignment: .bottomTrailing) {
                    if let len = item.live ? "LIVE" : YouTubeFormat.duration(item.duration) {
                        Text(len)
                            .bodyText(Metrics.pick(11, tv: 18), weight: 600, style: .caption2)
                            .foregroundStyle(.white)
                            .padding(.horizontal, Metrics.pick(5, tv: 8))
                            .padding(.vertical, Metrics.pick(2, tv: 4))
                            .background(item.live ? Color.red : Color.black.opacity(0.78), in: RoundedRectangle(cornerRadius: 5))
                            .padding(Metrics.pick(6, tv: 10))
                    }
                }
                .overlay(alignment: .bottom) {
                    if item.progress > 0 { ProgressBar(value: item.progress, height: Metrics.pick(3, tv: 5)) }
                }
                .clipShape(RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous))
            Text(item.title)
                .bodyText(Metrics.pick(14, tv: 22), weight: 550, style: .subheadline)
                .foregroundStyle(Palette.ink)
                .lineLimit(2)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
            if !item.meta.isEmpty {
                Text(item.meta)
                    .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                    .foregroundStyle(Palette.ink2)
                    .lineLimit(1)
            }
        }
        .frame(width: width)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([item.title, item.channel, item.live ? "Live" : YouTubeFormat.duration(item.duration)].compactMap { $0 }.joined(separator: ", "))
    }
}

/// A video card that plays when chosen, with the channel one step away.
struct YouTubeCardButton: View {
    @Environment(AppModel.self) private var app
    let item: YouTubeItem
    var width: CGFloat?

    var body: some View {
        Button { app.playYouTube(item.id) } label: { YouTubeCard(item: item, width: width) }
            .buttonStyle(FocusRingStyle(radius: Radius.landscape))
            .contextMenu {
                Button { app.playYouTube(item.id) } label: { Label("Play", systemImage: "play.fill") }
                if item.positionS != nil {
                    Button { app.playYouTube(item.id, restart: true) } label: { Label("Play from the beginning", systemImage: "backward.end.fill") }
                }
                if let c = item.channelId {
                    NavigationLink(value: Route.youtubeChannel(c)) { Label("Go to \(item.channel ?? "channel")", systemImage: "person.crop.square") }
                }
                Button { notInterested(videoId: item.id) } label: { Label("Not interested", systemImage: "hand.thumbsdown") }
                if let c = item.channelId {
                    Button { notInterested(channelId: c) } label: { Label("Don't recommend this channel", systemImage: "nosign") }
                }
            }
    }

    private func notInterested(videoId: String? = nil, channelId: String? = nil) {
        guard let client = app.client else { return }
        Task {
            try? await client.youtubeNotInterested(videoId: videoId, channelId: channelId)
            app.refreshToken += 1
        }
    }
}

struct YouTubeGrid: View {
    let items: [YouTubeItem]

    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: Metrics.pick(300, pad: 260, tv: 400)), spacing: Metrics.pick(16, tv: 40), alignment: .top)]
    }

    var body: some View {
        LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(22, tv: 48)) {
            ForEach(items) { YouTubeCardButton(item: $0) }
        }
    }
}

// MARK: - The YouTube section

private enum YouTubeTab: Hashable {
    case home
    case feed(YouTubeFeed)
}

struct YouTubeView: View {
    @Environment(AppModel.self) private var app
    @State private var tab: YouTubeTab = .home
    @State private var search = ""
    @State private var query = ""
    @State private var home = Loadable<YouTubeHome>()
    @State private var list = Loadable<[YouTubeItem]>()

    private var status: YouTubeStatus { app.youtubeStatus ?? .disabled }

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                ScreenTitle("YouTube", subtitle: status.account == "server" ? "Using the server's YouTube account" : nil)
                if !status.available {
                    gate.padding(.horizontal, Metrics.gutter)
                } else {
                    searchField.padding(.horizontal, Metrics.gutter)
                    if query.isEmpty {
                        ChipBar(options: tabs, selection: $tab)
                    } else {
                        Button { search = ""; query = "" } label: { Chip(label: "“\(query)” ✕", selected: true) }
                            .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                            .padding(.horizontal, Metrics.gutter)
                    }
                    VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) { content }
                        .padding(.horizontal, Metrics.gutter)
                }
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .loadTask(id: "\(tab)|\(query)|\(app.refreshToken)|\(status.available)") { await load() }
        #if os(iOS)
        .refreshable { await load() }
        #endif
    }

    private var tabs: [(YouTubeTab, String)] {
        var t: [(YouTubeTab, String)] = [(.home, "Home")]
        if status.account != nil { t += YouTubeFeed.allCases.map { (.feed($0), $0.label) } }
        return t
    }

    private func load() async {
        guard status.available else { return }
        if !query.isEmpty {
            list.value = nil
            await list.run(app: app) { try await $0.youtubeSearch(query) }
        } else if case .feed(let f) = tab {
            list.value = nil
            await list.run(app: app) { try await $0.youtubeFeed(f) }
        } else {
            await home.run(app: app) { try await $0.youtubeHome() }
        }
    }

    @ViewBuilder
    private var content: some View {
        if query.isEmpty, tab == .home {
            if let h = home.value {
                if !h.continue.isEmpty {
                    SectionTitle("Continue watching")
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                            ForEach(h.continue) { YouTubeCardButton(item: $0, width: Metrics.pick(240, pad: 280, tv: 400)) }
                        }
                        .padding(.vertical, Metrics.pick(4, tv: 20))
                    }
                }
                if h.account != nil {
                    SectionTitle("Subscriptions")
                    section(h.subscriptions, limit: 12)
                }
                SectionTitle("Recommended")
                if h.recommendedBy == "tachyon" {
                    Text("Picked by Tachyon from what you watch. Long-press a video to say you're not interested.")
                        .bodyText(Metrics.pick(13, tv: 20))
                        .foregroundStyle(Palette.muted)
                }
                section(h.recommended, limit: 40)
            } else if let e = home.error {
                ErrorBanner(message: e) { Task { await load() } }
            } else {
                Spinner()
            }
        } else if let items = list.value {
            if items.isEmpty {
                ErrorBanner(message: query.isEmpty ? "Nothing here yet." : "No YouTube videos found for “\(query)”.")
            } else {
                YouTubeGrid(items: items)
            }
        } else if let e = list.error {
            ErrorBanner(message: e) { Task { await load() } }
        } else {
            Spinner()
        }
    }

    @ViewBuilder
    private func section(_ s: YouTubeSection, limit: Int) -> some View {
        if let e = s.error {
            ErrorBanner(message: e)
        } else if s.items.isEmpty {
            Text("Nothing here yet.").bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.muted)
        } else {
            YouTubeGrid(items: Array(s.items.prefix(limit)))
        }
    }

    private var searchField: some View {
        HStack(spacing: 12) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.muted).accessibilityHidden(true)
            TextField("Search YouTube", text: $search)
                .bodyText(Metrics.pick(16, tv: 26))
                .foregroundStyle(Palette.text)
                #if os(iOS)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                #endif
                .onSubmit { query = search.trimmingCharacters(in: .whitespacesAndNewlines) }
                .accessibilityLabel("Search YouTube")
        }
        .padding(.horizontal, Metrics.pick(14, tv: 24))
        .padding(.vertical, Metrics.pick(10, tv: 16))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 18), style: .continuous), weight: .thin)
        .frame(maxWidth: Metrics.isTV ? 1100 : .infinity, alignment: .leading)
    }

    @ViewBuilder
    private var gate: some View {
        if status.restricted {
            ErrorBanner(message: "YouTube isn't available on this profile.")
        } else {
            VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 22)) {
                Text("Sign in to YouTube to watch it here with your own subscriptions, Watch later and history.")
                    .bodyText(Metrics.pick(15, tv: 24))
                    .foregroundStyle(Palette.soft)
                YouTubeSignInRows()
            }
            .padding(Metrics.pick(16, tv: 28))
            .frame(maxWidth: 900, alignment: .leading)
            .glassSurface(shape: RoundedRectangle(cornerRadius: Radius.panel, style: .continuous), weight: .thick)
        }
    }
}

// MARK: - Channel

struct YouTubeChannelView: View {
    @Environment(AppModel.self) private var app
    let id: String
    @State private var page = Loadable<YouTubeChannelPage>()
    @State private var avatarLoaded = false

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                HStack(spacing: 0) {
                    if let a = page.value?.channel?.avatar {
                        CachedImage(url: URL(string: a), loaded: $avatarLoaded)
                            .frame(width: Metrics.pick(64, tv: 110), height: Metrics.pick(64, tv: 110))
                            .clipShape(Circle())
                            .padding(.leading, Metrics.gutter)
                    }
                    ScreenTitle(page.value?.channel?.name ?? page.value?.title ?? "Channel")
                }
                Group {
                    if let p = page.value {
                        YouTubeGrid(items: p.items)
                    } else if let e = page.error {
                        ErrorBanner(message: e) { Task { await page.run(app: app) { try await $0.youtubeChannel(id) } } }
                    } else {
                        Spinner()
                    }
                }
                .padding(.horizontal, Metrics.gutter)
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .task(id: id) { await page.run(app: app) { try await $0.youtubeChannel(id) } }
    }
}

// MARK: - Signing in

/// YouTube in Settings (and on the YouTube page before signing in). Phones and Macs can paste or
/// open a cookies file; Apple TV points to a device that can.
struct YouTubeSignInRows: View {
    @Environment(AppModel.self) private var app
    @State private var text = ""
    @State private var busy = false
    @State private var message: String?
    @State private var importing = false
    @State private var replacing = false

    private var status: YouTubeStatus { app.youtubeStatus ?? .disabled }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            Text(line).bodyText(Metrics.pick(14, tv: 24)).foregroundStyle(Palette.soft)
            if let e = status.error {
                Text(e).bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(.orange)
            }
            if status.signedIn && !replacing {
                Toggle(isOn: Binding(get: { status.markWatched }, set: { on in Task { await act { try await $0.youtubeMarkWatched(on) } } })) {
                    Text("Add what I watch here to my YouTube history")
                }
                .bodyText(Metrics.pick(14, tv: 24), style: .subheadline)
                HStack(spacing: 12) {
                    #if !os(tvOS)
                    Button("Replace cookies") { replacing = true }.buttonStyle(SecondaryButtonStyle())
                    #endif
                    Button("Sign out of YouTube") { Task { await act { try await $0.youtubeSignOut() } } }
                        .buttonStyle(SecondaryButtonStyle())
                }
            } else {
                form
            }
            if let message {
                Text(message).bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(.orange)
            }
        }
    }

    private var line: String {
        switch status.account {
        case "profile": return "Signed in to YouTube with your own account."
        case "server": return "Using this server's YouTube account. Sign in with your own to see your subscriptions and history."
        default: return "Not signed in to YouTube."
        }
    }

    @ViewBuilder
    private var form: some View {
        #if os(tvOS)
        Text("To sign in, open Tachyon on your phone, computer or the web, go to Settings › YouTube and add your YouTube cookies. This Apple TV picks the sign-in up for this profile.")
            .bodyText(22)
            .foregroundStyle(Palette.muted)
        Button("Check again") { Task { await app.loadYouTubeStatus() } }.buttonStyle(SecondaryButtonStyle())
        #else
        VStack(alignment: .leading, spacing: 6) {
            Text("1. On a computer, open a private window, go to youtube.com and sign in (a spare Google account is safest: YouTube can flag accounts used this way).")
            Text("2. Export the youtube.com cookies with a cookies.txt extension, or as JSON with Cookie-Editor.")
            Text("3. Close the private window without signing out, then paste or open the file here.")
        }
        .bodyText(13, style: .footnote)
        .foregroundStyle(Palette.muted)
        TextEditor(text: $text)
            .font(.system(size: 12, design: .monospaced))
            .frame(minHeight: 90, maxHeight: 160)
            .scrollContentBackground(.hidden)
            .padding(8)
            .background(Color.black.opacity(0.25), in: RoundedRectangle(cornerRadius: 10))
            .accessibilityLabel("YouTube cookies")
        HStack(spacing: 12) {
            Button(busy ? "Checking with YouTube…" : "Sign in") { Task { await signIn() } }
                .buttonStyle(PrimaryButtonStyle())
                .disabled(busy || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            #if os(iOS)
            Button("Paste") { if let s = UIPasteboard.general.string { text = s } }.buttonStyle(SecondaryButtonStyle())
            #endif
            Button("Open file") { importing = true }.buttonStyle(SecondaryButtonStyle())
            if replacing { Button("Cancel") { replacing = false; text = "" }.buttonStyle(SecondaryButtonStyle()) }
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.plainText, .json, .data]) { result in
            guard case .success(let url) = result else { return }
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            if let d = try? Data(contentsOf: url), d.count < 200_000, let s = String(data: d, encoding: .utf8) { text = s }
        }
        #endif
    }

    private func signIn() async {
        busy = true
        defer { busy = false }
        await act { try await $0.youtubeSignIn(cookies: text) }
        if message == nil {
            text = ""
            replacing = false
        }
    }

    private func act(_ op: (TachyonClient) async throws -> YouTubeStatus) async {
        guard let client = app.client else { return }
        message = nil
        do {
            app.youtubeStatus = try await op(client)
            app.refreshToken += 1
        } catch {
            message = error.localizedDescription
            app.handle(error)
        }
    }
}
