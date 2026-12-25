import SwiftUI
import TachyonKit
import Observation

/// Cursor-paged list of any `Page<T>` endpoint.
@MainActor
@Observable
final class Pager<T: Decodable & Sendable & Identifiable> where T.ID: Hashable {
    var items: [T] = []
    var isLoading = false
    var finished = false
    var error: String?

    @ObservationIgnored private var cursor: String?
    @ObservationIgnored private var generation = 0

    func reset() {
        generation += 1
        items = []
        cursor = nil
        finished = false
        isLoading = false
        error = nil
    }

    func loadMore(app: AppModel, fetch: (TachyonClient, String?) async throws -> Page<T>) async {
        guard !isLoading, !finished, let client = app.client else { return }
        isLoading = true
        error = nil
        let gen = generation
        do {
            let page = try await fetch(client, cursor)
            guard gen == generation else { return }
            var seen = Set(items.map(\.id))
            items.append(contentsOf: page.items.filter { seen.insert($0.id).inserted })
            cursor = page.nextCursor
            finished = page.nextCursor == nil
        } catch {
            guard gen == generation, !Task.isCancelled else { return }
            self.error = error.localizedDescription
            app.handle(error)
        }
        if gen == generation { isLoading = false }
    }

    /// Call as each cell appears: loads the next page when the last few items are on screen.
    func appeared(_ item: T, app: AppModel, fetch: @escaping (TachyonClient, String?) async throws -> Page<T>) {
        guard let idx = items.firstIndex(where: { $0.id == item.id }), idx >= items.count - 12 else { return }
        Task { await loadMore(app: app, fetch: fetch) }
    }
}

// MARK: - Shared screen pieces

struct ScreenTitle: View {
    let text: String
    var subtitle: String?

    init(_ text: String, subtitle: String? = nil) {
        self.text = text
        self.subtitle = subtitle
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(text)
                .display(Metrics.pick(30, pad: 38, tv: 64), weight: 700, scaled: true)
                .foregroundStyle(Palette.text)
                .lineLimit(2)
                .accessibilityAddTraits(.isHeader)
            if let subtitle, !subtitle.isEmpty {
                Text(subtitle)
                    .bodyText(Metrics.pick(14, tv: 22), style: .subheadline)
                    .foregroundStyle(Palette.muted)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, Metrics.pick(8, tv: 12))
    }
}

/// Horizontal row of selectable chips (tab switcher).
struct ChipBar<Value: Hashable>: View {
    let options: [(Value, String)]
    @Binding var selection: Value

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Metrics.pick(8, tv: 12)) {
                ForEach(Array(options.enumerated()), id: \.offset) { _, option in
                    Button { selection = option.0 } label: { Chip(label: option.1, selected: option.0 == selection) }
                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                        .accessibilityAddTraits(option.0 == selection ? [.isButton, .isSelected] : [.isButton])
                }
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 10)
        }
        .scrollClipDisabled()
    }
}

/// A grid of title cards that open the title page.
struct TitleGrid: View {
    let titles: [TitleCard]
    var onAppear: ((TitleCard) -> Void)?

    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: Metrics.posterWidth), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    var body: some View {
        LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
            ForEach(titles) { item in
                NavigationLink(value: Route.title(item.id)) {
                    PosterCard(card: .title(item))
                }
                .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                .onAppear { onAppear?(item) }
            }
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.vertical, 12)
    }
}

extension View {
    /// A mini player above the tab bar while music is queued.
    func miniPlayerInset() -> some View {
        safeAreaInset(edge: .bottom, spacing: 0) { MiniPlayerBar() }
    }

    /// Pushed screens show a plain inline navigation bar on iPhone and iPad.
    func pushedScreen() -> some View {
        #if os(iOS)
        return self
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(.hidden, for: .navigationBar)
        #else
        return self
        #endif
    }

    /// The Share button of a title page: a round button at the top right of the
    /// page, opposite the back button, instead of one more button in the row of actions.
    /// Apple TV has no share sheet, so nothing is added there.
    @ViewBuilder
    func shareToolbarItem(url: URL?, title: String) -> some View {
        #if os(tvOS)
        self
        #else
        self.toolbar {
            if let url {
                ToolbarItem(placement: .primaryAction) {
                    ShareLink(item: url, subject: Text(title), message: Text("\(title) on Tachyon")) {
                        Image(systemName: "square.and.arrow.up")
                    }
                    .accessibilityLabel("Share \(title)")
                }
            }
        }
        #endif
    }
}

/// Rounded square mosaic of up to four artworks (collections and playlists).
struct Mosaic: View {
    let art: [Art]
    let title: String

    var body: some View {
        GeometryReader { geo in
            let shown = Array(art.prefix(4))
            if shown.count <= 1 {
                ArtView(art: shown.first ?? Art(poster: nil, backdrop: nil, thumb: nil, bg: "#1A1E2A", ink: "#F2F4F8"), title: title, shape: .poster, titleSize: Metrics.pick(15, tv: 22), pixelWidth: 340)
                    .frame(width: geo.size.width, height: geo.size.height)
            } else {
                let w = geo.size.width / 2
                let h = geo.size.height / 2
                VStack(spacing: 1) {
                    HStack(spacing: 1) {
                        tile(shown, 0, w, h)
                        tile(shown, 1, w, h)
                    }
                    HStack(spacing: 1) {
                        tile(shown, 2, w, h)
                        tile(shown, 3, w, h)
                    }
                }
            }
        }
        .aspectRatio(1, contentMode: .fit)
        .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius))
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private func tile(_ shown: [Art], _ i: Int, _ w: CGFloat, _ h: CGFloat) -> some View {
        if i < shown.count {
            ArtView(art: shown[i], title: "", shape: .poster, pixelWidth: 240).frame(width: w - 0.5, height: h - 0.5)
        } else {
            Palette.surface2.frame(width: w - 0.5, height: h - 0.5)
        }
    }
}
