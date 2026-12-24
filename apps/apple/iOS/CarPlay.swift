#if os(iOS)
import AVFoundation
import CarPlay
import CoreLocation
import Observation
import TachyonKit

/// CarPlay: films, shows and Live TV with video, plus music and audiobooks.
///
/// Two ways the picture reaches the car:
/// - **Video in the car** (iOS 26.4+, the App Store build, CarPlay audio entitlement; switched on
///   in Settings › CarPlay while it's being tried out): list rows carry a video playback
///   configuration and the player allows AirPlay video, so in a car that supports it the system
///   shows the picture on the car's screen when parked. Off, films and Live TV play as sound with
///   Now Playing. Every tap, start and failure is kept in `CarPlayLog`. The separate CarPlay video entitlement is not used: with it the CarPlay
///   screen stayed blank.
/// - **The car's own window** (the TrollStore/jailbreak build, signed with the navigation
///   entitlement as well): CarPlay hands the app a window, and the picture is drawn straight into it
///   in any car. It stops drawing while the car is moving (the sound carries on).
///
/// Playback started from the car runs here, not in the phone's player screen, so it works with the
/// phone locked in a pocket.
/// What happened in the car, kept on the phone (Settings › CarPlay) so a problem can be seen
/// after the drive: the last 40 events.
enum CarPlayLog {
    static let key = "carplay.log"
    /// Settings › CarPlay: ask the car to show films and Live TV as video.
    static let videoKey = "carplay.video"

    static var videoOn: Bool { UserDefaults.standard.bool(forKey: videoKey) }

    static func add(_ line: String) {
        let f = DateFormatter()
        f.dateFormat = "d MMM HH:mm:ss"
        var all = UserDefaults.standard.stringArray(forKey: key) ?? []
        all.append("\(f.string(from: Date()))  \(line)")
        UserDefaults.standard.set(Array(all.suffix(40)), forKey: key)
    }

    static var lines: [String] { UserDefaults.standard.stringArray(forKey: key) ?? [] }
    static func clear() { UserDefaults.standard.removeObject(forKey: key) }
}

@MainActor
final class CarPlaySceneDelegate: UIResponder, CPTemplateApplicationSceneDelegate, CPSessionConfigurationDelegate {
    private var interface: CPInterfaceController?
    private var window: CPWindow?
    private var loads: [Task<Void, Never>] = []
    private var session: CPSessionConfiguration?

    // MARK: Connecting

    func templateApplicationScene(_ scene: CPTemplateApplicationScene, didConnect interfaceController: CPInterfaceController) {
        connect(interfaceController, window: nil)
    }

    /// Only for apps signed with the navigation entitlement: the TrollStore build.
    func templateApplicationScene(_ scene: CPTemplateApplicationScene, didConnect interfaceController: CPInterfaceController, to window: CPWindow) {
        connect(interfaceController, window: window)
    }

    func templateApplicationScene(_ scene: CPTemplateApplicationScene, didDisconnectInterfaceController interfaceController: CPInterfaceController) {
        disconnect()
    }

    func templateApplicationScene(_ scene: CPTemplateApplicationScene, didDisconnect interfaceController: CPInterfaceController, from window: CPWindow) {
        disconnect()
    }

    private func connect(_ ic: CPInterfaceController, window: CPWindow?) {
        interface = ic
        self.window = window
        let config = CPSessionConfiguration(delegate: self)
        session = config
        var video = "unknown"
        if #available(iOS 26.4, *) { video = config.supportsVideoPlayback ? "yes" : "no" }
        CarPlayLog.add("Connected (car's window: \(window == nil ? "no" : "yes"), car supports video: \(video), video rows: \(CarPlayLog.videoOn ? "on" : "off"))")
        let watch = listTemplate(title: "Watch", symbol: "play.rectangle")
        let live = listTemplate(title: "Live TV", symbol: "tv")
        let music = listTemplate(title: "Music", symbol: "music.note")
        let books = listTemplate(title: "Audiobooks", symbol: "headphones")
        loads = [
            Task { await self.fill(watch) { try await self.watchSections($0, $1) } },
            Task { await self.fill(live) { try await self.liveSections($0, $1) } },
            Task { await self.fill(music) { try await self.musicSections($0, $1) } },
            Task { await self.fill(books) { try await self.bookSections($0, $1) } },
        ]
        if let window {
            // The car's window shows the picture; the lists open over it from a Browse button.
            window.rootViewController = CarVideoController()
            let map = CPMapTemplate()
            let browse = CPListTemplate(title: "Tachyon", sections: [CPListSection(items: [
                pushItem("Watch", "play.rectangle", watch),
                pushItem("Live TV", "tv", live),
                pushItem("Music", "music.note", music),
                pushItem("Audiobooks", "headphones", books),
            ])])
            map.leadingNavigationBarButtons = [CPBarButton(title: "Browse") { [weak self] _ in
                self?.interface?.pushTemplate(browse, animated: true, completion: nil)
            }]
            map.mapButtons = mapButtons()
            ic.setRootTemplate(map, animated: false, completion: nil)
        } else {
            ic.setRootTemplate(CPTabBarTemplate(templates: [watch, live, music, books]), animated: false, completion: nil)
        }
    }

    private func disconnect() {
        loads.forEach { $0.cancel() }
        loads = []
        interface = nil
        window = nil
    }

    // MARK: Templates

    private func listTemplate(title: String, symbol: String) -> CPListTemplate {
        let t = CPListTemplate(title: title, sections: [])
        t.tabTitle = title
        t.tabImage = UIImage(systemName: symbol)
        t.emptyViewTitleVariants = ["Loading…"]
        return t
    }

    private func pushItem(_ title: String, _ symbol: String, _ template: CPListTemplate) -> CPListItem {
        let item = CPListItem(text: title, detailText: nil, image: UIImage(systemName: symbol))
        item.accessoryType = .disclosureIndicator
        item.handler = { [weak self] _, done in
            self?.interface?.pushTemplate(template, animated: true, completion: nil)
            done()
        }
        return item
    }

    /// Back and forward 10 seconds, play/pause and stop, on the map screen of the window build.
    private func mapButtons() -> [CPMapButton] {
        func button(_ symbol: String, _ action: @escaping () -> Void) -> CPMapButton {
            let b = CPMapButton { _ in action() }
            b.image = UIImage(systemName: symbol)
            return b
        }
        return [
            button("gobackward.10") { CarPlayback.shared.skip(-10) },
            button("playpause.fill") { CarPlayback.shared.togglePlay() },
            button("goforward.10") { CarPlayback.shared.skip(10) },
            button("stop.fill") { CarPlayback.shared.stop() },
        ]
    }

    /// Fills a list once the app is signed in, then loads its pictures.
    private func fill(_ t: CPListTemplate, _ build: (AppModel, TachyonClient) async throws -> ([CPListSection], [(CPListItem, String?)])) async {
        guard let ready = await readyClient() else {
            t.emptyViewTitleVariants = ["Sign in to Tachyon on your iPhone"]
            t.updateSections([])
            return
        }
        do {
            let (sections, images) = try await build(ready.0, ready.1)
            t.emptyViewTitleVariants = ["Nothing here yet"]
            t.updateSections(sections)
            await loadImages(images, client: ready.1)
        } catch {
            t.emptyViewTitleVariants = ["Couldn't reach your Tachyon server"]
            t.updateSections([])
        }
    }

    // MARK: Watch (films and shows)

    private func watchSections(_ app: AppModel, _ client: TachyonClient) async throws -> ([CPListSection], [(CPListItem, String?)]) {
        let home = try await client.home()
        var sections: [CPListSection] = []
        var images: [(CPListItem, String?)] = []
        for row in home.rows.prefix(4) {
            let items = row.items.filter(\.playable).prefix(12).map { card -> CPListItem in
                let item = CPListItem(text: card.title, detailText: card.meta.isEmpty ? nil : card.meta, image: UIImage(systemName: "film"))
                setVideo(item)
                item.handler = { [weak self] _, done in
                    CarPlayLog.add("Tapped \(card.title)")
                    Task { @MainActor in
                        // Now Playing at once (starting a film can take a few seconds), then any problem as an alert
                        self?.afterVideoStarts()
                        done()
                        let problem = await CarPlayback.shared.playTitle(card.id, app: app)
                        CarPlayLog.add(problem.map { "\(card.title): \($0)" } ?? "\(card.title): playing")
                        if let problem { self?.alert(problem) }
                    }
                }
                images.append((item, card.art.thumb ?? card.art.backdrop ?? card.art.poster))
                return item
            }
            if !items.isEmpty { sections.append(CPListSection(items: Array(items), header: row.title, sectionIndexTitle: nil)) }
        }
        return (sections, images)
    }

    // MARK: Live TV

    private func liveSections(_ app: AppModel, _ client: TachyonClient) async throws -> ([CPListSection], [(CPListItem, String?)]) {
        let chans = try await client.channels(ChannelFilter(), offset: 0, limit: 80).items
        var images: [(CPListItem, String?)] = []
        func item(_ c: Channel) -> CPListItem {
            let i = CPListItem(text: "\(c.number)  \(c.name)", detailText: c.now?.title ?? c.tunerName, image: UIImage(systemName: "tv"))
            setVideo(i)
            i.handler = { [weak self] _, done in
                CarPlayLog.add("Tapped channel \(c.name)")
                Task { @MainActor in
                    self?.afterVideoStarts()
                    done()
                    let problem = await CarPlayback.shared.playChannel(c.id, app: app)
                    CarPlayLog.add(problem.map { "\(c.name): \($0)" } ?? "\(c.name): playing")
                    if let problem { self?.alert(problem) }
                }
            }
            images.append((i, c.logo))
            return i
        }
        let favourites = chans.filter(\.favourite).map(item)
        let others = chans.filter { !$0.favourite }.map(item)
        var sections: [CPListSection] = []
        if !favourites.isEmpty { sections.append(CPListSection(items: favourites, header: "Favourites", sectionIndexTitle: nil)) }
        if !others.isEmpty { sections.append(CPListSection(items: others, header: "Channels", sectionIndexTitle: nil)) }
        return (sections, images)
    }

    // MARK: Music and audiobooks

    private func musicSections(_ app: AppModel, _ client: TachyonClient) async throws -> ([CPListSection], [(CPListItem, String?)]) {
        var top: [CPListItem] = []
        if let lib = app.libraries(of: .music).first {
            let shuffle = CPListItem(text: "Shuffle all", detailText: lib.name, image: UIImage(systemName: "shuffle"))
            shuffle.handler = { [weak self] _, done in
                Task { @MainActor in
                    CarPlayback.shared.stop()
                    await app.playMusic(MusicQueueRequest(libraryId: lib.id, shuffle: true, limit: 200))
                    self?.showNowPlaying()
                    done()
                }
            }
            top.append(shuffle)
        }
        let albums = try await client.albums(sort: "added", limit: 30).items
        let items = albums.map { album -> CPListItem in
            let item = CPListItem(text: album.title, detailText: album.artist, image: UIImage(systemName: "square.stack"))
            item.handler = { [weak self] _, done in
                Task { @MainActor in
                    CarPlayback.shared.stop()
                    await app.playMusic(MusicQueueRequest(albumId: album.id))
                    self?.showNowPlaying()
                    done()
                }
            }
            return item
        }
        let lists = ((try? await client.musicPlaylists()) ?? []).filter { $0.trackCount > 0 }.prefix(30).map { p -> CPListItem in
            let item = CPListItem(text: p.name, detailText: PlaylistLogic.countText(p.trackCount), image: UIImage(systemName: "music.note.list"))
            item.handler = { [weak self] _, done in
                Task { @MainActor in
                    CarPlayback.shared.stop()
                    await app.playMusic(MusicQueueRequest(playlistId: p.id))
                    self?.showNowPlaying()
                    done()
                }
            }
            return item
        }
        var sections: [CPListSection] = []
        if !top.isEmpty { sections.append(CPListSection(items: top)) }
        if !lists.isEmpty { sections.append(CPListSection(items: Array(lists), header: "Playlists", sectionIndexTitle: nil)) }
        if !items.isEmpty { sections.append(CPListSection(items: items, header: "Recently added", sectionIndexTitle: nil)) }
        return (sections, Array(zip(items, albums.map { $0.art.poster ?? $0.art.thumb })))
    }

    private func bookSections(_ app: AppModel, _ client: TachyonClient) async throws -> ([CPListSection], [(CPListItem, String?)]) {
        let going = ((try? await client.continueBooks()) ?? []).filter { $0.kind == .audiobook }
        let added = try await client.books(kind: .audiobook, sort: "added", limit: 30).items
            .filter { b in !going.contains { $0.id == b.id } }
        func item(_ b: BookCard) -> CPListItem {
            let i = CPListItem(text: b.title, detailText: b.author, image: UIImage(systemName: "book.closed"))
            i.handler = { [weak self] _, done in
                Task { @MainActor in
                    if let d = try? await client.book(id: b.id) {
                        CarPlayback.shared.stop()
                        await app.openAudiobook(d)
                        self?.showNowPlaying()
                    }
                    done()
                }
            }
            return i
        }
        let goingItems = going.map(item)
        let addedItems = added.map(item)
        var sections: [CPListSection] = []
        if !goingItems.isEmpty { sections.append(CPListSection(items: goingItems, header: "Continue listening", sectionIndexTitle: nil)) }
        if !addedItems.isEmpty { sections.append(CPListSection(items: addedItems, header: "Recently added", sectionIndexTitle: nil)) }
        return (sections, Array(zip(goingItems + addedItems, (going + added).map { $0.art.poster })))
    }

    // MARK: Helpers

    /// Rows that play as video where the car allows it (iOS 26.4+: CarPlay shows the picture, sent
    /// over AirPlay, when the car supports video and is parked), as audio otherwise. This needs only
    /// the CarPlay audio entitlement.
    private func setVideo(_ item: CPListItem) {
        guard CarPlayLog.videoOn else { return }
        if #available(iOS 26.4, *) {
            item.playbackConfiguration = CPPlaybackConfiguration(
                preferredPresentation: .video,
                playbackAction: .play,
                elapsedTime: .zero,
                duration: .zero
            )
        }
    }

    private func afterVideoStarts() {
        if window != nil {
            // the window build: back to the picture
            interface?.popToRootTemplate(animated: true, completion: nil)
        } else {
            showNowPlaying()
        }
    }

    /// A problem starting something, on the car's screen.
    private func alert(_ message: String) {
        guard let interface else { return }
        if interface.presentedTemplate != nil { interface.dismissTemplate(animated: false, completion: nil) }
        let a = CPAlertTemplate(titleVariants: [message], actions: [CPAlertAction(title: "OK", style: .cancel) { [weak self] _ in
            self?.interface?.dismissTemplate(animated: true, completion: nil)
            if self?.interface?.topTemplate === CPNowPlayingTemplate.shared { self?.interface?.popTemplate(animated: true, completion: nil) }
        }])
        interface.presentTemplate(a, animated: true, completion: nil)
    }

    private func showNowPlaying() {
        guard let interface, interface.topTemplate !== CPNowPlayingTemplate.shared else { return }
        interface.pushTemplate(CPNowPlayingTemplate.shared, animated: true, completion: nil)
    }

    /// The phone app's model once it is signed in (CarPlay can start the app without its window).
    private func readyClient() async -> (AppModel, TachyonClient)? {
        guard let app = AppModel.current else { return nil }
        if app.phase == .launching { await app.bootstrap() }
        app.pickLastProfileForCarPlay()
        var waited = 0
        while app.phase != .ready, waited < 40 {
            try? await Task.sleep(nanoseconds: 250_000_000)
            waited += 1
        }
        guard app.phase == .ready, !app.offlineOnly, let client = app.client else { return nil }
        return (app, client)
    }

    private func loadImages(_ pairs: [(CPListItem, String?)], client: TachyonClient) async {
        for (item, raw) in pairs {
            if Task.isCancelled { return }
            guard let url = client.mediaURL(raw, width: 240), let data = await ImageCache.shared.data(for: url),
                  let image = UIImage(data: data) else { continue }
            item.setImage(image)
        }
    }
}

// MARK: - Playback started from the car

/// Films and channels started from CarPlay: their own controllers, so they play with the phone
/// locked (the phone's player screens start theirs only while they are on screen).
@MainActor
final class CarPlayback {
    static let shared = CarPlayback()
    private var vod: PlaybackController?
    private var live: LiveController?

    private var player: AVPlayer? { vod?.player ?? live?.player }

    /// Starts a film or episode; a message for the car when it can't. With video on (Settings ›
    /// CarPlay) the car's screen is offered as a video route; if that fails, it plays as sound.
    func playTitle(_ id: String, app: AppModel, video: Bool = CarPlayLog.videoOn) async -> String? {
        stop()
        app.music.pause()
        app.audiobook.pause()
        let c = PlaybackController()
        c.allowsExternalPlayback = video
        Self.route(c.player, video: video)
        vod = c
        NowWatching.shared.begin(c.player, title: "") { [weak self] in self?.stop() }
        await c.start(titleId: id, app: app)
        NowWatching.shared.retitle(c.player, c.title)
        var problem: String?
        switch c.phase {
        case .failed(let m), .unsupported(let m), .unavailable(let m), .stopped(let m):
            CarPlayLog.add("Failed (video \(video ? "on" : "off")): \(Self.describe(c.player, m))")
            problem = "Couldn't play this: \(m)"
        default:
            problem = await started(c.player, video: video)
        }
        guard let problem else { return nil }
        stop()
        if video, problem.hasPrefix("Couldn't play") {
            CarPlayLog.add("Trying again as sound")
            return await playTitle(id, app: app, video: false)
        }
        return problem
    }

    /// Tunes a channel; a message for the car when it can't (falls back to sound like films).
    func playChannel(_ id: String, app: AppModel, video: Bool = CarPlayLog.videoOn) async -> String? {
        stop()
        app.music.pause()
        app.audiobook.pause()
        let c = LiveController()
        Self.route(c.player, video: video)
        live = c
        NowWatching.shared.begin(c.player, title: "Live TV") { [weak self] in self?.stop() }
        await c.start(channelId: id, app: app)
        NowWatching.shared.retitle(c.player, c.session?.channel.name ?? "Live TV")
        var problem: String?
        if case .failed(let m) = c.phase {
            CarPlayLog.add("Failed (video \(video ? "on" : "off")): \(Self.describe(c.player, m))")
            problem = "Couldn't tune this channel: \(m)"
        } else {
            problem = await started(c.player, video: video)
        }
        guard let problem else { return nil }
        stop()
        if video {
            CarPlayLog.add("Trying again as sound")
            return await playChannel(id, app: app, video: false)
        }
        return problem
    }

    /// Sound only, or the car's screen offered as an AirPlay video route too.
    private static func route(_ p: AVPlayer, video: Bool) {
        p.allowsExternalPlayback = video
        p.usesExternalPlaybackWhileExternalScreenIsActive = video
    }

    /// What went wrong, for the CarPlay log: the error's domain and code (and the one under it),
    /// whether the picture was going to an external screen, and the stream's last error.
    private static func describe(_ p: AVPlayer, _ message: String) -> String {
        var parts = [message]
        if let e = p.currentItem?.error as NSError? {
            parts.append("\(e.domain) \(e.code)")
            if let u = e.userInfo[NSUnderlyingErrorKey] as? NSError { parts.append("under: \(u.domain) \(u.code)") }
        }
        parts.append("external \(p.isExternalPlaybackActive ? "yes" : "no")")
        if let ev = p.currentItem?.errorLog()?.events.last {
            parts.append("stream: \(ev.errorStatusCode) \(ev.errorDomain) \(ev.errorComment ?? "")")
        }
        return parts.joined(separator: " · ")
    }

    /// Waits up to 25 seconds for sound; a message if the stream failed or never started.
    private func started(_ p: AVPlayer, video: Bool) async -> String? {
        if p.timeControlStatus == .paused, p.currentItem != nil { p.play() }
        for _ in 0..<50 {
            if p.timeControlStatus == .playing {
                CarPlayLog.add("Playing (video \(video ? "on" : "off"), external \(p.isExternalPlaybackActive ? "yes" : "no"))")
                return nil
            }
            if p.currentItem?.status == .failed {
                let m = p.currentItem?.error?.localizedDescription ?? "the stream failed"
                CarPlayLog.add("Failed (video \(video ? "on" : "off")): \(Self.describe(p, m))")
                return "Couldn't play this: \(m)"
            }
            try? await Task.sleep(nanoseconds: 500_000_000)
            // replaced or stopped meanwhile
            if player !== p { return nil }
        }
        return p.timeControlStatus == .playing ? nil : "It's taking a long time to start. Check your phone has signal."
    }

    func togglePlay() {
        guard let p = player ?? NowWatching.shared.player else { return }
        if p.timeControlStatus == .paused { p.play() } else { p.pause() }
    }

    func skip(_ seconds: Double) {
        guard let p = player ?? NowWatching.shared.player else { return }
        let t = CMTimeAdd(p.currentTime(), CMTime(seconds: seconds, preferredTimescale: 600))
        p.seek(to: CMTimeMaximum(t, .zero))
    }

    func stop() {
        if let v = vod {
            NowWatching.shared.end(v.player)
            v.stop()
        }
        if let l = live {
            NowWatching.shared.end(l.player)
            l.stop()
        }
        vod = nil
        live = nil
    }
}

// MARK: - The car's window (TrollStore/jailbreak build)

/// Draws whatever is playing (`NowWatching`) on the car's screen. While the car moves faster than
/// walking pace the picture is hidden and the sound carries on.
@MainActor
final class CarVideoController: UIViewController, CLLocationManagerDelegate {
    private final class LayerView: UIView {
        override class var layerClass: AnyClass { AVPlayerLayer.self }
        var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
    }

    private let video = LayerView()
    private let message = UILabel()
    private let location = CLLocationManager()
    private var moving = false

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        video.frame = view.bounds
        video.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        video.playerLayer.videoGravity = .resizeAspect
        view.addSubview(video)
        message.textColor = .white
        message.font = .preferredFont(forTextStyle: .headline)
        message.numberOfLines = 0
        message.textAlignment = .center
        message.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(message)
        NSLayoutConstraint.activate([
            message.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            message.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            message.widthAnchor.constraint(lessThanOrEqualTo: view.widthAnchor, multiplier: 0.8),
        ])
        location.delegate = self
        location.requestWhenInUseAuthorization()
        location.startUpdatingLocation()
        observe()
    }

    private func observe() {
        withObservationTracking {
            _ = NowWatching.shared.player
            _ = NowWatching.shared.title
        } onChange: { [weak self] in
            Task { @MainActor in self?.observe() }
        }
        refresh()
    }

    private func refresh() {
        let player = NowWatching.shared.player
        video.playerLayer.player = moving ? nil : player
        if player == nil {
            message.text = "Tap Browse to pick something to watch."
        } else if moving {
            message.text = "The picture shows again when the car stops. The sound carries on."
        } else {
            message.text = nil
        }
    }

    nonisolated func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard let speed = locations.last?.speed, speed >= 0 else { return }
        Task { @MainActor in
            let now = speed > 3 // m/s, about 11 km/h
            if now != self.moving {
                self.moving = now
                self.refresh()
            }
        }
    }
}
#endif
