import SwiftUI
import TachyonKit

/// A chart as a row of ranked posters, Netflix style. In the library: opens the title. Not:
/// its own page with the story, trailer, seasons and Request.
struct ChartRow: View {
    @Environment(AppModel.self) private var app
    let chart: Chart
    /// The title opens New & Hot (Home's Top 10).
    var seeAll = false

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            Group {
                if seeAll {
                    Button {
                        app.newHotTop = (chart.service ?? chart.id, chart.id.hasSuffix("-films"))
                        app.requestedSection = .newHot
                    } label: { RowTitleLink(title: chart.name) }
                        .buttonStyle(FocusRingStyle(radius: 8))
                } else {
                    SectionTitle(chart.name)
                }
            }
            .padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .bottom, spacing: Metrics.pick(4, tv: 10)) {
                    ForEach(chart.items) { item in
                        NavigationLink(value: item.route) { ChartCard(item: item) }
                            .buttonStyle(FocusRingStyle(radius: Radius.poster))
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 14)
            }
            .scrollClipDisabled()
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
        let number = Text("\(n)").font(font).tracking(-size * 0.06)
        number
            .foregroundColor(.clear)
            // The outline and the fill are painted into one picture. Never build an outline from
            // stacked shadows: rotating the iPhone then restarts it (docs/apple-rendering.md).
            .overlay {
                Canvas { context, canvas in
                    let centre = CGPoint(x: canvas.width / 2, y: canvas.height / 2)
                    let outline = context.resolve(number.foregroundColor(.white))
                    context.drawLayer { layer in
                        layer.opacity = 0.55
                        layer.drawLayer { copies in
                            for (dx, dy) in [(1.0, 0.0), (-1, 0), (0, 1), (0, -1), (0.7, 0.7), (-0.7, 0.7), (0.7, -0.7), (-0.7, -0.7)] {
                                copies.draw(outline, at: CGPoint(x: centre.x + dx * w, y: centre.y + dy * w), anchor: .center)
                            }
                        }
                    }
                    context.draw(context.resolve(number.foregroundColor(Palette.night)), at: centre, anchor: .center)
                }
                // Room for the outline and the tightened letters, without changing the layout.
                .padding(-size * 0.12)
            }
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

extension ChartItem {
    /// Where tapping it goes: the library's title page, or the full page for what isn't here.
    var route: Route {
        if let id = titleId { return .title(id) }
        return .tmdbTitle(mediaType: mediaType, tmdbId: tmdbId)
    }
}
