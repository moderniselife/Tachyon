import SwiftUI
import TachyonKit

/// The first-run taste onboarding, asked once per profile on whichever device opens first (the
/// server keeps the answer), and Settings › Your taste.
struct TasteView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let editing: Bool

    enum Step { case welcome, plex, genres, titles, done }
    enum Feel { case love, avoid }

    @State private var step: Step = .welcome
    @State private var genres: [GenreOption] = []
    @State private var feel: [String: Feel] = [:]
    @State private var picked: [String: TitleCard] = [:]
    @State private var order: [String] = []
    @State private var kind: Kind = .show
    @State private var query = ""
    @State private var candidates: [TitleCard] = []
    @State private var loadingCandidates = false
    @State private var saving = false
    @State private var error: String?
    /// Whether to offer linking Plex after the welcome (not linked yet).
    @State private var offerPlex = false
    @State private var plexUser: String??

    private var name: String { app.profile?.name ?? "you" }
    private var loved: Int { feel.values.filter { $0 == .love }.count }
    private var avoided: Int { feel.values.filter { $0 == .avoid }.count }

    var body: some View {
        ZStack {
            backdrop
            switch step {
            case .welcome: welcome
            case .plex: plexStep
            case .genres: genresStep
            case .titles: titlesStep
            case .done: doneStep
            }
        }
        .preferredColorScheme(.dark)
        .task { await start() }
        .task(id: "\(kind == .movie ? "m" : "s")|\(query)") { await loadCandidates() }
        .alert("Couldn’t save your picks", isPresented: Binding(get: { error != nil }, set: { if !$0 { error = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(error ?? "")
        }
    }

    // MARK: Loading and saving

    private func start() async {
        if editing { step = .genres }
        guard let client = app.client else { return }
        async let g = try? client.tasteGenres()
        async let t = try? client.taste()
        async let p = try? client.plexWatchStatus()
        genres = await g ?? []
        if let p = await p { offerPlex = !editing && !p.linked }
        if let t = await t {
            for id in t.genres.love { feel[id] = .love }
            for id in t.genres.avoid { feel[id] = .avoid }
            for card in t.titles {
                picked[card.id] = card
                order.append(card.id)
            }
        }
    }

    private func loadCandidates() async {
        guard let client = app.client else { return }
        if !query.isEmpty { try? await Task.sleep(nanoseconds: 300_000_000) }
        if Task.isCancelled { return }
        loadingCandidates = true
        defer { loadingCandidates = false }
        if let items = try? await client.tasteCandidates(kind: kind, query: query), !Task.isCancelled {
            candidates = items
        }
    }

    private func tap(_ id: String) {
        switch feel[id] {
        case nil: feel[id] = .love
        case .love?: feel[id] = .avoid
        case .avoid?: feel[id] = nil
        }
    }

    private func toggle(_ card: TitleCard) {
        if picked[card.id] != nil {
            picked[card.id] = nil
            order.removeAll { $0 == card.id }
        } else {
            picked[card.id] = card
            order.append(card.id)
        }
    }

    private func skip() {
        Task {
            _ = try? await app.client?.saveTaste(TasteUpdate(skip: true))
            app.tasteChanged()
            dismiss()
        }
    }

    private func finish() {
        guard let client = app.client else { return }
        saving = true
        let picks = GenrePicks(love: feel.filter { $0.value == .love }.map(\.key), avoid: feel.filter { $0.value == .avoid }.map(\.key))
        Task {
            defer { saving = false }
            do {
                try await client.saveTaste(TasteUpdate(genres: picks, titles: order, done: true))
                app.tasteChanged()
                withAnimation(Motion.spring) { step = .done }
            } catch {
                self.error = error.localizedDescription
            }
        }
    }

    // MARK: Pieces

    private var backdrop: some View {
        GeometryReader { geo in
            ZStack {
                Palette.night
                if let first = order.first, let card = picked[first] {
                    ArtView(art: card.art, title: "", shape: .backdrop, pixelWidth: 800)
                        .frame(width: geo.size.width, height: geo.size.height)
                        .blur(radius: 80)
                        .opacity(0.5)
                } else if let g = genres.first(where: { feel[$0.id] == .love }) ?? genres.first {
                    RemoteImage(url: app.client?.mediaURL(g.art, width: 800))
                        .frame(width: geo.size.width, height: geo.size.height)
                        .blur(radius: 80)
                        .opacity(0.45)
                }
                LinearGradient(colors: [Palette.night.opacity(0.25), Palette.night.opacity(0.6), Palette.night.opacity(0.94)], startPoint: .top, endPoint: .bottom)
            }
            .clipped()
        }
        .ignoresSafeArea()
        .accessibilityHidden(true)
    }

    private func steps(_ n: Int) -> some View {
        HStack(spacing: 6) {
            ForEach(1...2, id: \.self) { i in
                Capsule()
                    .fill(i == n ? Palette.ink : i < n ? Palette.ink.opacity(0.5) : Color.white.opacity(0.16))
                    .frame(width: Metrics.pick(26, tv: 44), height: Metrics.pick(4, tv: 6))
            }
            Text("Step \(n) of 2")
                .bodyText(Metrics.pick(13, tv: 20))
                .foregroundStyle(Palette.muted)
                .padding(.leading, 6)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Step \(n) of 2")
    }

    private func header(_ n: Int, back: @escaping () -> Void) -> some View {
        HStack(spacing: 14) {
            Button(action: back) { Image(systemName: "chevron.left") }
                .buttonStyle(IconButtonStyle())
                .accessibilityLabel("Back")
            steps(n)
            Spacer()
            if !editing {
                Button("Skip for now", action: skip)
                    .buttonStyle(SecondaryButtonStyle())
            }
        }
    }

    private func bar<Leading: View>(@ViewBuilder leading: () -> Leading, title: String, subtitle: String, action: String, enabled: Bool, run: @escaping () -> Void) -> some View {
        HStack(spacing: 14) {
            leading()
            VStack(alignment: .leading, spacing: 2) {
                Text(title).bodyText(Metrics.pick(15, tv: 24), weight: 600).foregroundStyle(Palette.text)
                Text(subtitle).bodyText(Metrics.pick(12, tv: 19)).foregroundStyle(Palette.muted).lineLimit(1)
            }
            Spacer(minLength: 8)
            Button(action: run) { Label(action, systemImage: "chevron.right").labelStyle(TrailingIconLabel()) }
                .buttonStyle(PrimaryButtonStyle())
                .disabled(!enabled)
        }
        .padding(.leading, Metrics.pick(18, tv: 30))
        .padding(.trailing, Metrics.pick(10, tv: 16))
        .padding(.vertical, Metrics.pick(10, tv: 16))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(26, tv: 36), style: .continuous), weight: .thick)
        .padding(.horizontal, Metrics.pick(12, tv: 96))
        .padding(.bottom, Metrics.pick(12, tv: 48))
        .frame(maxWidth: Metrics.isTV ? .infinity : 780)
    }

    // MARK: Steps

    private var welcome: some View {
        HStack(spacing: 40) {
            VStack(alignment: .leading, spacing: Metrics.pick(20, tv: 34)) {
                Spacer()
                Text("Setting up \(name)’s profile")
                    .bodyText(Metrics.pick(15, tv: 24))
                    .foregroundStyle(Palette.muted)
                Text("Tell us what you love, \(name).")
                    .display(Metrics.pick(44, pad: 64, tv: 96), weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
                Text("Pick a few genres, shows and movies. Search turns into a Discover page built around them, on every device this profile signs in to.")
                    .bodyText(Metrics.pick(16, tv: 28))
                    .foregroundStyle(Palette.soft)
                    .frame(maxWidth: Metrics.isTV ? 900 : 560, alignment: .leading)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: 12) {
                    Button { withAnimation(Motion.spring) { step = offerPlex ? .plex : .genres } } label: { Label("Start", systemImage: "chevron.right").labelStyle(TrailingIconLabel()) }
                        .buttonStyle(PrimaryButtonStyle())
                    Button("Skip for now", action: skip)
                        .buttonStyle(SecondaryButtonStyle())
                }
                Text("Change your picks any time in Settings › Your taste. Other profiles on this account get their own.")
                    .bodyText(Metrics.pick(13, tv: 20))
                    .foregroundStyle(Palette.muted)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if Metrics.isTV || Metrics.isPad {
                posterWall.frame(maxWidth: Metrics.isTV ? 700 : 420)
            }
        }
        .padding(.horizontal, Metrics.gutter)
    }

    private var plexStep: some View {
        HStack(spacing: 40) {
            VStack(alignment: .leading, spacing: Metrics.pick(20, tv: 34)) {
                Spacer()
                Text("Setting up \(name)’s profile")
                    .bodyText(Metrics.pick(15, tv: 24))
                    .foregroundStyle(Palette.muted)
                if let user = plexUser {
                    Text("Linked\(user.map { " as \($0)" } ?? "").")
                        .display(Metrics.pick(44, pad: 64, tv: 96), weight: 700, scaled: true)
                        .foregroundStyle(Palette.text)
                        .accessibilityAddTraits(.isHeader)
                    Text("Your Plex history is coming in now. It carries on in the background, so keep going.")
                        .bodyText(Metrics.pick(16, tv: 28))
                        .foregroundStyle(Palette.soft)
                        .frame(maxWidth: Metrics.isTV ? 900 : 560, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                    Button { withAnimation(Motion.spring) { step = .genres } } label: { Label("Continue", systemImage: "chevron.right").labelStyle(TrailingIconLabel()) }
                        .buttonStyle(PrimaryButtonStyle())
                } else {
                    Text("Watched on Plex before?")
                        .display(Metrics.pick(44, pad: 64, tv: 96), weight: 700, scaled: true)
                        .foregroundStyle(Palette.text)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    Text("Link your Plex account and Tachyon brings in what you’ve watched and where you’re up to, from Plex and every Plex server you can still reach. What you finish here gets marked watched on Plex too.")
                        .bodyText(Metrics.pick(16, tv: 28))
                        .foregroundStyle(Palette.soft)
                        .frame(maxWidth: Metrics.isTV ? 900 : 560, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack(alignment: .top, spacing: 12) {
                        PlexLinkView(label: "Link Plex", primary: true) { user in
                            withAnimation(Motion.spring) { plexUser = .some(user) }
                        }
                        Button("Not now") { withAnimation(Motion.spring) { step = .genres } }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                    Text("You can link or unlink it any time in Settings › Plex watch history.")
                        .bodyText(Metrics.pick(13, tv: 20))
                        .foregroundStyle(Palette.muted)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if Metrics.isTV || Metrics.isPad {
                posterWall.frame(maxWidth: Metrics.isTV ? 700 : 420)
            }
        }
        .padding(.horizontal, Metrics.gutter)
    }

    private var posterWall: some View {
        HStack(alignment: .top, spacing: 16) {
            ForEach(0..<3, id: \.self) { col in
                VStack(spacing: 16) {
                    ForEach(Array(candidates.enumerated()).filter { $0.offset % 3 == col }.prefix(5), id: \.element.id) { _, card in
                        ArtView(art: card.art, title: card.title, shape: .poster, titleSize: 14, pixelWidth: 300)
                            .aspectRatio(2.0 / 3.0, contentMode: .fit)
                            .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                    }
                }
                .offset(y: [-60, -200, -20][col])
            }
        }
        .rotationEffect(.degrees(-6))
        .fadeMask(LinearGradient(colors: [.clear, .black, .black], startPoint: .leading, endPoint: .trailing))
        .accessibilityHidden(true)
    }

    private var genreColumns: [GridItem] {
        Metrics.isTV
            ? Array(repeating: GridItem(.flexible(), spacing: 30), count: 6)
            : [GridItem(.adaptive(minimum: Metrics.pick(150, pad: 220, tv: 260)), spacing: Metrics.pick(12, pad: 16, tv: 30))]
    }

    private var genresStep: some View {
        ZStack(alignment: .bottom) {
            ScrollView {
                VStack(alignment: .leading, spacing: Metrics.pick(16, tv: 30)) {
                    header(1) { if editing { dismiss() } else { withAnimation(Motion.spring) { step = .welcome } } }
                    Text("What are you in the mood for?")
                        .display(Metrics.pick(30, pad: 44, tv: 68), weight: 700, scaled: true)
                        .foregroundStyle(Palette.text)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    Text(Metrics.isTV ? "Select once if you love it. Select again if it’s not for you." : "Tap once if you love it. Tap again if it’s not for you, and we’ll keep it out of the way.")
                        .bodyText(Metrics.pick(15, tv: 26))
                        .foregroundStyle(Palette.soft)
                    LazyVGrid(columns: genreColumns, spacing: Metrics.pick(12, pad: 16, tv: 30)) {
                        ForEach(genres) { g in
                            GenreTile(genre: g, feel: feel[g.id]) { tap(g.id) }
                        }
                    }
                    .padding(.vertical, 6)
                    if genres.isEmpty { Spinner().frame(maxWidth: .infinity) }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.top, Metrics.pick(12, tv: 40))
                .padding(.bottom, Metrics.pick(120, tv: 200))
            }
            bar(leading: { EmptyView() },
                title: "\(loved) loved" + (avoided > 0 ? " \u{00B7} \(avoided) not for me" : ""),
                subtitle: loved >= 3 ? "Nice. Add more or carry on." : "Pick \(3 - loved) more to carry on",
                action: "Continue", enabled: loved >= 3) { withAnimation(Motion.spring) { step = .titles } }
        }
    }

    private var posterColumns: [GridItem] {
        Metrics.isTV
            ? Array(repeating: GridItem(.flexible(), spacing: 34), count: 8)
            : [GridItem(.adaptive(minimum: Metrics.pick(100, pad: 140, tv: 200)), spacing: Metrics.pick(10, pad: 16, tv: 30))]
    }

    private var titlesStep: some View {
        ZStack(alignment: .bottom) {
            ScrollView {
                VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                    header(2) { withAnimation(Motion.spring) { step = .genres } }
                    Text(kind == .movie ? "Movies you’ve loved" : "Shows you’ve loved")
                        .display(Metrics.pick(30, pad: 44, tv: 68), weight: 700, scaled: true)
                        .foregroundStyle(Palette.text)
                        .accessibilityAddTraits(.isHeader)
                    HStack(spacing: 8) {
                        Button { kind = .show } label: { Chip(label: "Shows", selected: kind != .movie) }
                            .buttonStyle(FocusRingStyle(radius: 30))
                        Button { kind = .movie } label: { Chip(label: "Movies", selected: kind == .movie) }
                            .buttonStyle(FocusRingStyle(radius: 30))
                        if loadingCandidates { ProgressView().tint(Palette.muted).padding(.leading, 8) }
                    }
                    HStack(spacing: 10) {
                        Image(systemName: "magnifyingglass").foregroundStyle(Palette.muted).accessibilityHidden(true)
                        TextField(kind == .movie ? "Find a movie you love" : "Find a show you love", text: $query)
                            .bodyText(Metrics.pick(16, tv: 26))
                            .foregroundStyle(Palette.text)
                            #if os(iOS)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            #endif
                    }
                    .padding(.horizontal, Metrics.pick(14, tv: 24))
                    .padding(.vertical, Metrics.pick(11, tv: 16))
                    .glassSurface(shape: Capsule(), weight: .thin)
                    .frame(maxWidth: Metrics.isTV ? 900 : 560)
                    LazyVGrid(columns: posterColumns, spacing: Metrics.pick(12, pad: 18, tv: 34)) {
                        ForEach(candidates) { card in
                            PickPoster(card: card, on: picked[card.id] != nil) { toggle(card) }
                        }
                    }
                    if candidates.isEmpty && !loadingCandidates {
                        Text(query.isEmpty ? "Nothing to pick from yet." : "Nothing in your library matches \u{201C}\(query)\u{201D}.")
                            .bodyText(Metrics.pick(15, tv: 24))
                            .foregroundStyle(Palette.muted)
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.top, Metrics.pick(12, tv: 40))
                .padding(.bottom, Metrics.pick(120, tv: 200))
            }
            #if os(iOS)
            .scrollDismissesKeyboard(.interactively)
            #endif
            bar(leading: {
                    HStack(spacing: -10) {
                        ForEach(order.prefix(5), id: \.self) { id in
                            if let card = picked[id] {
                                ArtView(art: card.art, title: "", shape: .poster, pixelWidth: 120)
                                    .frame(width: Metrics.pick(30, tv: 46), height: Metrics.pick(45, tv: 69))
                                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                    .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(Color.black.opacity(0.6), lineWidth: 2))
                            }
                        }
                    }
                    .accessibilityHidden(true)
                },
                title: order.count == 1 ? "1 title picked" : "\(order.count) titles picked",
                subtitle: "Shows and movies count together",
                action: saving ? "Saving…" : "Finish", enabled: order.count >= 3 && !saving) { finish() }
        }
    }

    private var doneStep: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(20, tv: 34)) {
            Spacer()
            Image(systemName: "checkmark")
                .font(.system(size: Metrics.pick(24, tv: 36), weight: .bold))
                .foregroundStyle(Palette.night)
                .frame(width: Metrics.pick(54, tv: 84), height: Metrics.pick(54, tv: 84))
                .background(Palette.ink, in: Circle())
                .accessibilityHidden(true)
            Text("You’re set, \(name).")
                .display(Metrics.pick(40, pad: 56, tv: 88), weight: 700, scaled: true)
                .foregroundStyle(Palette.text)
                .accessibilityAddTraits(.isHeader)
            Text("Discover is built from these now. It keeps learning as you watch: finishing a show counts for more than trying an episode.")
                .bodyText(Metrics.pick(16, tv: 28))
                .foregroundStyle(Palette.soft)
                .frame(maxWidth: Metrics.isTV ? 1000 : 560, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 12) {
                Button {
                    app.openDiscover()
                    dismiss()
                } label: { Label("Open Discover", systemImage: "chevron.right").labelStyle(TrailingIconLabel()) }
                    .buttonStyle(PrimaryButtonStyle())
                Button("Change picks") { withAnimation(Motion.spring) { step = .titles } }
                    .buttonStyle(SecondaryButtonStyle())
            }
            Spacer()
        }
        .padding(.horizontal, Metrics.gutter)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Text first, then the icon (Continue ›).
struct TrailingIconLabel: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 6) {
            configuration.title
            configuration.icon.imageScale(.small)
        }
    }
}

/// An image from the server by URL (genre art), without a stand-in.
struct RemoteImage: View {
    let url: URL?
    @State private var loaded = false

    var body: some View {
        GeometryReader { geo in
            CachedImage(url: url, loaded: $loaded)
                .frame(width: geo.size.width, height: geo.size.height)
                .clipped()
        }
    }
}

private struct GenreTile: View {
    let genre: GenreOption
    let feel: TasteView.Feel?
    let action: () -> Void
    @Environment(AppModel.self) private var app

    var body: some View {
        Button(action: action) {
            ZStack(alignment: .bottomLeading) {
                Palette.surface2
                RemoteImage(url: app.client?.mediaURL(genre.art, width: Metrics.isTV ? 700 : 480))
                    .grayscale(feel == .avoid ? 1 : 0)
                    .brightness(feel == .avoid ? -0.35 : 0)
                LinearGradient(colors: [.clear, Palette.night.opacity(0.88)], startPoint: UnitPoint(x: 0.5, y: 0.3), endPoint: .bottom)
                Text(genre.name)
                    .strikethrough(feel == .avoid, color: Color(hex: "#FF8A7A"))
                    .display(Metrics.pick(18, pad: 22, tv: 30), weight: 700)
                    .foregroundStyle(feel == .avoid ? Palette.muted : Palette.text)
                    .padding(Metrics.pick(12, tv: 20))
            }
            .aspectRatio(16.0 / 10.0, contentMode: .fit)
            .overlay(alignment: .topTrailing) {
                if let feel {
                    Image(systemName: feel == .love ? "checkmark" : "xmark")
                        .font(.system(size: Metrics.pick(13, tv: 20), weight: .bold))
                        .foregroundStyle(feel == .love ? Palette.night : Color(hex: "#FF8A7A"))
                        .frame(width: Metrics.pick(28, tv: 42), height: Metrics.pick(28, tv: 42))
                        .background(feel == .love ? Palette.ink : Palette.night.opacity(0.7), in: Circle())
                        .padding(Metrics.pick(8, tv: 14))
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous))
            .overlay {
                if feel == .love {
                    RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous).strokeBorder(Palette.ink, lineWidth: Metrics.pick(2.5, tv: 4))
                }
            }
        }
        .buttonStyle(FocusRingStyle(radius: Radius.landscape))
        .accessibilityLabel(genre.name + (feel == .love ? ", loved" : feel == .avoid ? ", not for me" : ""))
        .accessibilityHint("Love it, then not for me, then clear")
    }
}

private struct PickPoster: View {
    let card: TitleCard
    let on: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ArtView(art: card.art, title: card.title, shape: .poster, titleSize: Metrics.pick(13, tv: 20), pixelWidth: Metrics.isTV ? 400 : 300)
                .aspectRatio(2.0 / 3.0, contentMode: .fit)
                .brightness(on ? -0.12 : 0)
                .overlay(alignment: .topTrailing) {
                    if on {
                        Image(systemName: "checkmark")
                            .font(.system(size: Metrics.pick(12, tv: 18), weight: .bold))
                            .foregroundStyle(Palette.night)
                            .frame(width: Metrics.pick(26, tv: 38), height: Metrics.pick(26, tv: 38))
                            .background(Palette.ink, in: Circle())
                            .padding(Metrics.pick(6, tv: 10))
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                .overlay {
                    if on { RoundedRectangle(cornerRadius: Radius.poster, style: .continuous).strokeBorder(Palette.ink, lineWidth: Metrics.pick(2.5, tv: 4)) }
                }
        }
        .buttonStyle(FocusRingStyle(radius: Radius.poster))
        .accessibilityLabel(card.title)
        .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
    }
}
