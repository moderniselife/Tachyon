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
    /// A fixed column (the list in New & Hot): the numeral sits at its trailing edge, and 10 is
    /// drawn a little smaller to fit, so every poster starts at the same place.
    var column: CGFloat? = nil

    var body: some View {
        let size = height * 1.12 * (column != nil && n >= 10 ? 0.6 : 1)
        let w = max(1.5, height / 90)
        let font = tachyonFont(.display, size: size, weight: 800, style: .title1, scaled: false)
        Text("\(n)")
            .font(font)
            .tracking(-size * 0.06)
            .foregroundStyle(Palette.night)
            .shadow(color: .white.opacity(0.5), radius: 0, x: w, y: 0)
            .shadow(color: .white.opacity(0.5), radius: 0, x: -w, y: 0)
            .shadow(color: .white.opacity(0.5), radius: 0, x: 0, y: w)
            .shadow(color: .white.opacity(0.5), radius: 0, x: 0, y: -w)
            .fixedSize()
            .frame(width: column, height: height, alignment: .bottomTrailing)
            .offset(y: column != nil && n >= 10 ? height * 0.07 : height * 0.12)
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
                        Text(ChartRequestState.badge(item))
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
        .accessibilityLabel("\(item.rank). \(item.title)\(item.titleId == nil ? ", \(ChartRequestState.badge(item).lowercased())" : "")")
    }
}

/// Something the library doesn't have: what it is, its trailer, and Request.
struct ChartItemSheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let item: ChartItem
    @State private var loaded = false
    @State private var message: String?
    /// What Request answered (`watching`: someone else had asked, so it's on the list).
    @State private var created: String?
    /// What the list button did.
    @State private var listed: Bool?
    @State private var busy = false

    private var st: ChartRequestState { ChartRequestState(item, created: created, listed: listed) }

    @State private var height: CGFloat = 420

    var body: some View {
        ScrollView {
            content
                .padding(.horizontal, Metrics.pick(20, tv: 60))
                .padding(.top, Metrics.pick(24, tv: 60))
                .padding(.bottom, Metrics.pick(12, tv: 60))
                .background {
                    GeometryReader { g in Color.clear.preference(key: SheetHeight.self, value: g.size.height) }
                }
        }
        .scrollBounceBehavior(.basedOnSize)
        .onPreferenceChange(SheetHeight.self) { height = $0 }
        #if os(tvOS)
        .background(Palette.bg)
        #else
        // the sheet is as tall as what's in it; the system draws its glass (docs/design.md)
        .presentationDetents([.height(min(max(height, 260), 640)), .large])
        .presentationDragIndicator(.visible)
        #endif
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(16, tv: 28)) {
            HStack(alignment: .top, spacing: Metrics.pick(14, tv: 32)) {
                Palette.fill
                    .frame(width: Metrics.pick(84, tv: 200), height: Metrics.pick(126, tv: 300))
                    .overlay { CachedImage(url: item.poster.flatMap(URL.init(string:)), loaded: $loaded) }
                    .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 6) {
                    Text(item.title)
                        .display(Metrics.pick(21, tv: 40), weight: 600, scaled: true)
                        .foregroundStyle(Palette.ink)
                        .lineLimit(3)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    Text([item.year.map(String.init), item.season ?? (item.mediaType == "tv" ? "Series" : "Film")].compactMap { $0 }.joined(separator: " · "))
                        .bodyText(Metrics.pick(13.5, tv: 22), style: .subheadline)
                        .foregroundStyle(Palette.ink2)
                        .lineLimit(2)
                    StatusDot(color: st.requested != .none || st.onList ? Palette.ready : Palette.wait, label: st.status)
                        .padding(.top, 2)
                }
                Spacer(minLength: 0)
            }
            if let o = item.overview, !o.isEmpty {
                Text(o)
                    .bodyText(Metrics.pick(14.5, tv: 24), style: .body)
                    .foregroundStyle(Palette.ink2)
                    .lineLimit(Metrics.isTV ? 6 : 5)
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(spacing: 10) {
                if app.requestsStatus?.canRequest == true || st.requested != .none {
                    Button { Task { await primaryAction() } } label: {
                        Label(busy ? "One moment…" : st.primary,
                              systemImage: st.primaryDone ? "checkmark" : st.requested == .others ? "bell" : "plus")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(st.primaryDone || busy)
                }
                HStack(spacing: 10) {
                    Button { Task { await setList(!st.onList) } } label: {
                        Label("My List", systemImage: st.onList ? "checkmark" : "plus").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(SecondaryButtonStyle())
                    .disabled(busy)
                    .accessibilityValue(st.onList ? "On your list" : "")
                    Button { Task { await trailer() } } label: {
                        Label("Trailer", systemImage: "play.fill").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(SecondaryButtonStyle())
                }
                #if os(tvOS)
                Button { dismiss() } label: { Text("Close").frame(maxWidth: .infinity) }
                    .buttonStyle(SecondaryButtonStyle())
                #endif
            }
            if app.requestsStatus?.enabled != true {
                Text("Requests aren't set up on this server: ask the admin to add it.")
                    .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.ink2)
            }
            if st.requested == .none && !st.onList {
                Text("My List: you'll get a notification when it arrives.")
                    .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.ink2)
            }
            if let message {
                Text(message).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.wait)
            }
        }
        #if os(tvOS)
        .frame(maxWidth: 900)
        .frame(maxWidth: .infinity)
        #endif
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

    private func primaryAction() async {
        if st.requested == .others { return await setList(true) }
        guard let client = app.client else { return }
        busy = true
        defer { busy = false }
        do {
            created = try await client.createRequest(mediaType: item.mediaType, tmdbId: item.tmdbId).status
        } catch {
            message = error.localizedDescription
        }
    }

    private func setList(_ on: Bool) async {
        guard let client = app.client else { return }
        busy = true
        defer { busy = false }
        do {
            try await client.setWanted(item, on: on)
            listed = on
        } catch {
            message = error.localizedDescription
        }
    }
}

private struct SheetHeight: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}
