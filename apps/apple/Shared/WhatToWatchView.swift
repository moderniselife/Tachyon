import SwiftUI
import TachyonKit

// "Not sure what to watch?": a few easy questions (film or show, a mood, how much time, who is
// watching) and a pick with the reason for it. The server does the choosing (`GET /what-to-watch`);
// this is the questions, the big pick with "Something else", and "More like this" / "Not this" on
// the posters behind it.

/// Home's card that opens the screen.
struct WhatToWatchCard: View {
    var body: some View {
        NavigationLink(value: Route.whatToWatch) {
            HStack(spacing: Metrics.pick(14, tv: 26)) {
                Image(systemName: "sparkles")
                    .font(.system(size: Metrics.pick(26, tv: 44), weight: .semibold))
                    .foregroundStyle(Palette.ink)
                VStack(alignment: .leading, spacing: 4) {
                    Text("Not sure what to watch?")
                        .bodyText(Metrics.pick(17, tv: 30), weight: 700, style: .headline)
                        .foregroundStyle(Palette.ink)
                    Text("Answer a few quick questions and we'll pick something for you.")
                        .bodyText(Metrics.pick(14, tv: 22), style: .subheadline)
                        .foregroundStyle(Palette.soft)
                        .multilineTextAlignment(.leading)
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.right")
                    .font(.system(size: Metrics.pick(14, tv: 24), weight: .semibold))
                    .foregroundStyle(Palette.muted)
            }
            .padding(Metrics.pick(16, tv: 32))
            .frame(maxWidth: .infinity, alignment: .leading)
            .glassSurface(shape: RoundedRectangle(cornerRadius: Radius.panel, style: .continuous), weight: .thin)
        }
        .buttonStyle(FocusRingStyle(radius: Radius.panel))
        .padding(.horizontal, Metrics.gutter)
        .accessibilityLabel("Not sure what to watch? Answer a few quick questions and we'll pick something for you.")
    }
}

struct WhatToWatchView: View {
    @Environment(AppModel.self) private var app

    private enum Step: Int {
        case kind, mood, time, audience, results
    }

    /// A button: its words, an optional line under them, and the value it sends (nil: no answer).
    private typealias Option = (label: String, caption: String?, value: String?)

    @State private var step = Step.kind
    @State private var answers = WhatAnswers()
    @State private var data: WhatToWatch?
    @State private var shelves: [DiscoverRow] = []
    @State private var loading = false
    @State private var failed = false
    @State private var offset = 0
    /// Only the newest answer from the server counts.
    @State private var generation = 0

    private static let moods: [Option] = [
        ("Cozy", nil, "cozy"),
        ("Feel-good", nil, "feel-good"),
        ("Make me laugh", nil, "laugh"),
        ("Edge of my seat", nil, "edge"),
        ("Mind-bending", nil, "mind-bending"),
        ("Date night", nil, "date-night"),
        ("Scary", nil, "scary"),
        ("Big adventure", nil, "adventure"),
        ("Any mood", nil, nil),
    ]

    private var timeOptions: [Option] {
        switch answers.kind {
        case "movie":
            return [("Under 90 minutes", nil, "quick"), ("A full film", nil, "evening"), ("No limit", nil, nil)]
        case "show":
            return [
                ("Short episodes", "Episodes under 30 minutes", "quick"),
                ("Finish by Sunday", nil, "weekend"),
                ("A long one to settle into", nil, "long"),
                ("No limit", nil, nil),
            ]
        default:
            return [("Under 90 minutes", nil, "quick"), ("Finish by Sunday", nil, "weekend"), ("No limit", nil, nil)]
        }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 34)) {
                VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                    Text(heading)
                        .display(Metrics.pick(26, tv: 44), weight: 700)
                        .foregroundStyle(Palette.ink)
                        .accessibilityAddTraits(.isHeader)
                    stepBody
                    if step != .kind && step != .results { backButton }
                }
                .frame(maxWidth: Metrics.pick(700, pad: 900, tv: 1500), alignment: .leading)
                .frame(maxWidth: .infinity, alignment: step == .results ? .center : .leading)
                .padding(.horizontal, Metrics.gutter)
                if step == .kind || step == .results {
                    if failed && step == .kind {
                        ErrorBanner(message: "We couldn't load suggestions. Check your connection and try again.") { Task { await load() } }
                    }
                    ForEach(shelves) { row in WhatShelf(row: row) }
                }
            }
            .padding(.vertical, 24)
        }
        .ambientPage()
        // coming back from a title keeps the answers and the pick where they were
        .task { if data == nil && shelves.isEmpty && step == .kind { await load() } }
        #if os(tvOS)
        .onExitCommand { if step != .kind { goBack() } }
        #endif
    }

    private var heading: String {
        switch step {
        case .kind: return "Film or show?"
        case .mood: return "What's the mood?"
        case .time: return "How much time have you got?"
        case .audience: return "Who's watching?"
        case .results: return "Here's what we'd watch"
        }
    }

    @ViewBuilder
    private var stepBody: some View {
        switch step {
        case .kind:
            options([("Film", nil, "movie"), ("Show", nil, "show"), ("Either", nil, nil)]) { v in
                answers.kind = v
                step = .mood
            }
            Button { showResults() } label: { Label("Surprise me", systemImage: "shuffle") }
                .buttonStyle(PrimaryButtonStyle())
        case .mood:
            options(Self.moods) { v in
                answers.mood = v
                step = .time
            }
        case .time:
            options(timeOptions) { v in
                answers.time = v
                step = .audience
            }
        case .audience:
            options([("Just me", nil, "solo"), ("Me and my partner", nil, "partner"), ("The family, with kids", nil, "family")]) { v in
                answers.audience = v
                showResults()
            }
        case .results:
            results
        }
    }

    private func options(_ items: [Option], pick: @escaping (String?) -> Void) -> some View {
        WrapLayout(spacing: Metrics.pick(10, tv: 20)) {
            ForEach(items.indices, id: \.self) { i in
                Button { pick(items[i].value) } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(items[i].label)
                        if let c = items[i].caption {
                            Text(c).bodyText(Metrics.pick(12, tv: 18), weight: 400, style: .caption1)
                        }
                    }
                }
                .buttonStyle(SecondaryButtonStyle())
            }
        }
    }

    private var backButton: some View {
        Button { goBack() } label: { Label("Back", systemImage: "chevron.left") }
            .buttonStyle(SecondaryButtonStyle())
    }

    // MARK: Results

    @ViewBuilder
    private var results: some View {
        if failed {
            ErrorBanner(message: "We couldn't load suggestions. Check your connection and try again.") { Task { await load() } }
        } else if let d = data {
            if d.picks.isEmpty {
                Text("Nothing in your library fits that yet. Try changing an answer.")
                    .bodyText(Metrics.pick(16, tv: 26))
                    .foregroundStyle(Palette.ink2)
            } else {
                resultBody(d)
            }
            HStack(spacing: Metrics.pick(10, tv: 20)) {
                backButton
                Button { startOver() } label: { Label("Start over", systemImage: "arrow.counterclockwise") }
                    .buttonStyle(SecondaryButtonStyle())
            }
        } else {
            Spinner().frame(maxWidth: .infinity).padding(.vertical, 40)
        }
    }

    private func resultBody(_ d: WhatToWatch) -> some View {
        let n = d.picks.count
        let big = d.picks[offset % n]
        let others = (1..<min(n, 5)).map { d.picks[(offset + $0) % n] }
        return VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 34)) {
            if let note = d.loosenedNote {
                Text(note)
                    .bodyText(Metrics.pick(14, tv: 22))
                    .foregroundStyle(Palette.muted)
            }
            BigWhatPick(pick: big, canSkip: n > 1) { offset = (offset + 1) % n }
            if !others.isEmpty {
                Text("Not quite right? Tell me more")
                    .display(Metrics.pick(20, tv: 34), weight: 700)
                    .foregroundStyle(Palette.ink)
                    .accessibilityAddTraits(.isHeader)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(alignment: .top, spacing: Metrics.rowSpacing) {
                        ForEach(others) { p in
                            VStack(alignment: .leading, spacing: 8) {
                                NavigationLink(value: Route.title(p.card.id)) {
                                    PosterCard(card: .title(p.card))
                                }
                                .buttonStyle(FocusRingStyle(radius: Radius.poster))
                                TellMeButton(label: "More like this", icon: "hand.thumbsup") { refine(like: p.id) }
                                TellMeButton(label: "Not this", icon: "hand.thumbsdown") { refine(exclude: p.id) }
                            }
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 14)
                }
                .scrollClipDisabled()
            }
        }
        .opacity(loading ? 0.5 : 1)
    }

    // MARK: Moves

    private func goBack() {
        switch step {
        case .kind: break
        case .mood: step = .kind
        case .time: step = .mood
        case .audience: step = .time
        case .results:
            answers.like = []
            answers.exclude = []
            data = nil
            failed = false
            step = .audience
        }
    }

    private func showResults() {
        answers.like = []
        answers.exclude = []
        data = nil
        offset = 0
        step = .results
        Task { await load() }
    }

    private func startOver() {
        answers = WhatAnswers()
        data = nil
        offset = 0
        step = .kind
        Task { await load() }
    }

    private func refine(like: String? = nil, exclude: String? = nil) {
        if let like, !answers.like.contains(like) { answers.like.append(like) }
        if let exclude, !answers.exclude.contains(exclude) { answers.exclude.append(exclude) }
        Task { await load() }
    }

    private func load() async {
        guard let client = app.client else { return }
        generation += 1
        let mine = generation
        loading = true
        failed = false
        do {
            let r = try await client.whatToWatch(answers)
            guard mine == generation else { return }
            data = r
            shelves = r.shelves
            offset = 0
            loading = false
        } catch {
            guard mine == generation, !Task.isCancelled else { return }
            failed = true
            loading = false
        }
    }
}

/// The pick: backdrop, why, how long, and Details / Something else.
private struct BigWhatPick: View {
    let pick: WhatPick
    let canSkip: Bool
    let onNext: () -> Void

    var body: some View {
        ZStack(alignment: .bottomLeading) {
            ArtView(art: pick.card.art, title: "", shape: .backdrop, pixelWidth: Metrics.isTV ? 1600 : 1000)
            LinearGradient(colors: [Palette.night.opacity(0.92), Palette.night.opacity(0.4), .clear], startPoint: .leading, endPoint: .trailing)
            LinearGradient(colors: [.clear, Palette.night.opacity(0.75)], startPoint: .center, endPoint: .bottom)
            VStack(alignment: .leading, spacing: Metrics.pick(6, pad: 10, tv: 14)) {
                Text(pick.card.title)
                    .display(Metrics.pick(26, pad: 38, tv: 64), weight: 700)
                    .foregroundStyle(Palette.text)
                    .lineLimit(2)
                    .minimumScaleFactor(0.6)
                if let d = pick.detail, !d.isEmpty {
                    Text(d)
                        .bodyText(Metrics.pick(13, tv: 22), weight: 600)
                        .foregroundStyle(Palette.soft)
                }
                if !pick.reason.isEmpty {
                    Text(pick.reason)
                        .bodyText(Metrics.pick(13, tv: 22))
                        .foregroundStyle(Palette.soft)
                        .lineLimit(3)
                }
                if let o = pick.overview, !o.isEmpty {
                    Text(o)
                        .bodyText(Metrics.pick(13, tv: 21))
                        .foregroundStyle(Palette.muted)
                        .lineLimit(3)
                        .frame(maxWidth: 720, alignment: .leading)
                }
                HStack(spacing: Metrics.pick(8, tv: 16)) {
                    NavigationLink(value: Route.title(pick.card.id)) { Label("Details", systemImage: "info.circle") }
                        .buttonStyle(PrimaryButtonStyle())
                    if canSkip {
                        Button(action: onNext) { Label("Something else", systemImage: "shuffle") }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                }
                .padding(.top, Metrics.pick(4, tv: 10))
            }
            .padding(Metrics.pick(16, pad: 28, tv: 48))
        }
        .frame(minHeight: Metrics.pick(300, pad: 400, tv: 480))
        .clipShape(RoundedRectangle(cornerRadius: Radius.panel, style: .continuous))
        .accessibilityElement(children: .contain)
    }
}

/// "More like this" / "Not this" under a poster: small, one line, as wide as the poster.
private struct TellMeButton: View {
    let label: String
    let icon: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Label(label, systemImage: icon)
                .bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .caption1)
                .foregroundStyle(Palette.ink2)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
                .frame(width: Metrics.posterWidth)
                .frame(minHeight: Metrics.pick(32, tv: 52))
                .glassSurface(shape: Capsule(), weight: .thin)
        }
        .buttonStyle(FocusRingStyle(radius: 30))
    }
}

/// One shelf: a row of posters, each opening its title.
private struct WhatShelf: View {
    let row: DiscoverRow

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            VStack(alignment: .leading, spacing: 2) {
                SectionTitle(row.title)
                if let s = row.subtitle {
                    Text(s).bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted).lineLimit(1)
                }
            }
            .padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(row.items) { item in
                        NavigationLink(value: Route.title(item.card.id)) {
                            VStack(alignment: .leading, spacing: 4) {
                                PosterCard(card: .title(item.card))
                                if let r = item.reason {
                                    Text(r)
                                        .bodyText(Metrics.pick(11, tv: 17), style: .caption2)
                                        .foregroundStyle(Palette.muted)
                                        .lineLimit(1)
                                        .frame(width: Metrics.posterWidth, alignment: .leading)
                                }
                            }
                        }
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
