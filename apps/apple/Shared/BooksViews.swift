import SwiftUI
import TachyonKit
#if os(macOS)
import AppKit
#endif
#if os(iOS)
import SafariServices
#endif

#if os(iOS)
struct SafariView: UIViewControllerRepresentable {
    let url: URL

    func makeUIViewController(context: Context) -> SFSafariViewController {
        let vc = SFSafariViewController(url: url)
        vc.preferredControlTintColor = UIColor(red: 0.486, green: 0.612, blue: 1.0, alpha: 1)
        return vc
    }

    func updateUIViewController(_ vc: SFSafariViewController, context: Context) {}
}

private struct ReadTarget: Identifiable {
    let id = UUID()
    let url: URL
}
#endif

private enum BookFilter: Hashable {
    case all, ebook, comic, audiobook

    var kind: BookCard.BookKind? {
        switch self {
        case .all: return nil
        case .ebook: return .ebook
        case .comic: return .comic
        case .audiobook: return .audiobook
        }
    }
}

struct BooksView: View {
    @Environment(AppModel.self) private var app
    @State private var filter: BookFilter = Metrics.isTV ? .audiobook : .all
    @State private var pager = Pager<BookCard>()
    @State private var continuing: [BookCard] = []

    private var tile: CGFloat { Metrics.posterWidth }
    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: tile), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    private var options: [(BookFilter, String)] {
        [(.all, "All"), (.ebook, "Ebooks"), (.comic, "Comics"), (.audiobook, "Audiobooks")]
    }

    private func fetch(_ client: TachyonClient, _ cursor: String?) async throws -> Page<BookCard> {
        try await client.books(kind: filter.kind, cursor: cursor)
    }

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                ScreenTitle("Books")
                // Ebooks and comics open the web reader, which is not available on Apple TV.
                if !Metrics.isTV { ChipBar(options: options, selection: $filter) }
                if !continuing.isEmpty, filter == .all || filter == .audiobook {
                    VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
                        SectionTitle("Continue").padding(.horizontal, Metrics.gutter)
                        ScrollView(.horizontal, showsIndicators: false) {
                            LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                                ForEach(continuing) { b in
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
                if filter == .all || (Metrics.isTV && filter == .audiobook) {
                    BookPicksSection(tile: tile, audiobooksOnly: Metrics.isTV)
                }
                if pager.items.isEmpty, pager.isLoading {
                    Spinner()
                } else if pager.items.isEmpty, let e = pager.error {
                    ErrorBanner(message: e) { Task { await reload() } }
                } else if pager.items.isEmpty {
                    ErrorBanner(message: "No books here yet.")
                } else {
                    LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
                        ForEach(pager.items) { b in
                            NavigationLink(value: Route.book(b.id)) { BookTile(book: b, width: tile) }
                                .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                                .onAppear { pager.appeared(b, app: app, fetch: fetch) }
                        }
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, 12)
                    if pager.isLoading { Spinner() }
                }
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .loadTask(id: "\(filter)-\(app.refreshToken)") { await reload() }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
    }

    private func reload() async {
        pager.reset()
        await pager.loadMore(app: app, fetch: fetch)
        if let client = app.client {
            let all = (try? await client.continueBooks()) ?? []
            continuing = Metrics.isTV ? all.filter { $0.kind == .audiobook } : all
        }
    }
}

struct BookTile: View {
    let book: BookCard
    let width: CGFloat
    /// Set on search results: "Play" at the bottom-left of the cover.
    var pill: SearchPill?

    private var kindSymbol: String {
        switch book.kind {
        case .audiobook: return "headphones"
        case .comic: return "square.grid.2x2"
        default: return "book"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ArtView(art: book.art, title: book.title, shape: .poster, titleSize: Metrics.pick(14, tv: 22), pixelWidth: 420)
                .frame(width: width, height: width * 1.5)
                .overlay(alignment: .topTrailing) {
                    Image(systemName: kindSymbol)
                        .font(.system(size: Metrics.pick(11, tv: 18), weight: .semibold))
                        .foregroundStyle(.white)
                        .padding(5)
                        .background(Color.black.opacity(0.55), in: Circle())
                        .padding(6)
                }
                .overlay(alignment: .bottom) {
                    if let p = book.progress, p > 0, !book.finished { ProgressBar(value: p) }
                }
                .searchPill(pill)
                .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius))
            Text(book.title)
                .bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote)
                .foregroundStyle(Palette.text)
                .lineLimit(1)
                .frame(width: width, alignment: .leading)
            if let a = book.author {
                Text(a).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted).lineLimit(1).frame(width: width, alignment: .leading)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([book.title, book.author, book.kind == .audiobook ? "Audiobook" : nil, pill == nil ? nil : "in the library"].compactMap { $0 }.joined(separator: ", "))
    }
}

struct BookView: View {
    @Environment(AppModel.self) private var app
    let id: String
    @State private var detail = Loadable<BookDetail>()
    #if os(iOS)
    @State private var reading: ReadTarget?
    @State private var readingEpub: EpubTarget?
    #endif

    var body: some View {
        ScrollView {
            if let d = detail.value {
                content(d)
            } else if let e = detail.error {
                ErrorBanner(message: e) { Task { await load() } }
            } else {
                Spinner()
            }
        }
        .ambientPage()
        .task(id: app.refreshToken) { await load() }
        .pushedScreen()
        #if os(iOS)
        .coverScreen(item: $reading) { target in
            SafariView(url: target.url).ignoresSafeArea()
        }
        .coverScreen(item: $readingEpub) { target in
            EpubReaderView(bookId: target.id) { readingEpub = nil }
        }
        #endif
    }

    private func load() async { await detail.run(app: app) { try await $0.book(id: id) } }

    @ViewBuilder
    private func content(_ d: BookDetail) -> some View {
        let c = d.card
        VStack(alignment: .leading, spacing: Metrics.pick(16, tv: 28)) {
            HStack(alignment: .bottom, spacing: Metrics.pick(16, tv: 40)) {
                ArtView(art: c.art, title: c.title, shape: .poster, titleSize: 16, pixelWidth: 500)
                    .frame(width: Metrics.pick(120, pad: 170, tv: 280), height: Metrics.pick(180, pad: 255, tv: 420))
                    .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius + 2))
                VStack(alignment: .leading, spacing: Metrics.pick(6, tv: 14)) {
                    Text(c.title)
                        .display(Metrics.pick(24, pad: 34, tv: 56), weight: 700, scaled: true)
                        .foregroundStyle(Palette.text)
                        .lineLimit(4)
                        .accessibilityAddTraits(.isHeader)
                    if let a = c.author { Text(a).bodyText(Metrics.pick(16, tv: 26), weight: 500).foregroundStyle(app.accentColor) }
                    if let s = c.series {
                        Text(c.seriesIndex.map { "\(s) #\(Format.trimmedNumber($0))" } ?? s)
                            .bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.soft)
                    }
                    Text(c.meta).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                }
            }
            actions(d)
            RichDescription(blocks: d.descriptionRich, fallback: d.description, size: Metrics.pick(15, tv: 24))
            if c.kind == .audiobook, !d.chapters.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    SectionTitle("Chapters")
                    ForEach(d.chapters) { ch in
                        Button {
                            Task {
                                await app.openAudiobook(d)
                                app.audiobook.jump(to: ch)
                            }
                        } label: {
                            HStack {
                                Text(ch.title).foregroundStyle(Palette.text).lineLimit(1)
                                Spacer()
                                Text(Format.timecode(ms: ch.startMs)).foregroundStyle(Palette.muted).monospacedDigit()
                            }
                            .bodyText(Metrics.pick(15, tv: 24))
                            .padding(.horizontal, Metrics.pick(8, tv: 16))
                            .padding(.vertical, Metrics.pick(10, tv: 16))
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(FocusRingStyle(radius: 12))
                    }
                }
            }
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, 8)
        .padding(.bottom, 40)
    }

    @ViewBuilder
    private func actions(_ d: BookDetail) -> some View {
        HStack(spacing: Metrics.pick(10, tv: 18)) {
            primaryAction(d)
            #if !os(tvOS)
            if let url = app.client?.shareLink(.book, id: d.id, audiobook: d.card.kind == .audiobook) {
                ShareLink(item: url, subject: Text(d.card.title), message: Text("\(d.card.title) on Tachyon")) {
                    Label("Share", systemImage: "square.and.arrow.up")
                }
                .buttonStyle(SecondaryButtonStyle())
            }
            #endif
        }
    }

    @ViewBuilder
    private func primaryAction(_ d: BookDetail) -> some View {
        switch d.card.kind {
        case .audiobook:
            Button {
                Task { await app.openAudiobook(d) }
            } label: {
                Label((d.resume?.finished == false && d.resumeMs > 0) ? "Resume" : "Listen", systemImage: "headphones")
            }
            .buttonStyle(PrimaryButtonStyle())
        default:
            #if os(iOS)
            Button {
                if d.card.kind == .ebook, d.card.format.lowercased() == "epub" {
                    // EPUBs open in the built-in reader; PDFs and comics still in the web reader
                    readingEpub = EpubTarget(id: d.id)
                } else if let url = app.client?.readerSessionURL(bookId: d.id) {
                    reading = ReadTarget(url: url)
                }
            } label: {
                Label("Read", systemImage: d.card.kind == .comic ? "book.pages" : "book")
            }
            .buttonStyle(PrimaryButtonStyle())
            #elseif os(macOS)
            // The web reader, in the Mac's browser.
            Button {
                if let url = app.client?.readerSessionURL(bookId: d.id) { NSWorkspace.shared.open(url) }
            } label: {
                Label("Read", systemImage: d.card.kind == .comic ? "book.pages" : "book")
            }
            .buttonStyle(PrimaryButtonStyle())
            #else
            Text("Ebooks and comics open in the web reader. Open this book on your iPhone, iPad or computer.")
                .bodyText(24).foregroundStyle(Palette.muted)
            #endif
        }
    }
}

// MARK: - Audiobook player

struct AudiobookPlayerView: View {
    @Environment(AppModel.self) private var app
    @State private var scrubbing = false
    @State private var scrubValue = 0.0

    var body: some View {
        let ab = app.audiobook
        ZStack {
            Palette.bg.ignoresSafeArea()
            if let d = ab.detail {
                #if os(tvOS)
                HStack(alignment: .top, spacing: 80) {
                    ArtView(art: d.card.art, title: d.card.title, shape: .poster, titleSize: 30, pixelWidth: 700)
                        .frame(width: 380, height: 570)
                        .clipShape(RoundedRectangle(cornerRadius: 20))
                    VStack(alignment: .leading, spacing: 24) {
                        titles(d, ab)
                        progress(ab)
                        controls(ab)
                        chapterList(ab)
                    }
                }
                .padding(Metrics.gutter)
                #else
                ScrollView {
                    VStack(spacing: 20) {
                        HStack {
                            Button { app.showAudiobook = false } label: {
                                Image(systemName: "chevron.down")
                                    .font(.system(size: 20, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                    .frame(width: 44, height: 44)
                            }
                            .accessibilityLabel("Close player")
                            Spacer()
                        }
                        ArtView(art: d.card.art, title: d.card.title, shape: .poster, titleSize: 22, pixelWidth: 700)
                            .frame(width: 220, height: 330)
                            .clipShape(RoundedRectangle(cornerRadius: 14))
                        titles(d, ab)
                        progress(ab)
                        controls(ab)
                        chapterList(ab)
                    }
                    .padding(.horizontal, 24)
                    .padding(.bottom, 32)
                }
                #endif
            } else if let e = ab.errorMessage {
                VStack(spacing: 16) {
                    ErrorBanner(message: e)
                    Button("Close") { app.showAudiobook = false }.buttonStyle(SecondaryButtonStyle())
                }
            } else {
                Spinner()
            }
        }
    }

    private func titles(_ d: BookDetail, _ ab: AudiobookController) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(ab.currentChapter?.title ?? d.card.title)
                .display(Metrics.pick(22, tv: 44), weight: 700, scaled: true)
                .foregroundStyle(Palette.text)
                .lineLimit(2)
            Text(d.card.title).bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(app.accentColor).lineLimit(1)
            if let a = d.card.author { Text(a).bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted).lineLimit(1) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func progress(_ ab: AudiobookController) -> some View {
        let total = max(ab.totalMs, 1)
        VStack(spacing: 4) {
            #if !os(tvOS)
            Slider(
                value: Binding(get: { scrubbing ? scrubValue : Double(min(ab.globalMs, total)) }, set: { scrubValue = $0 }),
                in: 0...Double(total),
                onEditingChanged: { editing in
                    scrubbing = editing
                    if !editing { ab.seek(toMs: Int(scrubValue)) }
                }
            )
            .tint(app.accentColor)
            .accessibilityLabel("Book position")
            #else
            ProgressBar(value: Double(ab.globalMs) / Double(total), height: 8).clipShape(Capsule())
            #endif
            HStack {
                Text(Format.timecode(ms: scrubbing ? Int(scrubValue) : ab.globalMs))
                Spacer()
                Text(Format.remaining(positionMs: ab.globalMs, durationMs: total))
            }
            .bodyText(Metrics.pick(12, tv: 20), style: .caption1)
            .foregroundStyle(Palette.muted)
            .monospacedDigit()
            .accessibilityHidden(true)
        }
    }

    private func controls(_ ab: AudiobookController) -> some View {
        HStack(spacing: Metrics.pick(30, tv: 56)) {
            Button { ab.cycleSpeed() } label: {
                Text(speedLabel(ab.speed)).bodyText(Metrics.pick(15, tv: 24), weight: 600).foregroundStyle(Palette.soft)
                    .frame(width: Metrics.pick(52, tv: 90), height: Metrics.pick(52, tv: 90))
            }
            .buttonStyle(FocusRingStyle(radius: 26))
            .accessibilityLabel("Playback speed \(speedLabel(ab.speed))")
            Button { ab.skip(bySeconds: -15) } label: {
                Image(systemName: "gobackward.15").font(.system(size: Metrics.pick(28, tv: 44))).foregroundStyle(Palette.text)
                    .frame(width: Metrics.pick(52, tv: 90), height: Metrics.pick(52, tv: 90))
            }
            .buttonStyle(FocusRingStyle(radius: 26))
            .accessibilityLabel("Back 15 seconds")
            Button { ab.toggle() } label: {
                Image(systemName: ab.isPlaying ? "pause.fill" : "play.fill")
                    .font(.system(size: Metrics.pick(30, tv: 46)))
                    .foregroundStyle(Palette.bg)
                    .frame(width: Metrics.pick(72, tv: 110), height: Metrics.pick(72, tv: 110))
                    .background(Palette.text, in: Circle())
            }
            .buttonStyle(FocusRingStyle(radius: 40))
            .accessibilityLabel(ab.isPlaying ? "Pause" : "Play")
            Button { ab.skip(bySeconds: 30) } label: {
                Image(systemName: "goforward.30").font(.system(size: Metrics.pick(28, tv: 44))).foregroundStyle(Palette.text)
                    .frame(width: Metrics.pick(52, tv: 90), height: Metrics.pick(52, tv: 90))
            }
            .buttonStyle(FocusRingStyle(radius: 26))
            .accessibilityLabel("Forward 30 seconds")
        }
        .frame(maxWidth: .infinity)
    }

    private func speedLabel(_ s: Double) -> String { "\(Format.trimmedNumber(s))x" }

    @ViewBuilder
    private func chapterList(_ ab: AudiobookController) -> some View {
        if !ab.chapters.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                SectionTitle("Chapters")
                ForEach(ab.chapters) { ch in
                    Button { ab.jump(to: ch) } label: {
                        HStack {
                            Text(ch.title).foregroundStyle(ab.currentChapter?.id == ch.id ? app.accentColor : Palette.text).lineLimit(1)
                            Spacer()
                            Text(Format.timecode(ms: ch.startMs)).foregroundStyle(Palette.muted).monospacedDigit()
                        }
                        .bodyText(Metrics.pick(15, tv: 24))
                        .padding(.vertical, Metrics.pick(8, tv: 14))
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(FocusRingStyle(radius: 10))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
