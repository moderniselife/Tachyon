import SwiftUI
import TachyonKit

/// "For you" in Music: rows of album picks, and artists like yours to request.
struct MusicPicksSection: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    let tileWidth: CGFloat
    @State private var picks: MusicPicks?
    @State private var failed: String?
    @State private var asked: [String: String] = [:]

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 36)) {
            if let failed {
                ErrorBanner(message: failed) { Task { await load() } }
            } else if let picks {
                if picks.rows.isEmpty {
                    Text("Play some music and picks for you will show up here.")
                        .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                        .padding(.horizontal, Metrics.gutter)
                }
                ForEach(picks.rows) { row in
                    VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
                        SectionTitle(row.title).padding(.horizontal, Metrics.gutter)
                        ScrollView(.horizontal, showsIndicators: false) {
                            LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                                ForEach(row.items) { album in
                                    NavigationLink(value: Route.album(album.id)) { AlbumTile(album: album, width: tileWidth) }
                                        .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                                }
                            }
                            .padding(.horizontal, Metrics.gutter)
                            .padding(.vertical, 12)
                        }
                        .scrollClipDisabled()
                    }
                }
                if !picks.suggestedArtists.isEmpty {
                    SectionTitle("Artists you might like").padding(.horizontal, Metrics.gutter)
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                            ForEach(picks.suggestedArtists) { s in
                                VStack(alignment: .leading, spacing: 8) {
                                    Text(s.name).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline)
                                        .foregroundStyle(Palette.text).lineLimit(2)
                                    if let st = asked[s.mbid] {
                                        Text(MusicLogic.statusLabel(st)).bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(accent)
                                    } else {
                                        Button { Task { await request(s.mbid) } } label: { Text("Request their albums") }
                                            .buttonStyle(SecondaryButtonStyle())
                                    }
                                }
                                .frame(width: Metrics.pick(200, tv: 320), alignment: .leading)
                                .padding(Metrics.pick(12, tv: 20))
                                .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
                            }
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, 12)
                    }
                    .scrollClipDisabled()
                }
            } else {
                Spinner()
            }
        }
        .task(id: app.refreshToken) { await load() }
    }

    private func load() async {
        guard let client = app.client else { return }
        do {
            picks = try await client.musicPicks()
            failed = nil
        } catch {
            failed = error.localizedDescription
        }
    }

    private func request(_ mbid: String) async {
        guard let client = app.client else { return }
        if let r = try? await client.requestMusic(kind: "artist", mbid: mbid, watch: true) {
            asked[mbid] = r.status
        }
    }
}

/// Book picks: more by your authors, next in your series, and books by them to request.
struct BookPicksSection: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    let tile: CGFloat
    /// Apple TV shows audiobooks only (no reader there).
    var audiobooksOnly = false
    /// "audiobook" or "ebook" to show one form only (Discover's switches); nil shows both.
    var kind: String?
    @State private var picks: BookPicks?
    @State private var asked: [String: String] = [:]

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 36)) {
            if let picks {
                ForEach(picks.rows.filter { $0.id != "books-added" }) { row in
                    let items = audiobooksOnly ? row.items.filter { $0.kind == .audiobook } : row.items
                    if !items.isEmpty {
                        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
                            SectionTitle(row.title).padding(.horizontal, Metrics.gutter)
                            ScrollView(.horizontal, showsIndicators: false) {
                                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                                    ForEach(items) { b in
                                        NavigationLink(value: Route.book(b.id)) { BookTile(book: b, width: tile) }
                                            .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                                    }
                                }
                                .padding(.horizontal, Metrics.gutter)
                                .padding(.vertical, 12)
                            }
                            .scrollClipDisabled()
                        }
                    }
                }
                if !picks.suggestedBooks.isEmpty {
                    SectionTitle("More by authors you read").padding(.horizontal, Metrics.gutter)
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                            ForEach(picks.suggestedBooks) { b in suggestion(b) }
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, 12)
                    }
                    .scrollClipDisabled()
                }
            }
        }
        .task(id: "\(app.refreshToken)|\(kind ?? "")") {
            picks = try? await app.client?.bookPicks(kind: kind)
        }
    }

    private var requestKinds: [String] {
        if let kind { return [kind] }
        return audiobooksOnly ? ["audiobook"] : ["audiobook", "ebook"]
    }

    private func suggestion(_ b: BookHit) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(b.title).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(2)
            Text(b.meta).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
            HStack(spacing: 8) {
                ForEach(requestKinds, id: \.self) { kind in
                    if let st = asked["\(b.work)-\(kind)"] {
                        Text("\(BookLogic.kindLabel(kind)): \(MusicLogic.statusLabel(st))")
                            .bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .caption1).foregroundStyle(accent)
                    } else {
                        Button { Task { await request(b.work, kind) } } label: { Text(BookLogic.kindLabel(kind)) }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                }
            }
        }
        .frame(width: Metrics.pick(220, tv: 360), alignment: .leading)
        .padding(Metrics.pick(12, tv: 20))
        .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
    }

    private func request(_ work: String, _ kind: String) async {
        guard let client = app.client else { return }
        if let r = try? await client.requestBook(kind: kind, work: work) {
            asked["\(work)-\(kind)"] = r.status
        }
    }
}
