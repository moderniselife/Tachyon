import SwiftUI
import TachyonKit

/// "Tune your recommendations" (the heart next to the profile picture): genres, then one title at a time.
struct TuneView: View {
    @Environment(AppModel.self) private var app
    @State private var genres: [GenreOption] = []
    @State private var picks: GenrePicks?
    @State private var noKids: Bool?
    @State private var queue: [TuneCard] = []
    @State private var answered: Set<String> = []
    @State private var loading = true
    @State private var fetching = false
    @State private var problem: String?

    private static let answers = [("love", "Love it"), ("like", "Like it"), ("dislike", "Not for me"), ("unseen", "Haven't seen it"), ("skip", "Skip")]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                Text("Tune your recommendations")
                    .display(Metrics.pick(26, tv: 44), weight: 700)
                    .foregroundStyle(Palette.ink)
                    .accessibilityAddTraits(.isHeader)
                Text("Choose a genre to switch between love, avoid and neither.")
                    .bodyText(Metrics.pick(15, tv: 26))
                    .foregroundStyle(Palette.ink2)
                chips
                if let problem {
                    Text(problem).foregroundStyle(Palette.ink)
                }
                if let card = queue.first {
                    cardView(card)
                } else {
                    Text(loading ? "Finding titles…" : "That's all for now.")
                        .foregroundStyle(Palette.ink2)
                    if !loading && problem != nil {
                        Button("Try again") { Task { await more() } }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                }
            }
            .frame(maxWidth: Metrics.pick(700, pad: 760, tv: 1200), alignment: .leading)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 24)
        }
        .ambientPage()
        .task { await start() }
        .onDisappear { app.refreshToken += 1 }
    }

    private var chips: some View {
        WrapLayout {
            if let picks {
                ForEach(genres) { genre in
                    let mark = picks.love.contains(genre.id) ? "♥ " : picks.avoid.contains(genre.id) ? "✕ " : ""
                    chip(mark + genre.name, on: !mark.isEmpty) { cycle(genre.id) }
                }
            }
            if let noKids {
                chip("Hide kids' content: " + (noKids ? "On" : "Off"), on: noKids) { hideKids(!noKids) }
            }
        }
    }

    // one button style or the other, so a chosen chip stands out and keeps the TV focus ring
    @ViewBuilder
    private func chip(_ label: String, on: Bool, action: @escaping () -> Void) -> some View {
        if on {
            Button(label, action: action).buttonStyle(PrimaryButtonStyle())
        } else {
            Button(label, action: action).buttonStyle(SecondaryButtonStyle())
        }
    }

    private func cardView(_ card: TuneCard) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 20)) {
            ArtView(art: card.art, title: card.title, shape: .backdrop, pixelWidth: 1280)
                .aspectRatio(16.0 / 9.0, contentMode: .fit)
                .frame(maxWidth: Metrics.pick(700, pad: 760, tv: 900))
            Text(card.title)
                .display(Metrics.pick(22, tv: 36), weight: 600)
                .foregroundStyle(Palette.ink)
            Text(card.facts)
                .foregroundStyle(Palette.ink2)
            if let overview = card.overview {
                Text(overview)
                    .foregroundStyle(Palette.ink2)
                    .lineLimit(5)
            }
            if let key = card.trailerKey {
                Button("Watch trailer") { app.playYouTube(key) }
                    .buttonStyle(SecondaryButtonStyle())
            }
            WrapLayout {
                ForEach(Self.answers, id: \.0) { rating, label in
                    Button(label) { answer(rating) }
                        .buttonStyle(SecondaryButtonStyle())
                }
            }
        }
        #if os(iOS)
        // swipe right: like it; left: not for me
        .simultaneousGesture(DragGesture(minimumDistance: 40).onEnded { drag in
            let x = drag.translation.width
            if abs(x) > 80 && abs(x) > 2 * abs(drag.translation.height) { answer(x > 0 ? "like" : "dislike") }
        })
        #endif
        .id(card.id)
    }

    private func start() async {
        // coming back from a trailer keeps the card that was up
        guard picks == nil, let client = app.client else { return }
        await more()
        do {
            let mine = try await client.taste().genres
            // loved first, then avoided, then the rest
            let all = try await client.tasteGenres()
            let rank = { (g: GenreOption) -> Int in mine.love.contains(g.id) ? 0 : mine.avoid.contains(g.id) ? 1 : 2 }
            genres = all.filter { rank($0) == 0 } + all.filter { rank($0) == 1 } + all.filter { rank($0) == 2 }
            picks = mine
            noKids = try await client.subtitlePreferences().noKids ?? false
        } catch {
            problem = "Couldn't load your genres. Check the connection and try again."
        }
    }

    private func more() async {
        guard !fetching, let client = app.client else { return }
        fetching = true
        loading = queue.isEmpty
        problem = nil
        do {
            let fresh = try await client.tuneNext()
            let have = Set(queue.map(\.id))
            queue += fresh.filter { !have.contains($0.id) && !answered.contains($0.id) }
        } catch {
            problem = "Couldn't load titles. Check the connection and try again."
        }
        loading = false
        fetching = false
    }

    private func cycle(_ id: String) {
        guard let before = picks, let client = app.client else { return }
        let next = before.cycled(id)
        picks = next
        problem = nil
        Task {
            do { _ = try await client.saveTaste(TasteUpdate(genres: next)) } catch {
                picks = before
                problem = "Couldn't save your genres. Try again."
            }
        }
    }

    private func hideKids(_ on: Bool) {
        guard let client = app.client else { return }
        noKids = on
        Task {
            do { _ = try await client.setNoKids(on) } catch {
                noKids = !on
                problem = "Couldn't save that setting. Try again."
            }
        }
    }

    /// The next card shows at once; the answer saves behind it.
    private func answer(_ rating: String) {
        guard let card = queue.first, let client = app.client else { return }
        answered.insert(card.id)
        queue.removeFirst()
        problem = nil
        Task {
            do {
                try await client.rateTitle(id: card.id, rating: rating)
                if queue.count <= 3 { await more() }
            } catch {
                answered.remove(card.id)
                queue.insert(card, at: 0)
                problem = "Couldn't save that answer. Try again."
            }
        }
    }
}

/// The occasional card on Home asking for a few ratings; the server says when.
struct TunePromptCard: View {
    @Environment(AppModel.self) private var app
    @State private var show = false
    /// The profile already asked about, so the card stays put once shown.
    @State private var asked: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if show {
                Text("Help Tachyon pick better: rate a few titles")
                    .bodyText(Metrics.pick(16, tv: 28), weight: 600)
                    .foregroundStyle(Palette.ink)
                WrapLayout {
                    NavigationLink("Rate titles", value: Route.tune)
                        .buttonStyle(PrimaryButtonStyle())
                    Button("Not now") { show = false }
                        .buttonStyle(SecondaryButtonStyle())
                    Button("Don't ask again") {
                        show = false
                        Task { try? await app.client?.tunePromptAction("never") }
                    }
                    .buttonStyle(SecondaryButtonStyle())
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Metrics.gutter)
        .task(id: app.profile?.name) {
            guard let client = app.client, asked != app.profile?.name else { return }
            asked = app.profile?.name
            // older servers have no prompt: nothing shows
            show = (try? await client.tunePrompt()) ?? false
            if show { try? await client.tunePromptAction("shown") }
        }
    }
}
