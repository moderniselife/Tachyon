import SwiftUI
import TachyonKit

/// Search Seerr, request a film or series, and see the status of your requests.
struct RequestsView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    var initialQuery: String = ""

    @State private var query = ""
    @State private var hits: [RequestHit] = []
    @State private var searching = false
    @State private var searchError: String?
    @State private var mine: [MediaRequest] = []
    @State private var mineLoaded = false
    @State private var mineError: String?
    @State private var requested: Set<String> = []
    @State private var pending: String?
    @State private var actionError: String?
    @State private var didSeed = false
    /// What's being requested: `` (films and series), `music` or `books`.
    @State private var section = ""
    private var music: Bool { section == "music" }
    private var books: Bool { section == "books" }

    private var status: RequestsStatus? { app.requestsStatus }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                Text("Requests")
                    .display(Metrics.pick(30, pad: 38, tv: 64), weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                    .accessibilityAddTraits(.isHeader)

                if let status, !status.enabled {
                    Text("Requests aren\u{2019}t set up on this server. An admin can connect Seerr under Admin \u{203A} Requests.")
                        .bodyText(Metrics.pick(15, tv: 24))
                        .foregroundStyle(Palette.muted)
                } else {
                    if status?.music == true || status?.books == true { kindPicker }
                    searchField
                    if music {
                        MusicRequestsSection(query: query.trimmingCharacters(in: .whitespacesAndNewlines))
                    } else if books {
                        BookRequestsSection(query: query.trimmingCharacters(in: .whitespacesAndNewlines))
                    } else {
                        if let status, !status.canRequest {
                            Text("This profile can browse but can\u{2019}t request.")
                                .bodyText(Metrics.pick(13, tv: 20), style: .footnote)
                                .foregroundStyle(Palette.muted)
                        }
                        if let actionError { ErrorBanner(message: actionError) }
                        results
                        mineSection
                    }
                }
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, Metrics.pick(12, tv: 24))
            .frame(maxWidth: Metrics.isTV ? 1500 : .infinity, alignment: .leading)
            // Left-aligned like the other pages, with the backdrop behind the whole screen.
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .ambientPage()
        .task {
            if !didSeed { didSeed = true; query = initialQuery }
            await loadMine()
        }
        .task(id: section + ":" + query) { await search() }
        // While something is downloading, look again so its bar moves.
        .task(id: mine.contains { RequestProgressLogic.isMoving($0.progress) }) {
            while mine.contains(where: { RequestProgressLogic.isMoving($0.progress) }), !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
                if Task.isCancelled { return }
                await loadMine()
            }
        }
    }

    private var prompt: String {
        music ? "Find an artist or album to request" : books ? "Find a book to request" : "Find a film or series to request"
    }

    private var kindPicker: some View {
        HStack(spacing: 8) {
            Button { section = "" } label: { Chip(label: "Films & series", selected: section.isEmpty) }
                .buttonStyle(FocusRingStyle(radius: 30))
            if status?.music == true {
                Button { section = "music" } label: { Chip(label: "Music", selected: music) }
                    .buttonStyle(FocusRingStyle(radius: 30))
            }
            if status?.books == true {
                Button { section = "books" } label: { Chip(label: "Books", selected: books) }
                    .buttonStyle(FocusRingStyle(radius: 30))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("What to request")
    }

    private var searchField: some View {
        HStack(spacing: 12) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.muted).accessibilityHidden(true)
            TextField(prompt, text: $query)
                .bodyText(Metrics.pick(17, tv: 28))
                .foregroundStyle(Palette.text)
                #if os(iOS)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                #endif
                .accessibilityLabel(prompt)
            if searching { ProgressView().tint(Palette.muted) }
        }
        .padding(.horizontal, Metrics.pick(14, tv: 24))
        .padding(.vertical, Metrics.pick(12, tv: 18))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 18), style: .continuous), weight: .thin)
        .frame(maxWidth: Metrics.isTV ? 1100 : .infinity, alignment: .leading)
    }

    @ViewBuilder
    private var results: some View {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        if let searchError {
            ErrorBanner(message: searchError)
        } else if q.count > 1, hits.isEmpty, !searching {
            Text("No matches.").bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
        } else if !hits.isEmpty {
            VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
                ForEach(hits) { hit in hitRow(hit) }
            }
        }
    }

    private func hitRow(_ h: RequestHit) -> some View {
        HStack(alignment: .top, spacing: Metrics.pick(12, tv: 24)) {
            poster(h.poster, width: Metrics.pick(64, tv: 120))
            VStack(alignment: .leading, spacing: 4) {
                Text(h.title).bodyText(Metrics.pick(16, tv: 26), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(2)
                Text(RequestLogic.meta(year: h.year, mediaType: h.mediaType))
                    .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft)
                if let o = h.overview, !o.isEmpty {
                    Text(o).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted).lineLimit(3)
                }
                hitAction(h)
            }
            Spacer(minLength: 0)
        }
        .padding(Metrics.pick(12, tv: 20))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 20), style: .continuous), weight: .thick)
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private func hitAction(_ h: RequestHit) -> some View {
        if let id = h.titleId {
            NavigationLink(value: Route.title(id)) { Text("Watch now") }
                .buttonStyle(PrimaryButtonStyle())
        } else if requested.contains(h.id) || h.status != "none" {
            Text(requested.contains(h.id) ? "Requested" : RequestLogic.statusLabel(h.status))
                .bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote)
                .foregroundStyle(accent)
        } else if RequestLogic.canRequest(h, allowed: status?.canRequest == true) {
            Button { Task { await request(h) } } label: {
                Text(pending == h.id ? "Requesting\u{2026}" : RequestLogic.requestLabel(h))
            }
            .buttonStyle(PrimaryButtonStyle())
            .disabled(pending != nil)
        }
    }

    @ViewBuilder
    private var mineSection: some View {
        SectionTitle("Your requests").padding(.top, 8)
        if let mineError {
            Text(mineError).bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted)
        } else if mineLoaded, mine.isEmpty {
            Text("Nothing requested yet.").bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
        } else {
            VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
                ForEach(mine) { r in mineRow(r) }
            }
        }
    }

    private func mineRow(_ r: MediaRequest) -> some View {
        HStack(spacing: Metrics.pick(12, tv: 20)) {
            poster(r.poster, width: Metrics.pick(40, tv: 72))
            VStack(alignment: .leading, spacing: 2) {
                Text(r.title).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(1)
                Text(RequestLogic.meta(year: r.year, mediaType: r.mediaType))
                    .bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
                Text(RequestLogic.statusLabel(r.status))
                    .bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .caption1).foregroundStyle(accent)
                RequestProgressView(progress: r.progress)
            }
            Spacer(minLength: 8)
            if let id = r.titleId {
                NavigationLink(value: Route.title(id)) { Text("Watch") }
                    .buttonStyle(SecondaryButtonStyle())
            } else {
                Button { Task { await cancel(r) } } label: { Text("Remove") }
                    .buttonStyle(SecondaryButtonStyle())
                    .accessibilityLabel("Remove request for \(r.title)")
            }
        }
        .padding(Metrics.pick(10, tv: 16))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 20), style: .continuous), weight: .thick)
    }

    private func poster(_ url: String?, width: CGFloat) -> some View {
        ZStack {
            Palette.surface2
            if let u = url.flatMap({ app.client?.mediaURL($0) }) {
                RemotePoster(url: u)
            }
        }
        .frame(width: width, height: width * 1.5)
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .accessibilityHidden(true)
    }

    // MARK: Actions

    private func search() async {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard section.isEmpty, q.count > 1, let client = app.client, status?.enabled != false else {
            hits = []
            searching = false
            searchError = nil
            return
        }
        try? await Task.sleep(nanoseconds: 300_000_000)
        if Task.isCancelled { return }
        searching = true
        do {
            let r = try await client.requestSearch(q)
            if Task.isCancelled { return }
            hits = r
            searchError = nil
        } catch {
            if Task.isCancelled { return }
            searchError = error.localizedDescription
            app.handle(error)
        }
        searching = false
    }

    private func loadMine() async {
        guard let client = app.client else { return }
        do {
            mine = try await client.myRequests()
            mineError = nil
        } catch {
            mineError = error.localizedDescription
            app.handle(error)
        }
        mineLoaded = true
    }

    private func request(_ h: RequestHit) async {
        guard let client = app.client, pending == nil else { return }
        pending = h.id
        actionError = nil
        do {
            try await client.createRequest(mediaType: h.mediaType, tmdbId: h.tmdbId)
            requested.insert(h.id)
            await loadMine()
        } catch {
            actionError = error.localizedDescription
            app.handle(error)
        }
        pending = nil
    }

    private func cancel(_ r: MediaRequest) async {
        guard let client = app.client else { return }
        do {
            try await client.cancelRequest(id: r.id)
        } catch {
            actionError = error.localizedDescription
        }
        await loadMine()
    }
}

/// A poster fetched through the shared image cache (Seerr posters are absolute TMDB URLs).
private struct RemotePoster: View {
    let url: URL
    @State private var loaded = false

    var body: some View {
        CachedImage(url: url, loaded: $loaded)
    }
}
