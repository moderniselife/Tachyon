import SwiftUI
import TachyonKit

// New & Hot and My Stuff (docs/design.md): the Top 10s by country and service with Play, Request and
// Trailer; your requests with where they're up to; and everything that's yours in one place.

/// A request's state as a coloured dot and a few words.
func requestState(_ status: String) -> (dot: Color, label: String) {
    switch status {
    case "available": return (Palette.ready, "Ready to watch")
    case "pending": return (Palette.wait, "Waiting for approval")
    case "declined": return (Palette.ink3, "Declined")
    case "failed": return (Palette.ink3, "Not found yet")
    case "sent": return (Palette.accentDefault, "Downloading")
    case "searching": return (Palette.accentDefault, "Searching")
    default: return (Palette.accentDefault, "Approved")
    }
}

/// A coloured dot and its words.
struct StatusDot: View {
    let color: Color
    let label: String

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(color).frame(width: 6, height: 6).accessibilityHidden(true)
            Text(label)
                .bodyText(Metrics.pick(12.5, tv: 20), style: .caption1)
                .foregroundStyle(Palette.ink2)
                .lineLimit(1)
        }
    }
}

/// Plain-word tabs: the chosen one white with a short bar under it.
struct TextTabs<T: Hashable>: View {
    let options: [(T, String)]
    @Binding var selection: T

    var body: some View {
        HStack(spacing: Metrics.pick(options.count > 3 ? 17 : 22, tv: 40)) {
            ForEach(Array(options.enumerated()), id: \.offset) { _, o in
                let on = o.0 == selection
                Button { withAnimation(Motion.quick) { selection = o.0 } } label: {
                    Text(o.1)
                        .bodyText(Metrics.pick(15, tv: 28), weight: on ? 600 : 500)
                        .foregroundStyle(on ? Palette.ink : Palette.ink3)
                        .frame(minHeight: Metrics.pick(32, tv: 56))
                        .overlay(alignment: .bottom) {
                            if on { Capsule().fill(Palette.ink).frame(height: Metrics.pick(2, tv: 3)).offset(y: Metrics.pick(2, tv: 4)) }
                        }
                }
                .buttonStyle(FocusRingStyle(radius: 8))
                .accessibilityAddTraits(on ? [.isButton, .isSelected] : [.isButton])
            }
        }
    }
}

struct NewHotView: View {
    @Environment(AppModel.self) private var app
    enum Tab: Hashable { case forYou, top, soon, requested }
    @State private var tab: Tab = .forYou
    @State private var chip = "all"
    @State private var forYou = Loadable<NewHotForYou>()
    @State private var region: String?
    @State private var service: String?
    @State private var films = false
    @State private var page = Loadable<ChartsResponse>()

    private var charts: [Chart] { (page.value?.charts ?? []).filter { !$0.items.isEmpty } }
    /// One per service (Netflix has a chart for shows and one for films).
    private var services: [(String, String)] {
        var out: [(String, String)] = []
        for c in charts {
            let key = c.service ?? c.id
            guard !out.contains(where: { $0.0 == key }) else { continue }
            var name = c.name
            for p in ["Top 10 shows on ", "Top 10 films on ", "Popular shows on ", "Popular films on ", "Popular on "] where name.hasPrefix(p) { name.removeFirst(p.count) }
            if let r = name.range(of: " in ") { name = String(name[..<r.lowerBound]) }
            out.append((key, name))
        }
        return out
    }
    private var currentService: String? { service ?? services.first?.0 }
    private var ofService: [Chart] { charts.filter { ($0.service ?? $0.id) == currentService } }
    private var chart: Chart? { ofService.first { $0.id.hasSuffix(films ? "-films" : "-shows") } ?? ofService.first }

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 36)) {
                VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 24)) {
                    // the country sits on the title line (the design): it sets the Top 10 in every tab
                    HStack(alignment: .firstTextBaseline) {
                        Text("New & Hot")
                            .display(Metrics.pick(28, tv: 56), weight: 600, scaled: true)
                            .foregroundStyle(Palette.ink)
                            .accessibilityAddTraits(.isHeader)
                        Spacer()
                        regionMenu
                    }
                    TextTabs(options: tabs, selection: $tab)
                    if tab == .top { filters }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.top, Metrics.isTV ? 0 : Metrics.pick(8, tv: 0))
                if tab == .forYou || tab == .soon {
                    if let data = forYou.value {
                        NewHotChips(chips: data.chips, chip: $chip)
                        if tab == .forYou {
                            ForYouView(data: data)
                        } else {
                            ComingListView(items: data.coming, title: "Coming soon",
                                           subtitle: "The next two months: new seasons of shows you watch, what you asked for, and films like the ones you finish",
                                           empty: "Nothing dated in the next two months yet.")
                        }
                    } else if let e = forYou.error {
                        ErrorBanner(message: e) { Task { await loadForYou() } }
                    } else {
                        Spinner().frame(maxWidth: .infinity).padding(.top, 60)
                    }
                } else if tab == .requested {
                    RequestedList().padding(.horizontal, Metrics.gutter)
                } else if let chart {
                    if Metrics.isTV || Metrics.isPad {
                        ChartRow(chart: chart)
                    } else {
                        ChartList(chart: chart).padding(.horizontal, Metrics.gutter)
                    }
                    if let related = chart.related, !related.isEmpty, let first = chart.items.first {
                        RelatedRow(title: "Because \(first.title) is #1: like it, and already here", items: related)
                    }
                } else if page.error == nil && page.value == nil {
                    Spinner()
                } else if page.error == nil {
                    // Loaded, and nothing to show: no charts yet, or none that suit this profile.
                    Text("Nothing in the Top 10 to show right now.")
                        .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                        .padding(.horizontal, Metrics.gutter)
                } else {
                    ErrorBanner(message: page.error ?? "Couldn't load the charts.") { Task { await reload() } }
                }
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .onAppear(perform: takeTarget)
        .task(id: "\(app.refreshToken)|\(region ?? "")") { await reload() }
        .task(id: "\(app.refreshToken)|\(region ?? "")|\(chip)|\(tab == .soon)") {
            if tab == .forYou || tab == .soon { await loadForYou() }
        }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
    }

    /// Home's Top 10 row opens this tab on its own service and kind.
    private func takeTarget() {
        guard let t = app.newHotTop else { return }
        app.newHotTop = nil
        tab = .top
        service = t.service
        films = t.films
    }

    @ViewBuilder
    private var regionMenu: some View {
                if let regions = page.value?.regions, regions.count > 1 {
            Menu {
                ForEach(regions) { r in
                    Button { region = r.code } label: {
                        if r.code == page.value?.region { Label(r.name, systemImage: "checkmark") } else { Text(r.name) }
                    }
                }
            } label: {
                HStack(spacing: 4) {
                    Text(regions.first { $0.code == page.value?.region }?.name ?? "Country")
                    Image(systemName: "chevron.down").font(.system(size: Metrics.pick(12, tv: 20), weight: .semibold))
                }
                .bodyText(Metrics.pick(14, tv: 22), weight: 500)
                .foregroundStyle(Palette.ink2)
                .frame(minHeight: Metrics.pick(32, tv: 56))
            }
            .accessibilityLabel("Country")
        }
    }

    @ViewBuilder
    private var filters: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 20)) {
            HStack {
                Spacer()
                if ofService.count > 1 {
                    TextTabs(options: [(false, "Shows"), (true, "Films")], selection: $films)
                }
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: Metrics.pick(8, tv: 12)) {
                    ForEach(services, id: \.0) { s in
                        Button { service = s.0 } label: { Chip(label: s.1, selected: s.0 == currentService) }
                            .buttonStyle(FocusRingStyle(radius: Metrics.pick(16, tv: 28)))
                            .accessibilityAddTraits(s.0 == currentService ? [.isButton, .isSelected] : [.isButton])
                    }
                }
                .padding(.vertical, 4)
            }
            .scrollClipDisabled()
            if let week = chart?.week, chart?.kind == "official" {
                Text("The service's own Top 10, week of \(Format.shortDate(week))")
                    .bodyText(Metrics.pick(12.5, tv: 20), style: .caption1)
                    .foregroundStyle(Palette.ink3)
            }
        }
    }

    private var tabs: [(Tab, String)] {
        var t: [(Tab, String)] = [(.forYou, "For you"), (.top, "Top 10"), (.soon, "Coming soon")]
        if app.requestsStatus?.enabled == true { t.append((.requested, "Requested")) }
        return t
    }

    private func reload() async {
        let r = region
        await page.run(app: app) { try await $0.chartsPage(region: r) }
    }

    private func loadForYou() async {
        let (c, r, days) = (chip, region, tab == .soon ? 60 : 7)
        await forYou.run(app: app) { try await $0.newHot(chip: c, region: r, days: days) }
    }
}

/// One chart as a numbered list (phones): the numeral with the poster over its edge, then Play, or
/// Request and Trailer.
private struct ChartList: View {
    @Environment(AppModel.self) private var app
    let chart: Chart
    @State private var noTrailer: Set<String> = []
    /// "Notify me" pressed here (before the charts reload).
    @State private var notifying: Set<String> = []

    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(chart.items.enumerated()), id: \.element.id) { i, it in
                HStack(spacing: 12) {
                    // Every poster starts at the same place: the numerals share one column.
                    HStack(alignment: .bottom, spacing: -12) {
                        RankNumeral(n: it.rank, height: 87, column: 64)
                        Poster(item: it)
                    }
                    VStack(alignment: .leading, spacing: 4) {
                        // The title opens the title page, or the full page for what the library doesn't have.
                        opens(it) {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(it.title)
                                    .bodyText(15.5, weight: 600)
                                    .foregroundStyle(Palette.ink)
                                    .lineLimit(2)
                                Text([it.season ?? (it.mediaType == "tv" ? "Series" : "Film"), it.year.map(String.init),
                                      it.titleId == nil && it.requested == nil && it.wanted == true ? "On your list" : nil].compactMap { $0 }.joined(separator: " · "))
                                    .bodyText(12.5, style: .caption1)
                                    .foregroundStyle(Palette.ink2)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                        }
                        HStack(spacing: 12) {
                            if let id = it.titleId {
                                Button { app.play(id) } label: { Label("Play", systemImage: "play.fill") }
                                    .buttonStyle(SmallPrimaryStyle())
                                StatusDot(color: Palette.ready, label: "In your library")
                            } else {
                                let st = ChartRequestState(it, listed: notifying.contains(it.id) ? true : nil)
                                switch st.requested {
                                case .mine:
                                    StatusDot(color: Palette.ready, label: "Requested")
                                case .others where st.onList:
                                    StatusDot(color: Palette.ready, label: "Requested · Notifying you")
                                case .others:
                                    Button { Task { await notify(it) } } label: { Label("Notify me", systemImage: "bell") }
                                        .buttonStyle(SmallPrimaryStyle())
                                        .accessibilityLabel("\(it.title) is requested: notify me when it's here")
                                case .none:
                                    if app.requestsStatus?.canRequest == true {
                                        NavigationLink(value: it.route) { Label("Request", systemImage: "plus") }
                                            .buttonStyle(SmallPrimaryStyle())
                                    }
                                }
                                Button { Task { await trailer(it) } } label: {
                                    Label(noTrailer.contains(it.id) ? "No trailer" : "Trailer", systemImage: "play.fill")
                                        .bodyText(13.5, weight: 600)
                                        .foregroundStyle(Palette.ink2)
                                        .frame(minHeight: 44)
                                }
                                .buttonStyle(.plain)
                                .disabled(noTrailer.contains(it.id))
                            }
                        }
                        .padding(.top, 2)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.vertical, 12)
                .overlay(alignment: .top) {
                    if i > 0 { Rectangle().fill(Palette.hairline).frame(height: 0.5) }
                }
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Number \(it.rank), \(it.title)")
            }
        }
    }

    /// What tapping an entry does: its title page when the library has it, else the full page
    /// for it (Request, trailer, seasons).
    private func opens<L: View>(_ it: ChartItem, @ViewBuilder label: () -> L) -> some View {
        NavigationLink(value: it.route) { label() }.buttonStyle(.plain)
    }

    private func trailer(_ it: ChartItem) async {
        guard let client = app.client else { return }
        if let key = try? await client.chartTrailer(it) { app.playYouTube(key) } else { noTrailer.insert(it.id) }
    }

    private func notify(_ it: ChartItem) async {
        guard let client = app.client else { return }
        if (try? await client.setWanted(it, on: true)) != nil { notifying.insert(it.id) }
    }

    private struct Poster: View {
        @Environment(AppModel.self) private var app
        let item: ChartItem
        @State private var loaded = false

        var body: some View {
            let art = Palette.fill
                .frame(width: 58, height: 87)
                .overlay { CachedImage(url: item.poster.flatMap(URL.init(string:)), loaded: $loaded) }
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            NavigationLink(value: item.route) { art }.buttonStyle(.plain)
        }
    }
}

/// A small white pill (Play, Request in lists).
struct SmallPrimaryStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .bodyText(Metrics.pick(13.5, tv: 22), weight: 600)
            .foregroundStyle(Palette.night)
            .padding(.horizontal, Metrics.pick(13, tv: 24))
            .frame(minHeight: Metrics.pick(32, tv: 56))
            .background(Palette.ink, in: Capsule())
            .contentShape(Capsule().inset(by: -6))
            .opacity(configuration.isPressed ? 0.85 : 1)
    }
}

/// Wide cards of titles the library has, like a chart's #1.
private struct RelatedRow: View {
    let title: String
    let items: [ChartItem]

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 20)) {
            SectionTitle(title).padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(items) { it in
                        if let id = it.titleId {
                            NavigationLink(value: Route.title(id)) { Wide(item: it) }
                                .buttonStyle(FocusRingStyle(radius: Radius.landscape))
                        }
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 8)
            }
            .scrollClipDisabled()
        }
    }

    private struct Wide: View {
        let item: ChartItem
        @State private var loaded = false

        var body: some View {
            VStack(alignment: .leading, spacing: 8) {
                Palette.fill
                    .frame(width: Metrics.landscapeWidth, height: Metrics.landscapeWidth * 9 / 16)
                    .overlay { CachedImage(url: (item.backdrop ?? item.poster).flatMap(URL.init(string:)), loaded: $loaded) }
                    .clipShape(RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous))
                Text(item.title)
                    .bodyText(Metrics.pick(13.5, tv: 22), weight: 500)
                    .foregroundStyle(Palette.ink)
                    .lineLimit(1)
                    .frame(width: Metrics.landscapeWidth, alignment: .leading)
            }
            .accessibilityElement(children: .combine)
        }
    }
}

/// Your requests, newest first, each with where it's up to.
struct RequestedList: View {
    @Environment(AppModel.self) private var app
    @State private var list = Loadable<[MediaRequest]>()

    var body: some View {
        Group {
            if let items = list.value {
                if items.isEmpty {
                    Text("Nothing requested yet. Find something in the Top 10 and press Request: Tachyon tells you when it's ready.")
                        .bodyText(Metrics.pick(15, tv: 24))
                        .foregroundStyle(Palette.ink2)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(items.enumerated()), id: \.element.id) { i, r in
                            RequestLine(request: r)
                                .overlay(alignment: .top) {
                                    if i > 0 { Rectangle().fill(Palette.hairline).frame(height: 0.5) }
                                }
                        }
                    }
                }
            } else if let e = list.error {
                ErrorBanner(message: e) { Task { await reload() } }
            } else {
                Spinner()
            }
        }
        .task(id: app.refreshToken) { await reload() }
        // While something is downloading, look again so its bar moves.
        .task(id: (list.value ?? []).contains { RequestProgressLogic.isMoving($0.progress) }) {
            while (list.value ?? []).contains(where: { RequestProgressLogic.isMoving($0.progress) }), !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
                if Task.isCancelled { return }
                await reload()
            }
        }
    }

    private func reload() async {
        await list.run(app: app) { try await $0.myRequests() }
    }
}

struct RequestLine: View {
    @Environment(AppModel.self) private var app
    let request: MediaRequest
    @State private var loaded = false

    var body: some View {
        let s = requestState(request.status)
        HStack(spacing: 12) {
            // the poster and name open the title (here) or its full page (not yet)
            Group {
                if let id = request.titleId {
                    NavigationLink(value: Route.title(id)) { info(s) }
                } else {
                    NavigationLink(value: Route.tmdbTitle(mediaType: request.mediaType, tmdbId: request.tmdbId)) { info(s) }
                }
            }
            .buttonStyle(FocusRingStyle(radius: 8))
            .accessibilityElement(children: .combine)
            .accessibilityHint(request.titleId == nil ? "Opens its page" : "Opens it")
            if request.status == "available", let id = request.titleId {
                Button { app.play(id) } label: { Label("Play", systemImage: "play.fill") }
                    .buttonStyle(SmallPrimaryStyle())
            }
        }
        .padding(.vertical, Metrics.pick(10, tv: 16))
    }

    private func info(_ s: (dot: Color, label: String)) -> some View {
        HStack(spacing: 12) {
            Palette.fill
                .frame(width: Metrics.pick(36, tv: 64), height: Metrics.pick(54, tv: 96))
                .overlay { CachedImage(url: request.poster.flatMap(URL.init(string:)), loaded: $loaded) }
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(request.title)
                    .bodyText(Metrics.pick(15, tv: 24), weight: 600)
                    .foregroundStyle(Palette.ink)
                    .lineLimit(1)
                StatusDot(color: s.dot, label: s.label)
                RequestProgressView(progress: request.progress)
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
    }
}

/// What's yours: My List, Downloads & Requests, then everything else to browse.
struct MyStuffView: View {
    @Environment(AppModel.self) private var app
    @State private var list = Loadable<Page<TitleCard>>()
    @State private var loved = Loadable<Page<TitleCard>>()
    @State private var waiting = Loadable<[WantedItem]>()
    @State private var requests = Loadable<[MediaRequest]>()
    @State private var showSettings = false
    @State private var joining = false

    private var browse: [AppSection] {
        let visible = Set(app.visibleSections)
        return [.collections, .anime, .shows, .movies, .music, .books, .courses, .youtube, .playlists, .photos, .requests].filter { visible.contains($0) }
    }

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(22, tv: 40)) {
                header.padding(.horizontal, Metrics.gutter)
                Button { joining = true } label: { Label("Join a watch party", systemImage: "person.2") }
                    .buttonStyle(SecondaryButtonStyle())
                    .padding(.horizontal, Metrics.gutter)
                // My List
                VStack(alignment: .leading, spacing: 10) {
                    NavigationLink(value: Route.section(.watchlist)) { RowTitleLink(title: "My List") }
                        .buttonStyle(.plain)
                        .padding(.horizontal, Metrics.gutter)
                    if let items = list.value?.items, !items.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            LazyHStack(spacing: Metrics.rowSpacing) {
                                ForEach(items.prefix(20)) { t in
                                    NavigationLink(value: Route.title(t.id)) {
                                        ArtView(art: t.art, title: t.title, shape: .poster, titleSize: 14, pixelWidth: 300)
                                            .frame(width: Metrics.posterWidth, height: Metrics.posterHeight)
                                            .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                                    }
                                    .buttonStyle(FocusRingStyle(radius: Radius.poster))
                                    .accessibilityLabel(t.title)
                                }
                            }
                            .padding(.horizontal, Metrics.gutter)
                        }
                        .scrollClipDisabled()
                    } else if list.value != nil {
                        Text("Nothing saved yet. Press + on anything to keep it here.")
                            .bodyText(14)
                            .foregroundStyle(Palette.ink2)
                            .padding(.horizontal, Metrics.gutter)
                    }
                }
                // Put on My List before the library had it: it moves there when it arrives
                if let items = waiting.value, !items.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        SectionTitle("Coming to My List").padding(.horizontal, Metrics.gutter)
                        ScrollView(.horizontal, showsIndicators: false) {
                            LazyHStack(spacing: Metrics.rowSpacing) {
                                ForEach(items) { w in
                                    NavigationLink(value: Route.tmdbTitle(mediaType: w.mediaType, tmdbId: w.tmdbId)) { WaitingPoster(item: w) }
                                        .buttonStyle(FocusRingStyle(radius: Radius.poster))
                                        .accessibilityLabel("\(w.title), not here yet")
                                }
                            }
                            .padding(.horizontal, Metrics.gutter)
                        }
                        .scrollClipDisabled()
                    }
                }
                // Loved: what they hearted (Discover learns from it and stops suggesting it)
                VStack(alignment: .leading, spacing: 10) {
                    SectionTitle("Loved").padding(.horizontal, Metrics.gutter)
                    if let items = loved.value?.items, !items.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            LazyHStack(spacing: Metrics.rowSpacing) {
                                ForEach(items.prefix(40)) { t in
                                    NavigationLink(value: Route.title(t.id)) {
                                        ArtView(art: t.art, title: t.title, shape: .poster, titleSize: 14, pixelWidth: 300)
                                            .frame(width: Metrics.posterWidth, height: Metrics.posterHeight)
                                            .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                                    }
                                    .buttonStyle(FocusRingStyle(radius: Radius.poster))
                                    .accessibilityLabel(t.title)
                                }
                            }
                            .padding(.horizontal, Metrics.gutter)
                        }
                        .scrollClipDisabled()
                    } else if loved.value != nil {
                        Text("Press the heart on anything you love: it lands here, and your recommendations learn from it.")
                            .bodyText(14)
                            .foregroundStyle(Palette.ink2)
                            .padding(.horizontal, Metrics.gutter)
                    }
                }
                // Downloads & Requests
                VStack(alignment: .leading, spacing: 2) {
                    NavigationLink(value: Route.section(.downloads)) { RowTitleLink(title: app.requestsStatus?.enabled == true ? "Downloads & Requests" : "Downloads") }
                        .buttonStyle(.plain)
                    NavigationLink(value: Route.section(.downloads)) {
                        HStack(spacing: 12) {
                            Image(systemName: "arrow.down.circle")
                                .font(.system(size: 18, weight: .medium))
                                .foregroundStyle(Palette.ink2)
                                .frame(width: 64, height: 36)
                                .background(Palette.fill, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                            VStack(alignment: .leading, spacing: 3) {
                                Text("Downloads").bodyText(15, weight: 600).foregroundStyle(Palette.ink)
                                Text("Watch on the plane: saved on this device").bodyText(12.5, style: .caption1).foregroundStyle(Palette.ink2)
                            }
                            Spacer()
                            Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.ink3)
                        }
                        .padding(.vertical, 10)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    if app.requestsStatus?.enabled == true {
                        ForEach((requests.value ?? []).prefix(5)) { r in
                            RequestLine(request: r)
                                .overlay(alignment: .top) { Rectangle().fill(Palette.hairline).frame(height: 0.5) }
                        }
                        NavigationLink(value: Route.section(.requests)) {
                            Text("All your requests")
                                .bodyText(14, weight: 600)
                                .foregroundStyle(Palette.ink2)
                                .frame(minHeight: 44)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                // Browse
                VStack(alignment: .leading, spacing: 10) {
                    SectionTitle("Browse")
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: Metrics.pick(104, pad: 150, tv: 260)), spacing: 8)], spacing: 8) {
                        ForEach(browse) { s in
                            NavigationLink(value: Route.section(s)) { Tile(title: s.title, symbol: s.symbol) }
                                .buttonStyle(FocusRingStyle(radius: 14))
                        }
                        ForEach(app.otherLibraries) { lib in
                            NavigationLink(value: Route.library(lib)) { Tile(title: lib.name, symbol: lib.kind.symbol) }
                                .buttonStyle(FocusRingStyle(radius: 14))
                        }
                    }
                }
                .padding(.horizontal, Metrics.gutter)
            }
            .padding(.top, Metrics.pick(8, tv: 0))
            .padding(.bottom, 40)
        }
        .ambientPage()
        .task(id: app.refreshToken) {
            await list.run(app: app) { try await $0.watchlist(limit: 20) }
            await loved.run(app: app) { try await $0.favorites(limit: 40) }
            await waiting.run(app: app) { try await $0.wanted() }
            if app.requestsStatus?.enabled == true { await requests.run(app: app) { try await $0.myRequests() } }
        }
        .sheet(isPresented: $joining) { JoinPartySheet() }
        .sheet(isPresented: $showSettings) {
            NavigationStack {
                SettingsView()
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) { Button("Done") { showSettings = false } }
                    }
            }
            .preferredColorScheme(.dark)
            .tint(app.accentColor)
            .environment(\.accent, app.accentColor)
        }
    }

    private var header: some View {
        HStack(spacing: 12) {
            ProfileAvatar(profile: app.profile, size: 46, fontSize: 19)
            VStack(alignment: .leading, spacing: 0) {
                Text(app.profile?.name ?? "You")
                    .display(22, weight: 600)
                    .foregroundStyle(Palette.ink)
                    .accessibilityAddTraits(.isHeader)
                Button { app.switchProfile() } label: {
                    HStack(spacing: 3) {
                        Text("Switch profile")
                        Image(systemName: "chevron.down").font(.system(size: 11, weight: .semibold))
                    }
                    .bodyText(13, weight: 500)
                    .foregroundStyle(Palette.ink2)
                    .frame(minHeight: 30)
                }
                .buttonStyle(.plain)
                NavigationLink(value: Route.tune) {
                    HStack(spacing: 5) {
                        Image(systemName: "heart")
                        Text("Tune your recommendations")
                    }
                    .bodyText(13, weight: 500)
                    .foregroundStyle(Palette.ink2)
                    .frame(minHeight: 30)
                }
                .buttonStyle(.plain)
                Button { app.showServers = true } label: {
                    HStack(spacing: 3) {
                        Text("Switch server")
                        Image(systemName: "chevron.down").font(.system(size: 11, weight: .semibold))
                    }
                    .bodyText(13, weight: 500)
                    .foregroundStyle(Palette.ink2)
                    .frame(minHeight: 30)
                }
                .buttonStyle(.plain)
            }
            Spacer()
            Button { showSettings = true } label: {
                Image(systemName: "gearshape")
                    .font(.system(size: 20, weight: .medium))
                    .foregroundStyle(Palette.ink2)
                    .frame(width: 44, height: 44)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Settings")
        }
    }

    private struct Tile: View {
        let title: String
        let symbol: String

        var body: some View {
            VStack(alignment: .leading, spacing: 14) {
                Image(systemName: symbol)
                    .font(.system(size: Metrics.pick(17, tv: 30), weight: .medium))
                    .foregroundStyle(Palette.ink2)
                Text(title)
                    .bodyText(Metrics.pick(13.5, tv: 22), weight: 500)
                    .foregroundStyle(Palette.ink)
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity, minHeight: Metrics.pick(64, tv: 120), alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .background(Palette.fill, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .accessibilityElement(children: .combine)
        }
    }
}

/// A poster for something on My List that isn't here yet.
private struct WaitingPoster: View {
    let item: WantedItem
    @State private var loaded = false

    var body: some View {
        Palette.fill
            .frame(width: Metrics.posterWidth, height: Metrics.posterHeight)
            .overlay { CachedImage(url: item.poster.flatMap(URL.init(string:)), loaded: $loaded) }
            .overlay(alignment: .bottomLeading) {
                Text("Not here yet")
                    .bodyText(Metrics.pick(10, tv: 16), weight: 600, style: .caption2)
                    .foregroundStyle(Palette.ink)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 3)
                    .background(Palette.night.opacity(0.78), in: Capsule())
                    .padding(6)
            }
            .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
    }
}
