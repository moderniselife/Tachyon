import SwiftUI
import TachyonKit

struct HeroNamespaceKey: EnvironmentKey {
    static let defaultValue: Namespace.ID? = nil
}

extension EnvironmentValues {
    var heroNamespace: Namespace.ID? {
        get { self[HeroNamespaceKey.self] }
        set { self[HeroNamespaceKey.self] = newValue }
    }
}

struct HomeView: View {
    @Environment(AppModel.self) private var app
    @State private var home = Loadable<HomeData>()

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(22, pad: 28, tv: 30)) {
                #if os(iOS)
                HomeHeader()
                #endif
                if let data = home.value {
                    if let hero = data.hero {
                        HeroView(hero: hero)
                    }
                    ForEach(data.rows) { row in
                        if !row.items.isEmpty { MediaRow(row: row) }
                    }
                    if data.hero == nil && data.rows.allSatisfy({ $0.items.isEmpty }) {
                        ErrorBanner(message: "Nothing to show yet. Add a library on the server and it will appear here.")
                    }
                } else if let error = home.error {
                    ErrorBanner(message: error) { Task { await reload() } }
                } else {
                    Spinner()
                }
            }
            .padding(.bottom, 40)
        }
        .background(Palette.bg)
        .task(id: app.refreshToken) { await reload() }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
    }

    private func reload() async {
        await home.run(app: app) { try await $0.home() }
    }
}

#if os(iOS)
struct HomeHeader: View {
    @Environment(AppModel.self) private var app
    @State private var showSettings = false

    var body: some View {
        HStack {
            Text("TACHYON")
                .display(15, weight: 600)
                .tracking(4)
                .foregroundStyle(Palette.text)
                .accessibilityAddTraits(.isHeader)
            Spacer()
            Button {
                showSettings = true
            } label: {
                Text(String((app.profile?.name ?? "?").prefix(1)).uppercased())
                    .bodyText(16, weight: 600)
                    .foregroundStyle(Palette.text)
                    .frame(width: 44, height: 44)
                    .background(Palette.surface2, in: Circle())
            }
            .accessibilityLabel("Account and settings")
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, 8)
        .sheet(isPresented: $showSettings) {
            NavigationStack {
                SettingsView()
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Done") { showSettings = false }
                        }
                    }
            }
            .preferredColorScheme(.dark)
            .tint(app.accentColor)
            .environment(\.accent, app.accentColor)
        }
    }
}
#endif

struct MediaRow: View {
    @Environment(AppModel.self) private var app
    let row: Row

    /// Rows of things already started play straight away; the rest open the title page.
    private var playsDirectly: Bool { row.id == "continue" || row.id == "up-next" }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            SectionTitle(row.title).padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(row.items) { item in
                        cell(item)
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 14)
            }
            .scrollClipDisabled()
        }
    }

    @ViewBuilder
    private func cell(_ item: MediaCard) -> some View {
        let card = row.style == .landscape ? AnyView(LandscapeCard(card: item)) : AnyView(PosterCard(card: item))
        if playsDirectly && item.playable {
            Button { app.play(item.id) } label: { card }
                .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
        } else {
            NavigationLink(value: Route.title(item.destinationId)) { card }
                .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
        }
    }
}

// MARK: - Hero

struct HeroView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.heroNamespace) private var heroNamespace
    let hero: Hero

    private var playId: String { hero.next?.id ?? hero.card.id }
    private var playLabel: String { Format.playLabel(next: hero.next, progress: hero.card.progress) }

    private var detailLine: String {
        guard let n = hero.next else { return hero.card.meta }
        var parts = [n.code]
        if let left = Format.left(positionMs: n.positionMs, durationMs: n.durationMs) { parts.append(left) }
        return parts.joined(separator: " \u{00B7} ")
    }

    var body: some View {
        #if os(tvOS)
        tvBody
        #else
        phoneBody
        #endif
    }

    // iPhone / iPad: a tall card; tapping it plays.
    private var phoneBody: some View {
        Button { app.play(playId) } label: {
            ArtView(art: hero.card.art, title: "", shape: .landscape, pixelWidth: 900)
                .frame(maxWidth: .infinity)
                .frame(height: Metrics.pick(220, pad: 340, tv: 220))
                .overlay {
                    LinearGradient(colors: [.clear, .black.opacity(0.65)], startPoint: .center, endPoint: .bottom)
                }
                .overlay(alignment: .bottomLeading) {
                    VStack(alignment: .leading, spacing: 6) {
                        if let b = hero.card.badge { BadgePill(badge: b) }
                        Text(hero.card.title)
                            .display(Metrics.pick(34, pad: 48, tv: 48), weight: 700, scaled: true)
                            .foregroundStyle(.white)
                            .lineLimit(2)
                            .minimumScaleFactor(0.7)
                        HStack(spacing: 8) {
                            Image(systemName: "play.fill").font(.system(size: 13))
                            Text("\(playLabel) \u{00B7} \(detailLine)").lineLimit(1)
                        }
                        .bodyText(14, style: .footnote)
                        .foregroundStyle(.white)
                    }
                    .padding(18)
                }
                .clipShape(RoundedRectangle(cornerRadius: 20))
        }
        .buttonStyle(FocusRingStyle(radius: 20))
        .padding(.horizontal, Metrics.gutter)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(hero.card.title). \(hero.label). \(playLabel).")
        .accessibilityAddTraits(.isButton)
    }

    // Apple TV: art fades in from the right, title and buttons on the left, Resume focused first.
    #if os(tvOS)
    private var tvBody: some View {
        ZStack(alignment: .topTrailing) {
            ArtView(art: hero.card.art, title: "", shape: .landscape, pixelWidth: 1400)
                .frame(width: 1100, height: 620)
                .mask(LinearGradient(stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.4), .init(color: .black, location: 1)], startPoint: .leading, endPoint: .trailing))
                .mask(LinearGradient(stops: [.init(color: .black, location: 0.5), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
                .opacity(0.9)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 20) {
                HStack(spacing: 14) {
                    if let b = hero.card.badge { BadgePill(badge: b) }
                    Text(hero.label).bodyText(20, style: .callout).foregroundStyle(Palette.muted)
                    Text(hero.card.meta).bodyText(20, style: .callout).foregroundStyle(Palette.muted)
                }
                Text(hero.card.title)
                    .display(96, weight: 700)
                    .tracking(-3)
                    .foregroundStyle(Palette.text)
                    .lineLimit(2)
                    .minimumScaleFactor(0.5)
                if let overview = hero.overview {
                    Text(overview)
                        .bodyText(24)
                        .foregroundStyle(Palette.soft)
                        .lineLimit(3)
                        .frame(maxWidth: 820, alignment: .leading)
                }
                HStack(spacing: 20) {
                    Button { app.play(playId) } label: {
                        Label(playLabel, systemImage: "play.fill")
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .heroDefaultFocus(heroNamespace)
                    NavigationLink(value: Route.title(hero.card.id)) {
                        Text("Details")
                    }
                    .buttonStyle(SecondaryButtonStyle())
                }
                .padding(.top, 8)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Metrics.gutter)
            .padding(.top, 20)
        }
        .frame(maxWidth: .infinity, minHeight: 560, alignment: .topLeading)
    }
    #endif
}

#if os(tvOS)
private extension View {
    @ViewBuilder
    func heroDefaultFocus(_ ns: Namespace.ID?) -> some View {
        if let ns {
            self.prefersDefaultFocus(true, in: ns)
        } else {
            self
        }
    }
}
#endif
