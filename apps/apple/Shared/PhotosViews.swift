import SwiftUI
import TachyonKit

private struct ViewerStart: Identifiable {
    let index: Int
    var id: Int { index }
}

struct PhotosView: View {
    @Environment(AppModel.self) private var app
    @State private var pager = Pager<PhotoCard>()
    @State private var viewer: ViewerStart?

    private var cell: CGFloat { Metrics.pick(100, pad: 130, tv: 260) }
    private var spacing: CGFloat { Metrics.pick(2, tv: 16) }
    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: cell), spacing: spacing)]
    }

    private let fetch: (TachyonClient, String?) async throws -> Page<PhotoCard> = { try await $0.photos(cursor: $1) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 20)) {
                ScreenTitle("Photos")
                if pager.items.isEmpty, pager.isLoading {
                    Spinner()
                } else if pager.items.isEmpty, let e = pager.error {
                    ErrorBanner(message: e) { Task { await reload() } }
                } else if pager.items.isEmpty {
                    ErrorBanner(message: "No photos yet. The server is still reading them.")
                } else {
                    LazyVGrid(columns: columns, spacing: spacing, pinnedViews: [.sectionHeaders]) {
                        ForEach(PhotoTimeline.sections(pager.items)) { section in
                            Section {
                                ForEach(section.photos) { photo in
                                    Button {
                                        if let i = pager.items.firstIndex(where: { $0.id == photo.id }) { viewer = ViewerStart(index: i) }
                                    } label: {
                                        PhotoThumb(photo: photo)
                                            .frame(height: cell)
                                            .clipped()
                                    }
                                    .buttonStyle(FocusRingStyle(radius: 6))
                                    .onAppear { pager.appeared(photo, app: app, fetch: fetch) }
                                }
                            } header: {
                                Text(PhotoTimeline.title(forDay: section.day))
                                    .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
                                    .foregroundStyle(Palette.text)
                                    .padding(.horizontal, Metrics.pick(8, tv: 12))
                                    .padding(.vertical, 6)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(Palette.bg.opacity(0.92))
                                    .accessibilityAddTraits(.isHeader)
                            }
                        }
                    }
                    .padding(.horizontal, Metrics.pick(2, tv: Metrics.gutter))
                    if pager.isLoading { Spinner() }
                }
            }
            .padding(.bottom, 40)
        }
        .background(Palette.bg)
        .task(id: app.refreshToken) { await reload() }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
        .fullScreenCover(item: $viewer) { start in
            PhotoViewer(photos: pager.items, start: start.index)
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
    }

    private func reload() async {
        pager.reset()
        await pager.loadMore(app: app, fetch: fetch)
    }
}

struct PhotoThumb: View {
    @Environment(AppModel.self) private var app
    let photo: PhotoCard
    @State private var loaded = false

    var body: some View {
        GeometryReader { geo in
            ZStack {
                Palette.surface2
                CachedImage(url: app.client?.mediaURL(photo.thumb, width: Metrics.isTV ? 480 : 320), loaded: $loaded)
                    .frame(width: geo.size.width, height: geo.size.height)
                    .clipped()
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Photo \(photo.name)")
        .accessibilityAddTraits(.isImage)
    }
}

/// Aspect-fit image from a URL (the grid uses fill).
private struct FitImage: View {
    let url: URL?
    @State private var image: UIImage?
    @State private var failed = false

    var body: some View {
        ZStack {
            if let image {
                Image(uiImage: image).resizable().scaledToFit()
            } else if failed {
                Image(systemName: "photo").font(.system(size: 40)).foregroundStyle(Palette.muted)
            } else {
                ProgressView().tint(.white)
            }
        }
        .task(id: url) {
            guard let url else { return }
            if let d = await ImageCache.shared.data(for: url), let img = UIImage(data: d) {
                image = img
            } else {
                failed = true
            }
        }
    }
}

struct PhotoViewer: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let photos: [PhotoCard]
    @State var index: Int

    init(photos: [PhotoCard], start: Int) {
        self.photos = photos
        _index = State(initialValue: start)
    }

    private func url(_ i: Int) -> URL? {
        guard photos.indices.contains(i) else { return nil }
        return app.client?.photoImageURL(id: photos[i].id, width: Metrics.isTV ? 1920 : 1280)
    }

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            #if os(iOS)
            TabView(selection: $index) {
                ForEach(Array(photos.enumerated()), id: \.offset) { i, _ in
                    ZoomablePhoto(url: url(i)).tag(i)
                }
            }
            .tabViewStyle(.page(indexDisplayMode: .never))
            .ignoresSafeArea()
            VStack {
                HStack {
                    Button { dismiss() } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 18, weight: .semibold))
                            .foregroundStyle(.white)
                            .frame(width: 44, height: 44)
                            .background(Color.black.opacity(0.45), in: Circle())
                    }
                    .accessibilityLabel("Close photo")
                    Spacer()
                    caption
                }
                Spacer()
            }
            .padding(12)
            #else
            FitImage(url: url(index))
                .ignoresSafeArea()
                .id(index)
            VStack {
                caption.padding(40)
                Spacer()
            }
            #endif
        }
        #if os(tvOS)
        .focusable()
        .onMoveCommand { direction in
            switch direction {
            case .left: if index > 0 { index -= 1 }
            case .right: if index + 1 < photos.count { index += 1 }
            default: break
            }
        }
        #endif
    }

    private var caption: some View {
        VStack(alignment: .trailing, spacing: 2) {
            if photos.indices.contains(index) {
                Text(photos[index].name).bodyText(Metrics.pick(13, tv: 22), weight: 600, style: .footnote).foregroundStyle(.white).lineLimit(1)
                Text("\(index + 1) of \(photos.count)").bodyText(Metrics.pick(12, tv: 20), style: .caption1).foregroundStyle(Palette.soft)
            }
        }
        .shadow(color: .black.opacity(0.6), radius: 3)
    }
}

#if os(iOS)
/// Pinch to zoom, double tap to reset.
private struct ZoomablePhoto: View {
    let url: URL?
    @State private var scale: CGFloat = 1
    @State private var base: CGFloat = 1

    var body: some View {
        FitImage(url: url)
            .scaleEffect(scale)
            .gesture(
                MagnifyGesture()
                    .onChanged { scale = max(1, min(5, base * $0.magnification)) }
                    .onEnded { _ in base = scale }
            )
            .onTapGesture(count: 2) {
                withAnimation { scale = 1; base = 1 }
            }
    }
}
#endif
