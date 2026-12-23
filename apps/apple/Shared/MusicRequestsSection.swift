import SwiftUI
import TachyonKit

/// Music on the Requests screen: artists and albums from MusicBrainz, album and artist requests,
/// your music requests and, for people who manage requests, the ones waiting for approval.
struct MusicRequestsSection: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    let query: String
    /// Search's Music chip: just the artists and albums to request (no request lists).
    var resultsOnly = false

    @State private var result: MusicSearchResult?
    @State private var searching = false
    @State private var searchError: String?
    @State private var mine: [MusicRequest] = []
    @State private var waiting: [MusicRequest] = []
    @State private var canManage = false
    @State private var loaded = false
    @State private var asked: [String: String] = [:]
    @State private var open: [String: ArtistAlbums] = [:]
    @State private var pending: String?
    @State private var actionError: String?
    @State private var watch = true

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 22)) {
            if let actionError { ErrorBanner(message: actionError) }
            if let searchError {
                ErrorBanner(message: searchError)
            } else if let result {
                if !resultsOnly, query.count > 1, result.artists.isEmpty, result.albums.isEmpty, !searching {
                    Text("No matches.").bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                }
                if resultsOnly, !(result.artists.isEmpty && result.albums.isEmpty) {
                    Text("Not on the server").bodyText(Metrics.pick(20, tv: 32), weight: 700, style: .title3).foregroundStyle(Palette.text)
                }
                if !result.artists.isEmpty {
                    SectionTitle("Artists")
                    ForEach(result.artists) { artistRow($0) }
                }
                if !result.albums.isEmpty {
                    SectionTitle("Albums")
                    ForEach(result.albums) { albumRow($0) }
                }
            }
            if !resultsOnly {
                PlaylistImportSection()
                if !waiting.isEmpty {
                    SectionTitle("Music waiting for approval").padding(.top, 8)
                    ForEach(waiting) { requestRow($0, manage: true) }
                }
                SectionTitle("Your music requests").padding(.top, 8)
                let own = MusicLogic.own(mine)
                if loaded, own.isEmpty {
                    Text("No music requested yet. FLAC is fetched when there is one, otherwise MP3 at 320 kbps.")
                        .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                }
                ForEach(own) { requestRow($0, manage: canManage) }
            }
        }
        .task { await loadMine() }
        .task(id: query) { await search() }
        // While something is downloading, look again so its bar moves.
        .task(id: mine.contains { RequestProgressLogic.isMoving($0.progress) }) {
            while mine.contains(where: { RequestProgressLogic.isMoving($0.progress) }), !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
                if Task.isCancelled { return }
                await loadMine()
            }
        }
    }

    // MARK: Rows

    private func cover(_ url: String?, size: CGFloat) -> some View {
        ZStack {
            Palette.surface2
            if let s = url, let u = URL(string: s) { MusicCover(url: u) }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .accessibilityHidden(true)
    }

    private func albumRow(_ a: MusicAlbum) -> some View {
        let state = asked["album-\(a.mbid)"] ?? a.requested
        return HStack(alignment: .top, spacing: Metrics.pick(12, tv: 24)) {
            cover(a.cover, size: Metrics.pick(64, tv: 120))
            VStack(alignment: .leading, spacing: 4) {
                NavigationLink(value: Route.musicAlbum(a.mbid)) {
                    Text(a.title).bodyText(Metrics.pick(16, tv: 26), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(2)
                }
                .buttonStyle(FocusRingStyle(radius: 6))
                .accessibilityHint("Opens the album's songs")
                Text(a.meta).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft)
                if a.inLibrary {
                    Text("In your library").bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(accent)
                } else if let state {
                    Text(MusicLogic.statusLabel(state)).bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(accent)
                } else {
                    Button { Task { await request(kind: "album", mbid: a.mbid) } } label: {
                        Text(pending == "album-\(a.mbid)" ? "Requesting\u{2026}" : "Request album")
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(pending != nil)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(Metrics.pick(12, tv: 20))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 20), style: .continuous), weight: .thick)
        .accessibilityElement(children: .contain)
    }

    private func artistRow(_ a: MusicArtist) -> some View {
        let state = asked["artist-\(a.mbid)"] ?? a.requested
        return VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
            NavigationLink(value: Route.musicArtist(a.mbid)) {
                Text(a.name).bodyText(Metrics.pick(16, tv: 26), weight: 600, style: .headline).foregroundStyle(Palette.text)
            }
            .buttonStyle(FocusRingStyle(radius: 6))
            .accessibilityHint("Opens their songs and albums")
            Text((["Artist"] + [a.disambiguation, a.country].compactMap { $0 }).joined(separator: " \u{00B7} "))
                .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft)
            HStack(spacing: 8) {
                if let state {
                    Text(MusicLogic.statusLabel(state)).bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(accent)
                } else {
                    Button { Task { await request(kind: "artist", mbid: a.mbid) } } label: {
                        Text(pending == "artist-\(a.mbid)" ? "Requesting\u{2026}" : "Request every studio album")
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(pending != nil)
                    Button { watch.toggle() } label: { Chip(label: "And new albums", selected: watch) }
                        .buttonStyle(FocusRingStyle(radius: 30))
                        .accessibilityValue(watch ? "On" : "Off")
                }
                Button { Task { await toggleAlbums(a.mbid) } } label: { Text(open[a.mbid] == nil ? "Show albums" : "Hide albums") }
                    .buttonStyle(SecondaryButtonStyle())
            }
            if let albums = open[a.mbid] {
                if albums.albums.isEmpty {
                    Text("No studio albums listed.").bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted)
                }
                ForEach(albums.albums) { albumRow($0) }
            }
        }
        .padding(Metrics.pick(12, tv: 20))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 20), style: .continuous), weight: .thick)
        .accessibilityElement(children: .contain)
    }

    private func requestRow(_ r: MusicRequest, manage: Bool) -> some View {
        HStack(spacing: Metrics.pick(12, tv: 20)) {
            cover(r.cover, size: Metrics.pick(44, tv: 80))
            VStack(alignment: .leading, spacing: 2) {
                Text(r.title).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(1)
                let what = r.kind == "artist" ? (r.watch ? "Artist, and new albums" : "Artist, every studio album") : r.artist
                Text([what, r.year.map(String.init), manage ? r.userName : nil].compactMap { $0 }.joined(separator: " \u{00B7} "))
                    .bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
                Text(MusicLogic.statusLabel(r.status))
                    .bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .caption1).foregroundStyle(accent)
                RequestProgressView(progress: r.progress)
                if let d = r.detail, (r.progress?.percent ?? 0) == 0 {
                    Text(d).bodyText(Metrics.pick(11, tv: 16), style: .caption2).foregroundStyle(Palette.muted).lineLimit(2)
                }
            }
            Spacer(minLength: 8)
            if manage, r.status == "pending" {
                Button { Task { await act(r, "approve") } } label: { Text("Approve") }.buttonStyle(PrimaryButtonStyle())
                Button { Task { await act(r, "decline") } } label: { Text("Decline") }.buttonStyle(SecondaryButtonStyle())
            }
            if r.status != "available" {
                Button { Task { await act(r, "remove") } } label: { Text("Remove") }
                    .buttonStyle(SecondaryButtonStyle())
                    .accessibilityLabel("Remove request for \(r.title)")
            }
        }
        .padding(Metrics.pick(10, tv: 16))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 20), style: .continuous), weight: .thick)
    }

    // MARK: Actions

    private func search() async {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard q.count > 1, let client = app.client else {
            result = nil
            searchError = nil
            searching = false
            return
        }
        try? await Task.sleep(nanoseconds: 350_000_000)
        if Task.isCancelled { return }
        searching = true
        do {
            let r = try await client.musicSearch(q)
            if Task.isCancelled { return }
            result = r
            searchError = nil
        } catch {
            if Task.isCancelled { return }
            searchError = error.localizedDescription
        }
        searching = false
    }

    private func loadMine() async {
        guard let client = app.client else { return }
        if let l = try? await client.musicRequests() {
            mine = l.requests
            canManage = l.canManage
            if l.canManage, let all = try? await client.musicRequests(all: true) {
                waiting = all.requests.filter { $0.status == "pending" && $0.parentId == nil }
            } else {
                waiting = []
            }
        }
        loaded = true
    }

    private func toggleAlbums(_ mbid: String) async {
        if open[mbid] != nil { open[mbid] = nil; return }
        guard let client = app.client else { return }
        do {
            open[mbid] = try await client.artistAlbums(mbid)
        } catch {
            actionError = error.localizedDescription
        }
    }

    private func request(kind: String, mbid: String) async {
        guard let client = app.client, pending == nil else { return }
        let key = "\(kind)-\(mbid)"
        pending = key
        actionError = nil
        do {
            let r = try await client.requestMusic(kind: kind, mbid: mbid, watch: kind == "artist" && watch)
            asked[key] = r.status
            await loadMine()
        } catch {
            actionError = error.localizedDescription
        }
        pending = nil
    }

    private func act(_ r: MusicRequest, _ action: String) async {
        guard let client = app.client else { return }
        do {
            try await client.musicRequestAction(id: r.id, action: action)
        } catch {
            actionError = error.localizedDescription
        }
        await loadMine()
    }
}

/// Album art from the Cover Art Archive, through the shared image cache.
struct MusicCover: View {
    let url: URL
    @State private var loaded = false

    var body: some View {
        CachedImage(url: url, loaded: $loaded)
    }
}
