import SwiftUI
import TachyonKit

// New & Hot's For you and Coming soon (GET /new-hot): coming this week for this profile, the
// country's Top 10 for a category chip, what everyone here watches and what just arrived.

/// The category chips under New & Hot's tabs; they filter everything below.
struct NewHotChips: View {
    let chips: [NewHotChip]
    @Binding var chip: String

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Metrics.pick(8, tv: 12)) {
                ForEach(chips) { c in
                    Button { chip = c.id } label: { Chip(label: c.name, selected: chip == c.id) }
                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(16, tv: 28)))
                        .accessibilityAddTraits(chip == c.id ? [.isButton, .isSelected] : [.isButton])
                }
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, Metrics.pick(4, tv: 14))
        }
        .scrollClipDisabled()
    }
}

private struct ComingAction: View {
    @Environment(AppModel.self) private var app
    let item: ComingItem
    @State private var done = false

    var body: some View {
        switch item.action {
        case "listed": label("On My List", icon: "checkmark")
        case "requested": label("Requested", icon: "checkmark")
        case "remind" where done: label("On My List", icon: "checkmark")
        case "request" where done: label("Requested", icon: "checkmark")
        case "remind":
            Button {
                Task {
                    guard let client = app.client, let id = item.titleId else { return }
                    if (try? await client.setWatchlist(id: id, on: true)) != nil { done = true; app.refreshToken += 1 }
                }
            } label: { pill("Remind me", icon: "bell") }
            .buttonStyle(FocusRingStyle(radius: 20))
            .accessibilityLabel("Remind me about \(item.title): put it on My List")
        case "request":
            Button {
                Task {
                    guard let client = app.client, let tmdb = item.tmdbId else { return }
                    if (try? await client.createRequest(mediaType: item.mediaType, tmdbId: tmdb)) != nil { done = true }
                }
            } label: { pill("Request", icon: "plus") }
            .buttonStyle(FocusRingStyle(radius: 20))
            .accessibilityLabel("Request \(item.title)")
        default: EmptyView()
        }
    }

    private func pill(_ text: String, icon: String) -> some View {
        HStack(spacing: Metrics.pick(6, tv: 10)) {
            Image(systemName: icon).font(.system(size: Metrics.pick(13, tv: 20), weight: .semibold))
            Text(text)
        }
        .bodyText(Metrics.pick(13, tv: 20), weight: 600)
        .foregroundStyle(Palette.ink)
        .padding(.horizontal, Metrics.pick(13, tv: 22))
        .frame(minHeight: Metrics.pick(34, tv: 56))
        .background(Color.white.opacity(0.12), in: Capsule())
    }

    private func label(_ text: String, icon: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: icon).font(.system(size: Metrics.pick(12, tv: 18), weight: .semibold))
            Text(text)
        }
        .bodyText(Metrics.pick(13, tv: 20), weight: 600)
        .foregroundStyle(Palette.ink2)
    }
}

/// Coming this week (or soon): the date, a still, why it's here and what to do about it.
struct ComingListView: View {
    let items: [ComingItem]
    let title: String
    let subtitle: String
    let empty: String

    private var columns: [GridItem] {
        Array(repeating: GridItem(.flexible(), spacing: Metrics.pick(24, pad: 28, tv: 32), alignment: .top), count: Metrics.isTV ? 3 : Metrics.isPad ? 2 : 1)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 22)) {
            NewHotHead(title: title, subtitle: subtitle)
            if items.isEmpty {
                Text(empty).bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.ink2)
            } else {
                LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(18, tv: 40)) {
                    ForEach(items) { entry($0) }
                }
            }
        }
        .padding(.horizontal, Metrics.gutter)
    }

    private func entry(_ c: ComingItem) -> some View {
        let parts = CategoryText.dayParts(c.date)
        return HStack(alignment: .top, spacing: Metrics.pick(12, tv: 20)) {
            VStack(spacing: 0) {
                Text(parts.dow).bodyText(Metrics.pick(12, tv: 19), weight: 600).foregroundStyle(Palette.ink.opacity(0.65))
                Text(parts.day).display(Metrics.pick(26, tv: 44), weight: 700).foregroundStyle(Palette.ink)
            }
            .frame(width: Metrics.pick(44, tv: 70))
            .padding(.top, 4)
            .accessibilityElement(children: .combine)
            VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 12)) {
                still(c)
                HStack(alignment: .top, spacing: 10) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(c.title).bodyText(Metrics.pick(16, tv: 26), weight: 650).foregroundStyle(Palette.ink)
                        Text(c.reason).bodyText(Metrics.pick(12.5, tv: 19)).foregroundStyle(Palette.ink.opacity(0.68))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 4)
                    ComingAction(item: c)
                }
                if !c.tags.isEmpty {
                    Text(c.tags).bodyText(Metrics.pick(12, tv: 19)).foregroundStyle(Palette.ink.opacity(0.6))
                }
            }
        }
    }

    @ViewBuilder
    private func still(_ c: ComingItem) -> some View {
        let art = Art(poster: nil, backdrop: c.backdrop, thumb: c.backdrop, bg: "#17181E", ink: "#F2F3F5")
        let image = ArtView(art: art, title: "", shape: .backdrop, pixelWidth: 900)
            .aspectRatio(16 / 9, contentMode: .fill)
            .frame(maxWidth: .infinity)
            .clipShape(RoundedRectangle(cornerRadius: Metrics.pick(10, tv: 14), style: .continuous))
        if let id = c.titleId {
            NavigationLink(value: Route.title(id)) { image }.buttonStyle(FocusRingStyle(radius: Metrics.pick(10, tv: 14))).accessibilityLabel(c.title)
        } else if let tmdb = c.tmdbId {
            NavigationLink(value: Route.tmdbTitle(mediaType: c.mediaType, tmdbId: tmdb)) { image }.buttonStyle(FocusRingStyle(radius: Metrics.pick(10, tv: 14))).accessibilityLabel(c.title)
        } else {
            image.accessibilityHidden(true)
        }
    }
}

struct NewHotHead: View {
    let title: String
    let subtitle: String

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title).display(Metrics.pick(19, tv: 34), weight: 650).foregroundStyle(Palette.ink).accessibilityAddTraits(.isHeader)
            Text(subtitle).bodyText(Metrics.pick(12.5, tv: 21)).foregroundStyle(Palette.ink.opacity(0.65))
        }
    }
}

/// The country's Top 10 for the chip: four, then all ten.
private struct TopListView: View {
    let top: TopList
    @State private var all = false

    private var columns: [GridItem] {
        Array(repeating: GridItem(.flexible(), spacing: Metrics.pick(24, tv: 48), alignment: .top), count: Metrics.isPhone ? 1 : 2)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(6, tv: 14)) {
            NewHotHead(title: top.title, subtitle: top.subtitle)
            LazyVGrid(columns: columns, alignment: .leading, spacing: 0) {
                ForEach(all ? top.items : Array(top.items.prefix(4))) { row($0) }
            }
            if top.items.count > 4 {
                Button(all ? "Show fewer" : "See all \(top.items.count)") { withAnimation(Motion.quick) { all.toggle() } }
                    .buttonStyle(FocusRingStyle(radius: 10))
                    .bodyText(Metrics.pick(14, tv: 22), weight: 600)
                    .foregroundStyle(Color(hex: "#A8B8FF"))
                    .padding(.vertical, 8)
            }
        }
        .padding(.horizontal, Metrics.gutter)
    }

    private func row(_ e: TopEntry) -> some View {
        let it = e.item
        let status: (String, Color) = e.status == "library" ? ("In your library", Palette.ready) : e.status == "requested" ? ("Requested", Color(hex: "#A8B8FF")) : ("Not here", Palette.ink.opacity(0.6))
        let route: Route = it.titleId.map { Route.title($0) } ?? .tmdbTitle(mediaType: it.mediaType, tmdbId: it.tmdbId)
        return NavigationLink(value: route) {
            HStack(spacing: Metrics.pick(12, tv: 20)) {
                HStack(alignment: .bottom, spacing: Metrics.pick(-12, tv: -20)) {
                    RankNumeral(n: e.rank, height: Metrics.pick(78, tv: 130), column: Metrics.pick(56, tv: 90))
                    ArtView(art: Art(poster: it.poster, backdrop: nil, thumb: nil, bg: "#17181E", ink: "#F2F3F5"), title: it.title, shape: .poster, pixelWidth: 200)
                        .frame(width: Metrics.pick(52, tv: 86), height: Metrics.pick(78, tv: 130))
                        .clipShape(RoundedRectangle(cornerRadius: Metrics.pick(6, tv: 10), style: .continuous))
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(it.title).bodyText(Metrics.pick(15, tv: 26), weight: 600).foregroundStyle(Palette.ink).lineLimit(1)
                    Text(e.detail).bodyText(Metrics.pick(12.5, tv: 20)).foregroundStyle(Palette.ink.opacity(0.65))
                }
                Spacer(minLength: 4)
                HStack(spacing: 6) {
                    Circle().fill(status.1).frame(width: Metrics.pick(6, tv: 10), height: Metrics.pick(6, tv: 10))
                    Text(status.0).bodyText(Metrics.pick(12.5, tv: 20), weight: 600)
                }
                .foregroundStyle(status.1)
            }
            .padding(.vertical, Metrics.pick(10, tv: 16))
            .overlay(alignment: .bottom) { Rectangle().fill(Color.white.opacity(0.08)).frame(height: 0.5) }
        }
        .buttonStyle(FocusRingStyle(radius: 10))
        .accessibilityLabel("Number \(e.rank): \(it.title), \(status.0)")
    }
}

/// For you: coming this week, the Top 10 for the chip, what everyone here watches, what just arrived.
struct ForYouView: View {
    let data: NewHotForYou

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(28, tv: 48)) {
            ComingListView(items: data.coming, title: data.comingTitle ?? "Coming this week",
                           subtitle: data.comingSubtitle ?? "New seasons of shows you watch, and films like the ones you finish",
                           empty: "Nothing dated yet for what you watch. Coming soon looks further ahead.")
            if let top = data.top { TopListView(top: top) }
            if !data.watching.isEmpty {
                VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
                    NewHotHead(title: "Everyone here is watching", subtitle: "Most played on this server this week").padding(.horizontal, Metrics.gutter)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(alignment: .top, spacing: Metrics.pick(8, tv: 20)) {
                            ForEach(data.watching) { w in
                                VStack(alignment: .leading, spacing: 6) {
                                    NavigationLink(value: Route.title(w.card.id)) {
                                        ArtView(art: w.card.art, title: w.card.title, shape: .poster, pixelWidth: 340)
                                            .frame(width: Metrics.pick(104, pad: 150, tv: 200), height: Metrics.pick(156, pad: 225, tv: 300))
                                            .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                                    }
                                    .buttonStyle(FocusRingStyle(radius: Radius.poster))
                                    .accessibilityLabel("\(w.card.title), \(w.people) people watching")
                                    Text("\(w.people) people \u{00B7} \(w.card.title)")
                                        .bodyText(Metrics.pick(12, tv: 19)).foregroundStyle(Palette.ink.opacity(0.68)).lineLimit(2)
                                        .frame(width: Metrics.pick(104, pad: 150, tv: 200), alignment: .leading)
                                }
                            }
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, Metrics.pick(4, tv: 14))
                    }
                    .scrollClipDisabled()
                }
            }
            if !data.arrived.isEmpty {
                VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
                    NewHotHead(title: "Just arrived", subtitle: "New in your library this week").padding(.horizontal, Metrics.gutter)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(alignment: .top, spacing: Metrics.pick(8, tv: 20)) {
                            ForEach(data.arrived) { a in
                                NavigationLink(value: Route.title(a.card.id)) {
                                    VStack(alignment: .leading, spacing: 6) {
                                        ArtView(art: a.card.art, title: a.card.title, shape: .landscape, pixelWidth: 480)
                                            .frame(width: Metrics.pick(150, pad: 240, tv: 360), height: Metrics.pick(84, pad: 135, tv: 202))
                                            .overlay(alignment: .topLeading) {
                                                Text(a.tag).bodyText(Metrics.pick(10.5, tv: 16), weight: 700).foregroundStyle(Palette.night)
                                                    .padding(.horizontal, Metrics.pick(7, tv: 12)).padding(.vertical, Metrics.pick(2, tv: 4))
                                                    .background(Color(hex: "#A8B8FF"), in: Capsule())
                                                    .padding(Metrics.pick(6, tv: 10))
                                            }
                                            .clipShape(RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous))
                                        Text(a.card.title).bodyText(Metrics.pick(13, tv: 22), weight: 600).foregroundStyle(Palette.ink).lineLimit(1)
                                    }
                                    .frame(width: Metrics.pick(150, pad: 240, tv: 360), alignment: .leading)
                                }
                                .buttonStyle(FocusRingStyle(radius: Radius.landscape))
                                .accessibilityLabel("\(a.card.title), \(a.tag)")
                            }
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, Metrics.pick(4, tv: 14))
                    }
                    .scrollClipDisabled()
                }
            }
        }
    }
}
