import SwiftUI
import TachyonKit

/// A chart as a row of ranked posters, Netflix style. In the library: opens the title. Not:
/// a sheet with its story, the trailer and Request.
struct ChartRow: View {
    @Environment(AppModel.self) private var app
    let chart: Chart
    /// The title opens New & Hot (Home's Top 10).
    var seeAll = false
    @State private var open: ChartItem?

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            Group {
                if seeAll {
                    Button { app.requestedSection = .newHot } label: { RowTitleLink(title: chart.name) }
                        .buttonStyle(FocusRingStyle(radius: 8))
                } else {
                    SectionTitle(chart.name)
                }
            }
            .padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .bottom, spacing: Metrics.pick(4, tv: 10)) {
                    ForEach(chart.items) { item in
                        if let id = item.titleId {
                            NavigationLink(value: Route.title(id)) { ChartCard(item: item) }
                                .buttonStyle(FocusRingStyle(radius: Radius.poster))
                        } else {
                            Button { open = item } label: { ChartCard(item: item) }
                                .buttonStyle(FocusRingStyle(radius: Radius.poster))
                        }
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 14)
            }
            .scrollClipDisabled()
        }
        .sheet(item: $open) { item in
            ChartItemSheet(item: item)
        }
    }
}

/// A Netflix-style Top 10 numeral: heavy, as tall as the poster, dark inside with a grey outline.
struct RankNumeral: View {
    let n: Int
    /// The poster's height; the numeral matches it.
    let height: CGFloat

    var body: some View {
        let size = height * 1.12
        let w = max(1.5, height / 90)
        let font = tachyonFont(.display, size: size, weight: 800, style: .largeTitle, scaled: false)
        Text("\(n)")
            .font(font)
            .tracking(-size * 0.06)
            .foregroundStyle(Palette.night)
            .shadow(color: .white.opacity(0.5), radius: 0, x: w, y: 0)
            .shadow(color: .white.opacity(0.5), radius: 0, x: -w, y: 0)
            .shadow(color: .white.opacity(0.5), radius: 0, x: 0, y: w)
            .shadow(color: .white.opacity(0.5), radius: 0, x: 0, y: -w)
            .frame(height: height, alignment: .bottom)
            .offset(y: height * 0.12)
            .fixedSize()
            .accessibilityHidden(true)
    }
}

private struct ChartCard: View {
    let item: ChartItem
    @State private var loaded = false

    var body: some View {
        HStack(alignment: .bottom, spacing: -Metrics.posterWidth * (item.rank >= 10 ? 0.05 : 0.18)) {
            RankNumeral(n: item.rank, height: Metrics.posterHeight)
            Palette.fill
                .frame(width: Metrics.posterWidth, height: Metrics.posterHeight)
                .overlay { CachedImage(url: item.poster.flatMap(URL.init(string:)), loaded: $loaded) }
                .overlay(alignment: .bottomLeading) {
                    if item.titleId == nil {
                        Text("Not here yet")
                            .bodyText(Metrics.pick(10, tv: 16), weight: 600, style: .caption2)
                            .foregroundStyle(Palette.ink)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .background(Palette.night.opacity(0.78), in: Capsule())
                            .padding(6)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(item.rank). \(item.title)\(item.titleId == nil ? ", not in the library" : "")")
    }
}

/// Something the library doesn't have: what it is, its trailer, and Request.
struct ChartItemSheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let item: ChartItem
    @State private var loaded = false
    @State private var message: String?
    @State private var requested = false
    @State private var busy = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 26)) {
                HStack(alignment: .top, spacing: Metrics.pick(16, tv: 32)) {
                    Color.white.opacity(0.06)
                        .frame(width: Metrics.pick(110, tv: 220), height: Metrics.pick(165, tv: 330))
                        .overlay { CachedImage(url: item.poster.flatMap(URL.init(string:)), loaded: $loaded) }
                        .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                    VStack(alignment: .leading, spacing: 6) {
                        Text(item.title).display(Metrics.pick(22, tv: 40), weight: 700, scaled: true).foregroundStyle(Palette.text)
                        Text([item.year.map(String.init), item.mediaType == "tv" ? "Series" : "Film", item.season].compactMap { $0 }.joined(separator: " · "))
                            .bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.muted)
                        Text("Not in the library yet").bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.soft)
                    }
                }
                if let o = item.overview {
                    Text(o).bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.soft)
                }
                HStack(spacing: 12) {
                    Button("Watch trailer") { Task { await trailer() } }
                        .buttonStyle(SecondaryButtonStyle())
                    if app.requestsStatus?.canRequest == true {
                        Button(requested ? "Requested" : busy ? "Requesting…" : item.mediaType == "tv" ? "Request all seasons" : "Request") {
                            Task { await request() }
                        }
                        .buttonStyle(PrimaryButtonStyle())
                        .disabled(requested || busy)
                    }
                    Button("Close") { dismiss() }.buttonStyle(SecondaryButtonStyle())
                }
                if app.requestsStatus?.enabled != true {
                    Text("Requests aren't set up on this server: ask the admin to add it.")
                        .bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted)
                } else if requested {
                    Text("You'll get a notification when it's ready to watch.")
                        .bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted)
                }
                if let message {
                    Text(message).bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(.orange)
                }
            }
            .padding(Metrics.pick(22, tv: 60))
        }
        .background(Palette.bg)
        .presentationDetents([.medium, .large])
    }

    private func trailer() async {
        guard let client = app.client else { return }
        do {
            let key = try await client.chartTrailer(item)
            dismiss()
            app.playYouTube(key)
        } catch {
            message = "There's no trailer for this one."
        }
    }

    private func request() async {
        guard let client = app.client else { return }
        busy = true
        defer { busy = false }
        do {
            _ = try await client.createRequest(mediaType: item.mediaType, tmdbId: item.tmdbId)
            requested = true
        } catch {
            message = error.localizedDescription
        }
    }
}
