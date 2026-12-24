import SwiftUI
import TachyonKit

// MARK: - Live TV > Networks (the web's layout: an "on now" hero, network tiles, a shelf per network)

private extension Color {
    /// The network's own colour, or the viewer's accent when it has none.
    static func network(_ hex: String?, fallback: Color) -> Color {
        guard let hex, hex.hasPrefix("#"), hex.count == 7 else { return fallback }
        return Color(hex: hex)
    }
}

private func clock(_ d: Date?) -> String {
    d?.formatted(date: .omitted, time: .shortened) ?? ""
}

/// A channel's or network's logo, or `fallback` until (or unless) it loads.
private struct LiveLogo<Fallback: View>: View {
    @Environment(AppModel.self) private var app
    let channelId: String
    let logo: String?
    var width: Int = 320
    @ViewBuilder var fallback: Fallback
    @State private var loaded = false

    var body: some View {
        ZStack {
            if !loaded { fallback }
            CachedImage(url: app.client?.channelLogoURL(channelId: channelId, logo: logo, width: width), loaded: $loaded, fit: true)
        }
    }
}

private struct NetworkMark: View {
    let network: LiveNetwork
    var body: some View {
        LiveLogo(channelId: network.logoChannelId ?? "", logo: network.logoChannelId == nil ? nil : network.logo) {
            Text(String(network.name.prefix(1)).uppercased())
                .display(Metrics.pick(22, tv: 40), weight: 700)
                .foregroundStyle(Palette.text)
        }
    }
}

/// A programme picture on the network's colour; the channel's logo while there is none.
private struct AiringArt: View {
    @Environment(AppModel.self) private var app
    let channel: Channel
    let programme: Programme?
    var width: Int = 640
    @State private var loaded = false

    var body: some View {
        let tint = Color.network(channel.network?.colour, fallback: Palette.accentDefault)
        ZStack {
            Palette.night
            LinearGradient(colors: [tint.opacity(0.45), tint.opacity(0.12)], startPoint: .topLeading, endPoint: .bottomTrailing)
            if !loaded {
                LiveLogo(channelId: channel.id, logo: channel.logo, width: 240) {
                    Text(channel.name).bodyText(Metrics.pick(14, tv: 22), weight: 700).foregroundStyle(Palette.text).lineLimit(2).multilineTextAlignment(.center)
                }
                .padding(Metrics.pick(18, tv: 36))
            }
            GeometryReader { geo in
                CachedImage(url: app.client?.mediaURL(programme?.icon, width: width), loaded: $loaded)
                    .frame(width: geo.size.width, height: geo.size.height)
                    .clipped()
            }
        }
        .accessibilityHidden(true)
    }
}

// MARK: - A card for what a channel is showing

struct LiveAiringCard: View {
    let channel: Channel
    let now: Date

    var body: some View {
        let p = channel.airing(at: now)
        let w = Metrics.landscapeWidth
        VStack(alignment: .leading, spacing: Metrics.pick(6, tv: 10)) {
            AiringArt(channel: channel, programme: p, width: 480)
                .frame(width: w, height: Metrics.landscapeHeight)
                .overlay(alignment: .bottom) {
                    if let p { ProgressBar(value: p.fraction(at: now), height: Metrics.pick(3, tv: 5)).environment(\.accent, Palette.live) }
                }
                .overlay(alignment: .topLeading) {
                    if p != nil { LiveBadge().padding(Metrics.pick(6, tv: 10)) }
                }
                .clipShape(RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous))
            Text(p?.title ?? "No guide data")
                .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
                .foregroundStyle(Palette.text)
                .lineLimit(1)
            Text("\(channel.name)\(p.map { " \u{00B7} until \(clock($0.stopDate))" } ?? "")")
                .bodyText(Metrics.pick(12, tv: 19), style: .caption1)
                .foregroundStyle(Palette.muted)
                .lineLimit(1)
            if let n = channel.next {
                Text("Then \(n.title)")
                    .bodyText(Metrics.pick(12, tv: 19), style: .caption1)
                    .foregroundStyle(Palette.muted.opacity(0.8))
                    .lineLimit(1)
            }
        }
        .frame(width: w, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(channel.name)\(p.map { ": \($0.title), until \(clock($0.stopDate))" } ?? ", no guide data")")
        .accessibilityHint("Watches live")
    }
}

private struct LiveBadge: View {
    var body: some View {
        Text("LIVE")
            .bodyText(Metrics.pick(10, tv: 16), weight: 800, style: .caption2)
            .foregroundStyle(.white)
            .padding(.horizontal, Metrics.pick(7, tv: 12))
            .padding(.vertical, Metrics.pick(3, tv: 5))
            .background(Capsule().fill(Palette.live))
    }
}

// MARK: - The "on now" hero

private struct OnNowHero: View {
    @Environment(AppModel.self) private var app
    let featured: FeaturedAiring
    let now: Date
    @State private var recorded = false
    @State private var busy = false
    @State private var message: String?

    private var canRecord: Bool { app.liveStatus?.canRecord ?? true }

    var body: some View {
        let p = featured.programme
        let c = featured.channel
        let meta = ([p.categories.first] .compactMap { $0 } + ["started \(clock(p.startDate))", "until \(clock(p.stopDate))"]).joined(separator: " \u{00B7} ")
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
                HStack(spacing: 10) {
                    LiveBadge()
                    LiveLogo(channelId: c.id, logo: c.logo, width: 240) {
                        Text(c.name).bodyText(Metrics.pick(13, tv: 20), weight: 700).foregroundStyle(Palette.text)
                    }
                    .frame(height: Metrics.pick(22, pad: 26, tv: 44))
                    .frame(maxWidth: Metrics.pick(90, tv: 180))
                    Text("Channel \(c.number)").bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                }
                Text(p.title)
                    .display(Metrics.pick(26, pad: 34, tv: 56), weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                    .lineLimit(2)
                Text(meta + (c.next.map { ". Then \($0.title) at \(clock($0.startDate))." } ?? "."))
                    .bodyText(Metrics.pick(13, pad: 15, tv: 22), style: .subheadline)
                    .foregroundStyle(Palette.soft)
                    .lineLimit(2)
                ProgressBar(value: p.fraction(at: now), height: Metrics.pick(4, tv: 6)).environment(\.accent, Palette.live)
                    .clipShape(Capsule())
                    .frame(maxWidth: Metrics.pick(360, pad: 520, tv: 800))
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Metrics.pick(10, tv: 18)) { watch(c); record(p); more(c) }
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(spacing: Metrics.pick(10, tv: 18)) { watch(c); record(p) }
                        more(c)
                    }
                }
                if let message { Text(message).bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.soft) }
        }
        .padding(Metrics.pick(16, pad: 24, tv: 48))
        .padding(.top, Metrics.pick(120, pad: 180, tv: 260))
        .frame(maxWidth: .infinity, alignment: .bottomLeading)
        .background {
            ZStack {
                AiringArt(channel: c, programme: p, width: 1280)
                LinearGradient(colors: [.clear, Palette.night.opacity(0.55), Palette.night.opacity(0.92)], startPoint: .top, endPoint: .bottom)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: Metrics.pick(16, tv: 24), style: .continuous))
        .padding(.horizontal, Metrics.gutter)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("On now: \(p.title) on \(c.name)")
    }

    private func watch(_ c: Channel) -> some View {
        Button { app.playLive(c.id) } label: { Label("Watch live", systemImage: "play.fill").lineLimit(1).fixedSize() }
            .buttonStyle(PrimaryButtonStyle())
    }

    @ViewBuilder
    private func record(_ p: Programme) -> some View {
        if canRecord {
            let state = p.recordingState.map { $0 != .cancelled && $0 != .other } ?? false
            Button { Task { await record(p) } } label: {
                Label(recorded || state ? "Recording scheduled" : "Record", systemImage: "record.circle").lineLimit(1).fixedSize()
            }
            .buttonStyle(SecondaryButtonStyle())
            .disabled(busy || recorded || state)
        }
    }

    @ViewBuilder
    private func more(_ c: Channel) -> some View {
        if let n = c.network {
            NavigationLink(value: Route.liveNetwork(n.id)) { Text("More on \(n.name)").lineLimit(1).fixedSize() }
                .buttonStyle(SecondaryButtonStyle())
        }
    }

    private func record(_ p: Programme) async {
        guard let client = app.client else { return }
        busy = true
        defer { busy = false }
        do {
            let r = try await client.record(programmeId: p.id)
            recorded = true
            message = r.state == .conflict ? "Scheduled with a conflict: \(r.detail ?? "no free tuner at that time")." : nil
        } catch {
            message = error.localizedDescription
            app.handle(error)
        }
    }
}

// MARK: - Network tiles

private struct NetworkTile: View {
    @Environment(AppModel.self) private var app
    let network: LiveNetwork

    var body: some View {
        let tint = Color.network(network.colour, fallback: Palette.accentDefault)
        let w = Metrics.pick(150, pad: 190, tv: 330)
        VStack(alignment: .leading, spacing: Metrics.pick(6, tv: 12)) {
            NetworkMark(network: network)
                .frame(height: Metrics.pick(34, pad: 40, tv: 70), alignment: .leading)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(network.name).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(1)
            Text(network.countsLabel).bodyText(Metrics.pick(11, tv: 18), style: .caption2).foregroundStyle(Palette.muted).lineLimit(1)
            HStack(spacing: 4) {
                ForEach(Array(network.thumbs.prefix(3).enumerated()), id: \.offset) { _, t in
                    ThumbPic(url: app.client?.mediaURL(t, width: 240))
                }
            }
            .frame(height: Metrics.pick(26, tv: 48))
        }
        .padding(Metrics.pick(12, tv: 22))
        .frame(width: w, alignment: .leading)
        .background(
            ZStack {
                Palette.surface
                LinearGradient(colors: [tint.opacity(0.5), tint.opacity(0.12)], startPoint: .topLeading, endPoint: .bottomTrailing)
            }
        )
        .clipShape(RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 22), style: .continuous))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(network.name), \(network.countsLabel)")
    }
}

private struct ThumbPic: View {
    let url: URL?
    @State private var loaded = false
    var body: some View {
        ZStack {
            Color.white.opacity(0.08)
            CachedImage(url: url, loaded: $loaded)
        }
        .aspectRatio(16.0 / 9.0, contentMode: .fit)
        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
    }
}

// MARK: - The Networks tab

struct LiveNetworksView: View {
    @Environment(AppModel.self) private var app
    let networks: [LiveNetwork]
    let loaded: Bool
    @State private var now = Date()

    var body: some View {
        ScrollView {
            if !loaded {
                Spinner()
            } else if networks.isEmpty {
                ErrorBanner(message: "No networks yet. Add a tuner on the server, or try another search.")
            } else {
                let featured = FeaturedAiring.pick(from: networks.flatMap(\.preview), now: now)
                LazyVStack(alignment: .leading, spacing: Metrics.pick(18, tv: 36)) {
                    if let featured { OnNowHero(featured: featured, now: now) }
                    VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
                        sectionTitle("Networks")
                        ScrollView(.horizontal, showsIndicators: false) {
                            LazyHStack(spacing: Metrics.rowSpacing) {
                                ForEach(networks) { n in
                                    NavigationLink(value: Route.liveNetwork(n.id)) { NetworkTile(network: n) }
                                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(14, tv: 22)))
                                }
                            }
                            .padding(.horizontal, Metrics.gutter)
                            .padding(.vertical, 8)
                        }
                        .scrollClipDisabled()
                    }
                    ForEach(networks.filter { !$0.preview.isEmpty }) { n in shelf(n) }
                }
                .padding(.bottom, 40)
            }
        }
        .task {
            // the bars and "until" times move on
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(30))
                now = Date()
            }
        }
    }

    private func sectionTitle(_ s: String) -> some View {
        Text(s).display(Metrics.pick(20, pad: 24, tv: 36), weight: 700).foregroundStyle(Palette.text)
            .padding(.horizontal, Metrics.gutter)
            .accessibilityAddTraits(.isHeader)
    }

    private func shelf(_ n: LiveNetwork) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
            HStack(spacing: 12) {
                NetworkMark(network: n).frame(width: Metrics.pick(40, tv: 72), height: Metrics.pick(24, tv: 44))
                Text(n.name).display(Metrics.pick(20, pad: 24, tv: 36), weight: 700).foregroundStyle(Palette.text).lineLimit(1)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 8)
                NavigationLink(value: Route.liveNetwork(n.id)) {
                    Text("See all \(n.channelCount.formatted())")
                        .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
                        .foregroundStyle(Palette.muted)
                        .padding(.horizontal, Metrics.pick(4, tv: 14))
                }
                .buttonStyle(FocusRingStyle(radius: Metrics.pick(10, tv: 16)))
            }
            .padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(n.preview) { c in
                        Button { app.playLive(c.id) } label: { LiveAiringCard(channel: c, now: now) }
                            .buttonStyle(FocusRingStyle(radius: Radius.landscape))
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 8)
            }
            .scrollClipDisabled()
        }
    }
}

// MARK: - One network

struct LiveNetworkView: View {
    @Environment(AppModel.self) private var app
    let id: String
    @State private var page: LiveNetworkPage?
    @State private var channels: [Channel] = []
    @State private var total = 0
    @State private var categories: [ChannelCategory] = []
    @State private var category = ""
    @State private var search = ""
    @State private var query = ""
    @State private var loaded = false
    @State private var loadingMore = false
    @State private var error: String?
    @State private var now = Date()

    private static let size = 30
    private struct Load: Hashable { var category: String; var query: String }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 24)) {
                header
                if categories.count > 1 {
                    ChipBar(options: [("", "All")] + categories.filter { $0.name != "Geo-blocked" }.prefix(24).map { ($0.name, "\($0.name) \($0.count)") }, selection: $category)
                }
                if categories.count > 1 || (page?.channelCount ?? 0) > 30 || !query.isEmpty { searchField }
                if let e = error, channels.isEmpty {
                    ErrorBanner(message: e) { Task { await reload() } }
                } else if !loaded {
                    Spinner()
                } else if channels.isEmpty {
                    ErrorBanner(message: query.isEmpty ? "No channels here." : "No channel matches \u{201C}\(query)\u{201D}.")
                } else {
                    sectionTitle
                    LazyVStack(spacing: Metrics.pick(8, tv: 16)) {
                        ForEach(channels) { c in
                            LiveNetworkRow(channel: c, now: now)
                                .onAppear {
                                    if channels.count < total, c.id == channels[max(0, channels.count - 8)].id { Task { await loadMore() } }
                                }
                        }
                        if loadingMore { Spinner() }
                    }
                    .padding(.horizontal, Metrics.gutter)
                }
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .pushedScreen()
        .task(id: app.refreshToken) { await reload() }
        .task(id: Load(category: category, query: query)) { if loaded { await reload() } }
        .task(id: search) {
            try? await Task.sleep(for: .milliseconds(350))
            if !Task.isCancelled, search != query { query = search }
        }
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(30))
                now = Date()
            }
        }
    }

    private var network: LiveNetwork {
        LiveNetwork(id: id, name: page?.name ?? "Live TV", colour: page?.colour, channelCount: page?.channelCount ?? 0, onNowCount: page?.onNowCount ?? 0, logo: page?.logo, logoChannelId: page?.logoChannelId)
    }

    private var header: some View {
        HStack(spacing: Metrics.pick(14, tv: 28)) {
            NetworkMark(network: network)
                .frame(width: Metrics.pick(64, pad: 90, tv: 180), height: Metrics.pick(40, pad: 56, tv: 110))
            VStack(alignment: .leading, spacing: 4) {
                Text(page?.name ?? " ").display(Metrics.pick(28, pad: 36, tv: 60), weight: 700, scaled: true).foregroundStyle(Palette.text).lineLimit(2)
                    .accessibilityAddTraits(.isHeader)
                if page != nil { Text(network.countsLabel).bodyText(Metrics.pick(14, tv: 22), style: .subheadline).foregroundStyle(Palette.muted) }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, Metrics.pick(8, tv: 12))
    }

    private var sectionTitle: some View {
        HStack(spacing: 6) {
            Text(category.isEmpty ? "On now" : category).display(Metrics.pick(20, pad: 24, tv: 36), weight: 700).foregroundStyle(Palette.text)
            if !category.isEmpty || !query.isEmpty { Text("\u{00B7} \(total.formatted())").bodyText(Metrics.pick(16, tv: 26)).foregroundStyle(Palette.muted) }
        }
        .padding(.horizontal, Metrics.gutter)
        .accessibilityAddTraits(.isHeader)
    }

    private var searchField: some View {
        HStack(spacing: 12) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.muted).accessibilityHidden(true)
            TextField("Find a channel in \(page?.name ?? "this network")", text: $search)
                .bodyText(Metrics.pick(16, tv: 26))
                .foregroundStyle(Palette.text)
                #if os(iOS)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                #endif
                .accessibilityLabel("Find a channel")
        }
        .padding(.horizontal, Metrics.pick(14, tv: 24))
        .padding(.vertical, Metrics.pick(10, tv: 16))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 18), style: .continuous), weight: .thin)
        .frame(maxWidth: Metrics.isTV ? 1100 : .infinity, alignment: .leading)
        .padding(.horizontal, Metrics.gutter)
    }

    private func reload() async {
        guard let client = app.client else { return }
        let at = Load(category: category, query: query)
        do {
            let r = try await client.liveNetwork(id: id, category: category.isEmpty ? nil : category, query: query, offset: 0, limit: Self.size)
            if Task.isCancelled { return }
            if page == nil || at.category.isEmpty && at.query.isEmpty { page = r; if let c = r.categories { categories = c } }
            else if page != nil, categories.isEmpty, let c = r.categories { categories = c }
            channels = r.channels
            total = r.total ?? r.channels.count
            error = nil
        } catch {
            if Task.isCancelled { return }
            self.error = error.localizedDescription
            app.handle(error)
        }
        loaded = true
    }

    private func loadMore() async {
        guard let client = app.client, !loadingMore, channels.count < total else { return }
        loadingMore = true
        defer { loadingMore = false }
        let at = Load(category: category, query: query)
        if let r = try? await client.liveNetwork(id: id, category: category.isEmpty ? nil : category, query: query, offset: channels.count, limit: Self.size),
           at == Load(category: category, query: query) {
            let have = Set(channels.map(\.id))
            channels += r.channels.filter { !have.contains($0.id) }
            total = r.total ?? total
        }
    }
}

/// A channel in a network's page: its picture, what is on now and then, Watch and Record.
private struct LiveNetworkRow: View {
    @Environment(AppModel.self) private var app
    let channel: Channel
    let now: Date
    @State private var recorded = false
    @State private var busy = false

    var body: some View {
        let p = channel.airing(at: now)
        HStack(spacing: Metrics.pick(10, tv: 20)) {
            Button { app.playLive(channel.id) } label: {
                HStack(spacing: Metrics.pick(12, tv: 24)) {
                    AiringArt(channel: channel, programme: p, width: 480)
                        .frame(width: Metrics.pick(120, pad: 180, tv: 300), height: Metrics.pick(68, pad: 101, tv: 169))
                        .overlay(alignment: .bottom) {
                            if let p { ProgressBar(value: p.fraction(at: now), height: Metrics.pick(3, tv: 5)).environment(\.accent, Palette.live) }
                        }
                        .clipShape(RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous))
                    VStack(alignment: .leading, spacing: 3) {
                        HStack(spacing: 6) {
                            if p != nil { LiveBadge() }
                            Text(p.map { "until \(clock($0.stopDate))" } ?? "No guide data").foregroundStyle(Palette.muted)
                        }
                        .bodyText(Metrics.pick(12, tv: 19), style: .caption1)
                        if let p {
                            Text(p.title).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(2)
                            if let sub = p.subtitle ?? p.episodeNum { Text(sub).bodyText(Metrics.pick(12, tv: 19), style: .caption1).foregroundStyle(Palette.muted).lineLimit(1) }
                        }
                        Text("\(channel.number) \u{00B7} \(channel.name)").bodyText(Metrics.pick(12, tv: 19), style: .caption1).foregroundStyle(Palette.muted).lineLimit(1)
                        if let n = channel.next {
                            Text("Then at \(clock(n.startDate)): \(n.title)").bodyText(Metrics.pick(12, tv: 19), style: .caption1).foregroundStyle(Palette.muted.opacity(0.8)).lineLimit(1)
                        }
                    }
                    Spacer(minLength: 4)
                }
                .padding(Metrics.pick(8, tv: 14))
                .glassSurface(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), weight: .thick)
            }
            .buttonStyle(FocusRingStyle(radius: 14))
            .accessibilityLabel("Watch \(channel.name)\(p.map { ": \($0.title)" } ?? "")")
            if let p, app.liveStatus?.canRecord ?? true {
                let state = p.recordingState.map { $0 != .cancelled && $0 != .other } ?? false
                Button { Task { await record(p) } } label: {
                    Image(systemName: recorded || state ? "checkmark.circle.fill" : "record.circle")
                        .font(.system(size: Metrics.pick(22, tv: 34)))
                        .foregroundStyle(Palette.live)
                        .frame(width: Metrics.pick(44, tv: 80), height: Metrics.pick(44, tv: 80))
                }
                .buttonStyle(FocusRingStyle(radius: Metrics.pick(22, tv: 40)))
                .disabled(busy || recorded || state)
                .accessibilityLabel(recorded || state ? "Recording scheduled for \(p.title)" : "Record \(p.title)")
            }
        }
    }

    private func record(_ p: Programme) async {
        guard let client = app.client else { return }
        busy = true
        defer { busy = false }
        do {
            _ = try await client.record(programmeId: p.id)
            recorded = true
        } catch {
            app.handle(error)
        }
    }
}
