import SwiftUI
import TachyonKit

/// What Search looks through: films and shows, music, audiobooks or e-books. The chips stay
/// while typing, and the search looks through the chosen kind only.
enum SearchKind: String, Hashable {
    case video, music, audiobook, ebook

    /// Music, Audiobooks and E-books show only when the server has those libraries.
    /// Apple TV has no reader, so no E-books there.
    @MainActor static func available(_ app: AppModel) -> [(SearchKind, String)] {
        var k: [(SearchKind, String)] = [(.video, "Films & shows")]
        if !app.libraries(of: .music).isEmpty { k.append((.music, "Music")) }
        if !app.libraries(of: .books).isEmpty {
            k.append((.audiobook, "Audiobooks"))
            if !Metrics.isTV { k.append((.ebook, "E-books")) }
        }
        return k
    }
}

/// The chips that choose what Search looks through.
struct SearchKindChips: View {
    let kinds: [(SearchKind, String)]
    @Binding var kind: SearchKind

    var body: some View {
        if kinds.count > 1 {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(kinds, id: \.0) { k in
                        Button { kind = k.0 } label: { Chip(label: k.1, selected: kind == k.0) }
                            .buttonStyle(FocusRingStyle(radius: 30))
                            .accessibilityAddTraits(kind == k.0 ? .isSelected : [])
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 8)
            }
            .scrollClipDisabled()
        }
    }
}

/// Search before anything is typed: suggestions built from the profile's taste and what it watches.
struct DiscoverView: View {
    @Environment(AppModel.self) private var app
    /// Chosen by Search's chips.
    let kind: SearchKind
    @State private var page: DiscoverPage?
    @State private var pick = 0
    @State private var genre: String?
    @State private var error: String?
    @State private var loading = false

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(22, tv: 44)) {
            switch kind {
            case .music:
                MediaDiscoverView(media: .music).id(kind)
            case .audiobook:
                MediaDiscoverView(media: .audiobook).id(kind)
            case .ebook:
                MediaDiscoverView(media: .ebook).id(kind)
            case .video:
                videoDiscover
            }
        }
    }


    private var videoDiscover: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(22, tv: 44)) {
            chips
            if let error, page == nil {
                ErrorBanner(message: error) { Task { await load() } }
            } else if page == nil {
                Spinner().frame(maxWidth: .infinity).padding(.vertical, 40)
            }
            if let p = page?.pick {
                PickCard(pick: p, onNext: { pick += 1 }, onDismiss: {
                    Task { try? await app.client?.notInterested(id: p.card.id) }
                    pick += 1
                })
                .padding(.horizontal, Metrics.gutter)
            }
            if let page, !page.personalised {
                HStack(spacing: 6) {
                    Text("A shuffle of your library for now.")
                    Button("Tell us your taste") { app.editTaste() }
                        .buttonStyle(.plain)
                        .foregroundStyle(app.accentColor)
                }
                .bodyText(Metrics.pick(13, tv: 20))
                .foregroundStyle(Palette.muted)
                .padding(.horizontal, Metrics.gutter)
            }
            ForEach(page?.sections ?? []) { section in
                switch section {
                case .library(let row): DiscoverRowView(row: row)
                case .request(let row): RequestRowView(row: row)
                }
            }
        }
        .task(id: "\(pick)|\(genre ?? "")|\(app.tasteToken)|\(app.refreshToken)") { await load() }
    }

    private var chips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                Button { choose(nil) } label: { Chip(label: "For you", selected: genre == nil) }
                    .buttonStyle(FocusRingStyle(radius: 30))
                ForEach(page?.genres ?? []) { g in
                    Button { choose(g.id) } label: { Chip(label: g.name, selected: genre == g.id) }
                        .buttonStyle(FocusRingStyle(radius: 30))
                }
                Button {
                    if let g = page?.genres.randomElement() { genre = g.id }
                    pick = Int.random(in: 0..<12)
                } label: {
                    Label("Surprise me", systemImage: "shuffle")
                        .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
                        .foregroundStyle(Palette.soft)
                        .padding(.horizontal, Metrics.pick(14, tv: 26))
                        .frame(minHeight: Metrics.pick(34, tv: 56))
                        .glassSurface(shape: Capsule(), weight: .thin)
                }
                .buttonStyle(FocusRingStyle(radius: 30))
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 8)
        }
        .scrollClipDisabled()
    }

    private func choose(_ g: String?) {
        genre = g
        pick = 0
    }

    private func load() async {
        guard let client = app.client else { return }
        loading = true
        defer { loading = false }
        do {
            let p = try await client.discover(pick: pick, genre: genre)
            if Task.isCancelled { return }
            withAnimation(Motion.spring) { page = p }
            error = nil
        } catch {
            if Task.isCancelled { return }
            self.error = error.localizedDescription
        }
    }
}

/// Tonight's pick: the backdrop, why it's here, Play, and Something else.
private struct PickCard: View {
    @Environment(AppModel.self) private var app
    let pick: DiscoverPick
    let onNext: () -> Void
    let onDismiss: () -> Void

    private var why: String {
        [pick.reason, pick.card.meta].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
    }

    var body: some View {
        ZStack(alignment: .bottomLeading) {
            ArtView(art: pick.card.art, title: "", shape: .backdrop, pixelWidth: Metrics.isTV ? 1600 : 1000)
            LinearGradient(colors: [Palette.night.opacity(0.9), Palette.night.opacity(0.3), .clear], startPoint: .leading, endPoint: .trailing)
            LinearGradient(colors: [.clear, Palette.night.opacity(0.7)], startPoint: .center, endPoint: .bottom)
            // Tapping the card (outside its buttons) opens the title's page.
            OpensTitle(id: pick.card.id, title: pick.card.title)
            VStack(alignment: .leading, spacing: Metrics.pick(6, pad: 10, tv: 16)) {
                Text("Tonight’s pick")
                    .bodyText(Metrics.pick(12, tv: 20), weight: 600)
                    .foregroundStyle(Palette.muted)
                    .allowsHitTesting(false)
                Text(pick.card.title)
                    .display(Metrics.pick(26, pad: 40, tv: 72), weight: 700)
                    .foregroundStyle(Palette.text)
                    .lineLimit(2)
                    .minimumScaleFactor(0.6)
                    .allowsHitTesting(false)
                HStack(spacing: 6) {
                    Circle().fill(app.accentColor).frame(width: 6, height: 6)
                    Text(why).lineLimit(1)
                }
                .bodyText(Metrics.pick(12, tv: 20))
                .foregroundStyle(Palette.soft)
                .allowsHitTesting(false)
                if Metrics.isTV || Metrics.isPad, let o = pick.overview {
                    Text(o)
                        .bodyText(Metrics.pick(14, tv: 22))
                        .foregroundStyle(Palette.soft)
                        .lineLimit(2)
                        .frame(maxWidth: 720, alignment: .leading)
                }
                HStack(spacing: Metrics.pick(8, tv: 16)) {
                    if pick.card.playable {
                        Button { app.play(pick.card.id) } label: { Label("Play", systemImage: "play.fill") }
                            .buttonStyle(PrimaryButtonStyle())
                    }
                    // On a phone the row has room for Play and three round buttons, not a long label.
                    if Metrics.isTV || Metrics.isPad {
                        Button(action: onNext) { Label("Something else", systemImage: "shuffle") }
                            .buttonStyle(SecondaryButtonStyle())
                    } else {
                        Button(action: onNext) { Image(systemName: "shuffle") }
                            .buttonStyle(IconButtonStyle())
                            .accessibilityLabel("Something else")
                    }
                    NavigationLink(value: Route.title(pick.card.id)) { Image(systemName: "info.circle") }
                        .buttonStyle(IconButtonStyle())
                        .accessibilityLabel("More about \(pick.card.title)")
                    Button(action: onDismiss) { Image(systemName: "hand.thumbsdown") }
                        .buttonStyle(IconButtonStyle())
                        .accessibilityLabel("Not interested")
                }
                .padding(.top, Metrics.pick(4, tv: 10))
            }
            .padding(Metrics.pick(16, pad: 28, tv: 48))
        }
        .frame(height: Metrics.pick(260, pad: 380, tv: 420))
        .clipShape(RoundedRectangle(cornerRadius: Radius.panel, style: .continuous))
        .accessibilityElement(children: .contain)
    }
}

/// Films and shows the server doesn't have, to request: each opens its details-and-request page.
private struct RequestRowView: View {
    let row: RequestRow

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                SectionTitle(row.title)
                if let s = row.subtitle {
                    Text(s).bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted).lineLimit(1)
                }
            }
            .padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(row.items) { item in
                        NavigationLink(value: Route.tmdbTitle(mediaType: item.mediaType, tmdbId: item.tmdbId)) {
                            OutsidePoster(title: item.title, year: item.year, poster: item.poster, requested: item.requested)
                        }
                        .buttonStyle(FocusRingStyle(radius: Radius.poster))
                        .accessibilityLabel("\(item.title), not on the server, \(item.requested ? "requested" : "can be requested")")
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 14)
            }
            .scrollClipDisabled()
        }
    }
}

private struct DiscoverRowView: View {
    @Environment(AppModel.self) private var app
    let row: DiscoverRow

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                SectionTitle(row.title)
                if let s = row.subtitle {
                    Text(s).bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted).lineLimit(1)
                }
            }
            .padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(Array(row.items.enumerated()), id: \.element.id) { i, item in
                        NavigationLink(value: Route.title(item.card.id)) {
                            VStack(alignment: .leading, spacing: 4) {
                                if row.landscape {
                                    LandscapeCard(card: .title(item.card))
                                } else {
                                    PosterCard(card: .title(item.card))
                                }
                                if let r = item.reason {
                                    Text(r)
                                        .bodyText(Metrics.pick(11, tv: 17), style: .caption2)
                                        .foregroundStyle(Palette.muted)
                                        .lineLimit(1)
                                        .frame(width: row.landscape ? Metrics.landscapeWidth : Metrics.posterWidth, alignment: .leading)
                                }
                            }
                        }
                        .buttonStyle(FocusRingStyle(radius: row.landscape ? Radius.landscape : Radius.poster))
                        .impression(item.card.id, surface: row.id, slot: i)
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 14)
            }
            .scrollClipDisabled()
        }
    }
}
