import SwiftUI
import AVKit
import AVFoundation
import TachyonKit

/// Films and episodes on the watch: the server converts them to a small, low-bitrate H.264 stream
/// sized for the watch's screen, and SwiftUI's player shows it. Progress is saved as on any other
/// device, so Continue watching picks up where the watch left off.
@MainActor
@Observable
final class WatchVideoController {
    enum Phase: Equatable {
        case loading
        case playing
        case failed(String)
    }

    var phase: Phase = .loading
    var title = ""
    var subtitle = ""
    let player = AVPlayer()

    @ObservationIgnored private var client: TachyonClient?
    @ObservationIgnored private var sessionId: String?
    @ObservationIgnored private var ticker: Task<Void, Never>?
    @ObservationIgnored private var failure: NSKeyValueObservation?

    /// What the watch asks for: H.264 and AAC, no bigger than the screen needs, about 0.8 Mbit/s.
    static let profile = PlayProfile(
        containers: ["mp4", "m4v", "mov"],
        videoCodecs: ["h264"],
        audioCodecs: ["aac"],
        hls: true,
        maxWidth: 480,
        maxHeight: 360,
        maxBitrateKbps: 800,
        hdr: false
    )

    func start(id: String, client: TachyonClient) async {
        self.client = client
        phase = .loading
        // A film plays with sound from the watch's speaker or headphones.
        let audio = AVAudioSession.sharedInstance()
        try? audio.setCategory(.playback, mode: .moviePlayback, policy: .default)
        audio.activate(options: []) { _, _ in }
        do {
            let s = try await client.play(id: id, profile: Self.profile)
            sessionId = s.id
            if case .episode(let e) = s.title {
                title = e.showTitle
                subtitle = [e.seasonNumber.map { "S\($0)" }, e.episodeNumber.map { "E\($0)" }].compactMap { $0 }.joined() + (e.title.isEmpty ? "" : " · \(e.title)")
            } else {
                title = s.title.title
                subtitle = ""
            }
            switch PlaybackPlanner.plan(session: s, client: client) {
            case .unsupported(let m):
                phase = .failed(m)
                try? await client.stop(sessionId: s.id, positionMs: s.startMs)
                sessionId = nil
            case .play(let url, _):
                let item = AVPlayerItem(url: url)
                failure = item.observe(\.status) { [weak self] item, _ in
                    guard item.status == .failed else { return }
                    let m = item.error?.localizedDescription ?? "The stream failed."
                    Task { @MainActor in self?.phase = .failed(m) }
                }
                player.replaceCurrentItem(with: item)
                if s.startMs > 0 {
                    await player.seek(to: CMTime(value: CMTimeValue(s.startMs), timescale: 1000))
                }
                player.play()
                phase = .playing
                tick()
            }
        } catch {
            phase = .failed(error.localizedDescription)
        }
    }

    private var positionMs: Int {
        let t = player.currentTime().seconds
        return t.isFinite ? Int(t * 1000) : 0
    }

    private func tick() {
        ticker?.cancel()
        ticker = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
                guard let self, let client = self.client, let id = self.sessionId else { return }
                try? await client.progress(sessionId: id, positionMs: self.positionMs, paused: self.player.timeControlStatus != .playing)
            }
        }
    }

    func stop() {
        ticker?.cancel()
        failure = nil
        let pos = positionMs
        player.pause()
        player.replaceCurrentItem(with: nil)
        if let client, let id = sessionId {
            sessionId = nil
            Task { try? await client.stop(sessionId: id, positionMs: pos) }
        }
        PlatformAudio.deactivate()
    }
}

struct WatchVideoScreen: View {
    @Environment(WatchModel.self) private var model
    let id: String
    let client: TachyonClient
    @State private var video = WatchVideoController()

    var body: some View {
        Group {
            switch video.phase {
            case .loading:
                VStack(spacing: 8) {
                    ProgressView()
                    Text("Getting it ready…").font(.footnote).foregroundStyle(.secondary)
                }
            case .failed(let m):
                ScrollView {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Couldn't play this").font(.headline)
                        Text(m).font(.footnote).foregroundStyle(.secondary)
                    }
                }
            case .playing:
                VideoPlayer(player: video.player)
                    .ignoresSafeArea()
            }
        }
        .navigationTitle(video.title)
        .task {
            model.music.pause()
            model.audiobook.pause()
            await video.start(id: id, client: client)
        }
        .onDisappear { video.stop() }
    }
}

// MARK: - Browsing

/// Continue watching, recently added films, and shows down to their episodes.
struct WatchVideoSection: View {
    let client: TachyonClient

    var body: some View {
        Section("Watch") {
            NavigationLink { ContinueList(client: client) } label: {
                Label("Continue watching", systemImage: "play.circle")
            }
            NavigationLink { TitleList(client: client, kind: .movies, name: "Movies") } label: {
                Label("Movies", systemImage: "film")
            }
            NavigationLink { TitleList(client: client, kind: .shows, name: "Shows") } label: {
                Label("Shows", systemImage: "tv")
            }
        }
    }
}

private struct Thumb: View {
    let client: TachyonClient
    let art: Art

    var body: some View {
        AsyncImage(url: client.mediaURL(art.poster ?? art.thumb ?? art.backdrop, width: 120)) { image in
            image.resizable().scaledToFill()
        } placeholder: {
            Color.gray.opacity(0.3)
        }
        .frame(width: 30, height: 44)
        .clipShape(RoundedRectangle(cornerRadius: 5))
    }
}

private struct CardRow: View {
    let client: TachyonClient
    let card: MediaCard

    var body: some View {
        HStack {
            Thumb(client: client, art: card.art)
            VStack(alignment: .leading) {
                switch card {
                case .episode(let e):
                    Text(e.showTitle).lineLimit(2)
                    Text([e.seasonNumber.map { "S\($0)" }, e.episodeNumber.map { "E\($0)" }].compactMap { $0 }.joined() + (e.title.isEmpty ? "" : " · \(e.title)"))
                        .font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                case .title(let t):
                    Text(t.title).lineLimit(2)
                    if !t.meta.isEmpty { Text(t.meta).font(.footnote).foregroundStyle(.secondary).lineLimit(1) }
                }
            }
        }
    }
}

/// A card: playable ones open the player; shows and seasons open their children.
private struct CardLink: View {
    let client: TachyonClient
    let card: MediaCard

    var body: some View {
        switch card {
        case .title(let t) where !t.playable && (t.kind == .show || t.kind == .season):
            NavigationLink { ChildrenList(client: client, id: t.id, name: t.title) } label: { CardRow(client: client, card: card) }
        default:
            NavigationLink { WatchVideoScreen(id: card.id, client: client) } label: { CardRow(client: client, card: card) }
        }
    }
}

private struct ContinueList: View {
    let client: TachyonClient
    @State private var items: [MediaCard]?

    var body: some View {
        List {
            if let items {
                if items.isEmpty { Text("Nothing in progress").foregroundStyle(.secondary) }
                ForEach(items) { CardLink(client: client, card: $0) }
            } else {
                ProgressView()
            }
        }
        .navigationTitle("Continue")
        .task {
            let home = try? await client.home()
            let row = home?.rows.first { $0.id.lowercased().contains("continue") || $0.title.lowercased().contains("continue") }
            items = row?.items ?? []
        }
    }
}

private struct TitleList: View {
    let client: TachyonClient
    let kind: LibraryKind
    let name: String
    @State private var items: [TitleCard]?

    var body: some View {
        List {
            if let items {
                if items.isEmpty { Text("Nothing here yet").foregroundStyle(.secondary) }
                ForEach(items) { CardLink(client: client, card: .title($0)) }
            } else {
                ProgressView()
            }
        }
        .navigationTitle(name)
        .task {
            let libs = ((try? await client.libraries()) ?? []).filter { $0.kind == kind }
            var all: [TitleCard] = []
            for l in libs.prefix(3) {
                all += (try? await client.libraryTitles(id: l.id, sort: .added, limit: 40).items) ?? []
            }
            items = all
        }
    }
}

private struct ChildrenList: View {
    let client: TachyonClient
    let id: String
    let name: String
    @State private var items: [MediaCard]?

    var body: some View {
        List {
            if let items {
                if items.isEmpty { Text("Nothing here yet").foregroundStyle(.secondary) }
                ForEach(items) { CardLink(client: client, card: $0) }
            } else {
                ProgressView()
            }
        }
        .navigationTitle(name)
        .task { items = (try? await client.children(id: id)) ?? [] }
    }
}
