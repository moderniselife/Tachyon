import SwiftUI
import TachyonKit
import Observation

/// What the page for a title the library doesn't have remembers: what TMDB says, who has asked,
/// and what was requested from here.
@MainActor
@Observable
final class TmdbTitleModel {
    var preview: TmdbTitle?
    var error: String?
    /// A show's seasons with their aired episodes and what is already requested.
    var report: MissingReport?
    /// `mine` or `others` once known (films; a show's requests come with `report`).
    var requestedBy: String?
    /// The real status of the open request for the whole title (`pending`, `searching`, `sent`...).
    var requestStatus: String?
    /// On this profile's list (nil until known).
    var onList: Bool?
    /// What Request just answered (`watching`: someone else had asked, so it went on the list).
    var created: String?
    var seasonsRequested: Set<Int> = []
    var episodesRequested: Set<EpisodeRef> = []
    /// The request being sent: `all`, `s2`, `s2e5`, `list`.
    var busy: String?
    var message: String?
    var expanded: Set<Int> = []

    func load(mediaType: String, tmdbId: Int, app: AppModel) async {
        guard let client = app.client else { return }
        do {
            let p = try await client.tmdbTitle(mediaType: mediaType, tmdbId: tmdbId)
            if Task.isCancelled { return }
            preview = p
            error = nil
        } catch {
            if Task.isCancelled { return }
            if preview == nil { self.error = error.localizedDescription }
            app.handle(error)
            return
        }
        guard preview?.titleId == nil else { return }
        if let items = try? await client.wanted() {
            onList = items.contains { $0.mediaType == mediaType && $0.tmdbId == tmdbId }
        }
        guard app.requestsStatus?.enabled == true else { return }
        requestStatus = try? await client.requestStatus(mediaType: mediaType, tmdbId: tmdbId)
        if mediaType == "tv" {
            if app.requestsStatus?.canRequest == true { await refreshReport(tmdbId: tmdbId, app: app) }
        } else if let by = try? await client.requestedBy(mediaType: mediaType, tmdbId: tmdbId) {
            requestedBy = by
        }
    }

    private func refreshReport(tmdbId: Int, app: AppModel) async {
        guard let client = app.client else { return }
        if let r = try? await client.showSeasons(tmdbId: tmdbId) { report = r }
    }

    /// Asks for the whole film or show.
    func requestAll(app: AppModel) async {
        guard let p = preview else { return }
        await send(key: "all", app: app) { client in
            let r = try await client.createRequest(mediaType: p.mediaType, tmdbId: p.tmdbId)
            self.created = r.status
        }
    }

    func requestSeason(_ number: Int, app: AppModel) async {
        guard let p = preview else { return }
        await send(key: "s\(number)", app: app) { client in
            try await client.createRequest(mediaType: "tv", tmdbId: p.tmdbId, seasons: [number])
            self.seasonsRequested.insert(number)
        }
    }

    func requestEpisode(season: Int, episode: Int, app: AppModel) async {
        guard let p = preview else { return }
        await send(key: "s\(season)e\(episode)", app: app) { client in
            let ref = EpisodeRef(season: season, episode: episode)
            try await client.createRequest(mediaType: "tv", tmdbId: p.tmdbId, episodes: [ref])
            self.episodesRequested.insert(ref)
        }
    }

    private func send(key: String, app: AppModel, _ work: (TachyonClient) async throws -> Void) async {
        guard let client = app.client, let p = preview else { return }
        busy = key
        defer { busy = nil }
        message = nil
        do {
            try await work(client)
            if p.isShow { await refreshReport(tmdbId: p.tmdbId, app: app) }
            app.refreshToken += 1
        } catch {
            message = error.localizedDescription
            app.handle(error)
        }
    }

    func setList(_ on: Bool, app: AppModel) async {
        guard let client = app.client, let p = preview else { return }
        busy = "list"
        defer { busy = nil }
        message = nil
        do {
            try await client.setWanted(p.chartItem(), on: on)
            onList = on
            app.refreshToken += 1
        } catch {
            message = error.localizedDescription
            app.handle(error)
        }
    }

    func playTrailer(app: AppModel) async {
        guard let p = preview else { return }
        if let key = p.trailerKey {
            app.playYouTube(key)
            return
        }
        guard let client = app.client else { return }
        do {
            app.playYouTube(try await client.chartTrailer(p.chartItem()))
        } catch {
            message = "There's no trailer for this one."
        }
    }
}

/// The full page for something the library doesn't have (a chart entry, a search result, a
/// request, something waiting on My List): its art, story, trailer, cast and, for a show, every
/// season and episode, each with its own Request. If the library has it after all, it is the
/// normal title page.
struct TmdbTitleView: View {
    @Environment(AppModel.self) private var app
    let mediaType: String
    let tmdbId: Int
    @State private var model = TmdbTitleModel()

    private var canRequest: Bool { app.requestsStatus?.canRequest == true }
    private var region: String? { Locale.current.region?.identifier }

    var body: some View {
        Group {
            if let id = model.preview?.titleId {
                TitleView(id: id)
            } else if let p = model.preview {
                content(p)
            } else if let error = model.error {
                ErrorBanner(message: error) { Task { await model.load(mediaType: mediaType, tmdbId: tmdbId, app: app) } }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                Spinner().frame(maxHeight: .infinity)
            }
        }
        .ambientPage()
        .task(id: app.refreshToken) { await model.load(mediaType: mediaType, tmdbId: tmdbId, app: app) }
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.hidden, for: .navigationBar)
        #endif
    }

    // MARK: Request state

    private func state(_ p: TmdbTitle) -> ChartRequestState {
        ChartRequestState(p.chartItem(requested: p.isShow ? nil : model.requestedBy), created: model.created, listed: model.onList, requestStatus: model.requestStatus)
    }

    private func primary(_ p: TmdbTitle) -> (label: String, icon: String, done: Bool) {
        let st = state(p)
        if st.primaryDone { return (st.primary, "checkmark", true) }
        if p.isShow, model.report?.requested.all == true { return ("Requested", "checkmark", true) }
        return (st.primary, st.requested == .others ? "bell" : "plus", false)
    }

    private func seasonDone(_ number: Int, _ p: TmdbTitle) -> Bool {
        if model.seasonsRequested.contains(number) { return true }
        if model.report?.isRequested(number) == true { return true }
        return state(p).requested == .mine && p.isShow
    }

    private func episodeDone(season: Int, episode: Int, _ p: TmdbTitle) -> Bool {
        seasonDone(season, p)
            || model.episodesRequested.contains(EpisodeRef(season: season, episode: episode))
            || model.report?.isRequested(season: season, episode: episode) == true
    }

    // MARK: Pieces

    /// "2021 · 15 · 2h 11m · ★ 8.1", then the genres.
    @ViewBuilder
    private func metaLines(_ p: TmdbTitle, size: CGFloat) -> some View {
        let line = p.metaLine(region: region)
        if !line.isEmpty {
            Text(line).bodyText(size, style: .subheadline).foregroundStyle(Palette.ink2)
        }
        if !p.genres.isEmpty {
            Text(p.genres.prefix(3).joined(separator: " \u{00B7} ")).bodyText(size, style: .subheadline).foregroundStyle(Palette.ink2)
        }
    }

    private func statusLine(_ p: TmdbTitle) -> some View {
        let st = state(p)
        let on = st.requested != .none || st.onList || primary(p).done
        return StatusDot(color: on ? Palette.ready : Palette.wait, label: primary(p).done && st.requested == .none && !st.onList ? "Requested: you'll be told when it's ready" : st.status)
    }

    private func buttons(_ p: TmdbTitle) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            buttonRow(p).padding(.vertical, 8).padding(.horizontal, 8)
        }
        .scrollClipDisabled()
        .padding(.horizontal, -8)
    }

    /// Request (a show: all seasons), Trailer and My List.
    private func buttonRow(_ p: TmdbTitle) -> some View {
        let main = primary(p)
        let st = state(p)
        return HStack(spacing: Metrics.pick(10, tv: 18)) {
            if canRequest || st.requested != .none || main.done {
                Button {
                    Task {
                        if st.requested == .others { await model.setList(true, app: app) } else { await model.requestAll(app: app) }
                    }
                } label: {
                    Label(model.busy == "all" ? "One moment\u{2026}" : main.label, systemImage: main.icon)
                }
                .buttonStyle(PrimaryButtonStyle())
                .disabled(main.done || model.busy != nil)
            }
            Button { Task { await model.playTrailer(app: app) } } label: {
                Label("Trailer", systemImage: "play.fill")
            }
            .buttonStyle(SecondaryButtonStyle())
            Button { Task { await model.setList(!st.onList, app: app) } } label: {
                Label("My List", systemImage: st.onList ? "checkmark" : "plus")
            }
            .buttonStyle(SecondaryButtonStyle())
            .disabled(model.busy != nil)
            .accessibilityValue(st.onList ? "On your list" : "")
        }
    }

    @ViewBuilder
    private func notes(_ p: TmdbTitle) -> some View {
        if app.requestsStatus?.enabled != true {
            Text("Requests aren't set up on this server: ask the admin to add it.")
                .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.ink2)
        }
        if let m = model.message {
            Text(m).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.wait)
        }
    }

    @ViewBuilder
    private func storyBlock(_ p: TmdbTitle) -> some View {
        if let t = p.facts.tagline {
            Text(t)
                .bodyText(Metrics.pick(15, tv: 24), weight: 500, style: .callout)
                .italic()
                .foregroundStyle(Palette.soft)
                .fixedSize(horizontal: false, vertical: true)
        }
        if let o = p.overview, !o.isEmpty {
            Text(o)
                .bodyText(Metrics.pick(15, tv: 24))
                .foregroundStyle(Palette.soft)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: Metrics.isTV ? 900 : .infinity, alignment: .leading)
        }
    }

    // MARK: Seasons

    @ViewBuilder
    private func seasonsSection(_ p: TmdbTitle) -> some View {
        if p.isShow, !p.seasons.isEmpty {
            VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
                HStack {
                    SectionTitle("Seasons")
                    Spacer(minLength: 8)
                    if canRequest, !primary(p).done {
                        Button { Task { await model.requestAll(app: app) } } label: {
                            Text(model.busy == "all" ? "Requesting\u{2026}" : "Request all")
                        }
                        .buttonStyle(SecondaryButtonStyle())
                        .disabled(model.busy != nil)
                        .accessibilityLabel("Request all seasons")
                    }
                }
                ForEach(p.seasons) { s in seasonBlock(s, p) }
            }
        }
    }

    private func isUpcoming(_ number: Int) -> Bool {
        model.report?.upcomingSeasons.contains { $0.number == number } == true
    }

    private func seasonDetail(_ s: TmdbSeason) -> String {
        var parts: [String] = []
        if let n = s.episodeCount, n > 0 { parts.append(n == 1 ? "1 episode" : "\(n) episodes") }
        if let a = s.airDate, !a.isEmpty {
            parts.append(isUpcoming(s.number) ? "Starts \(Format.shortDate(a))" : String(a.prefix(4)))
        } else if isUpcoming(s.number) {
            parts.append("Not announced yet")
        }
        return parts.joined(separator: " \u{00B7} ")
    }

    private func seasonBlock(_ s: TmdbSeason, _ p: TmdbTitle) -> some View {
        let open = model.expanded.contains(s.number)
        return VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
            HStack(spacing: 12) {
                Button {
                    withAnimation(Motion.spring) {
                        if open { model.expanded.remove(s.number) } else { model.expanded.insert(s.number) }
                    }
                } label: {
                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(s.title)
                                .bodyText(Metrics.pick(15, tv: 22), weight: 600, style: .headline)
                                .foregroundStyle(Palette.text)
                                .multilineTextAlignment(.leading)
                            let detail = seasonDetail(s)
                            if !detail.isEmpty {
                                Text(detail).bodyText(Metrics.pick(13, tv: 18), style: .footnote).foregroundStyle(Palette.muted)
                            }
                        }
                        Spacer(minLength: 8)
                        Image(systemName: open ? "chevron.up" : "chevron.down")
                            .font(.system(size: Metrics.pick(13, tv: 20), weight: .semibold))
                            .foregroundStyle(Palette.ink3)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(FocusRingStyle(radius: 12))
                .accessibilityLabel("\(s.title). \(seasonDetail(s))")
                .accessibilityHint(open ? "Hides the episodes" : "Shows the episodes")
                if canRequest {
                    requestControl(done: seasonDone(s.number, p), key: "s\(s.number)", label: s.title) {
                        await model.requestSeason(s.number, app: app)
                    }
                }
            }
            if open { seasonBody(s, p) }
        }
        .padding(Metrics.pick(14, tv: 22))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(16, tv: 22)), weight: .thin)
    }

    @ViewBuilder
    private func seasonBody(_ s: TmdbSeason, _ p: TmdbTitle) -> some View {
        let episodes = model.report?.episodes(ofSeason: s.number) ?? []
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
            if let o = s.overview, !o.isEmpty {
                Text(o).bodyText(Metrics.pick(13.5, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if episodes.isEmpty {
                if isUpcoming(s.number) {
                    Text("Request it and it's fetched when it airs.")
                        .bodyText(Metrics.pick(13, tv: 18), style: .footnote).foregroundStyle(Palette.muted)
                }
            } else {
                ForEach(episodes) { e in episodeRow(e, season: s.number, p) }
            }
        }
    }

    private func episodeRow(_ e: MissingReport.MissingEpisode, season: Int, _ p: TmdbTitle) -> some View {
        let name = (e.name?.isEmpty == false ? e.name : nil) ?? "Episode \(e.episode)"
        return HStack(spacing: Metrics.pick(12, tv: 20)) {
            TmdbImage(url: e.still)
                .frame(width: Metrics.pick(96, pad: 128, tv: 172), height: Metrics.pick(54, pad: 72, tv: 96))
                .clipShape(RoundedRectangle(cornerRadius: Radius.poster - 4, style: .continuous))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text("\(e.episode). \(name)")
                    .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
                    .foregroundStyle(Palette.text)
                    .lineLimit(2)
                if let a = e.airDate, !a.isEmpty {
                    Text(Format.shortDate(a)).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
                }
            }
            Spacer(minLength: 8)
            if canRequest {
                requestControl(done: episodeDone(season: season, episode: e.episode, p), key: "s\(season)e\(e.episode)", label: "episode \(e.episode): \(name)") {
                    await model.requestEpisode(season: season, episode: e.episode, app: app)
                }
            }
        }
    }

    @ViewBuilder
    private func requestControl(done: Bool, key: String, label: String, action: @escaping () async -> Void) -> some View {
        #if os(tvOS)
        // One button for all three states, never disabled: a button that goes disabled or is swapped for text drops
        // the Apple TV remote's focus back to the top of the page. Pressing it while busy or done does nothing.
        Button {
            if !done && model.busy == nil { Task { await action() } }
        } label: {
            Text(done ? "Requested" : (model.busy == key ? "Requesting\u{2026}" : "Request"))
        }
        .buttonStyle(SecondaryButtonStyle())
        .opacity(done ? 0.6 : 1)
        .accessibilityLabel(done ? "\(label), requested" : "Request \(label)")
        #else
        if done {
            Text("Requested")
                .bodyText(Metrics.pick(13, tv: 18), weight: 600, style: .footnote)
                .foregroundStyle(Palette.soft)
                .accessibilityLabel("\(label), requested")
        } else {
            Button { Task { await action() } } label: {
                Text(model.busy == key ? "Requesting\u{2026}" : "Request")
            }
            .buttonStyle(SecondaryButtonStyle())
            .disabled(model.busy != nil)
            .accessibilityLabel("Request \(label)")
        }
        #endif
    }

    // MARK: People, facts, more

    @ViewBuilder
    private func peopleRow(_ title: String, _ people: [TmdbPerson]) -> some View {
        if !people.isEmpty {
            VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
                SectionTitle(title)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(alignment: .top, spacing: Metrics.pick(12, tv: 24)) {
                        ForEach(people) { person in
                            #if os(tvOS)
                            TmdbPersonCard(person: person).focusable()
                            #else
                            TmdbPersonCard(person: person)
                            #endif
                        }
                    }
                    .padding(.vertical, 8)
                    .padding(.horizontal, 8)
                }
                .scrollClipDisabled()
                .padding(.horizontal, -8)
            }
        }
    }

    @ViewBuilder
    private func aboutSection(_ p: TmdbTitle) -> some View {
        let rows = p.facts.aboutRows()
        if !rows.isEmpty {
            VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
                SectionTitle("About")
                FactsBlock(rows: rows)
            }
        }
    }

    @ViewBuilder
    private func moreSection(_ p: TmdbTitle) -> some View {
        if !p.moreLikeThis.isEmpty {
            VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
                SectionTitle("More like this")
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                        ForEach(p.moreLikeThis) { m in
                            NavigationLink(value: m.titleId.map { Route.title($0) } ?? Route.tmdbTitle(mediaType: m.mediaType, tmdbId: m.tmdbId)) {
                                TmdbMoreCard(item: m)
                            }
                            .buttonStyle(FocusRingStyle(radius: Radius.poster))
                        }
                    }
                    .padding(.vertical, 10)
                    .padding(.horizontal, 8)
                }
                .scrollClipDisabled()
                .padding(.horizontal, -8)
            }
        }
    }

    /// Everything under the buttons, in reading order.
    @ViewBuilder
    private func sections(_ p: TmdbTitle) -> some View {
        seasonsSection(p)
        peopleRow("Cast", p.cast)
        peopleRow("Crew", p.crew)
        aboutSection(p)
        moreSection(p)
    }

    // MARK: Layout

    @ViewBuilder
    private func content(_ p: TmdbTitle) -> some View {
        #if os(tvOS)
        HStack(alignment: .top, spacing: 60) {
            VStack(alignment: .leading, spacing: 22) {
                TmdbImage(url: p.poster ?? p.backdrop)
                    .frame(width: 300, height: 450)
                    .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                    .accessibilityHidden(true)
                metaLines(p, size: 18)
                statusLine(p)
            }
            .frame(width: 300)
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    Text(p.title).display(80, weight: 700).foregroundStyle(Palette.text).lineLimit(2).minimumScaleFactor(0.5)
                        .shadow(color: .black.opacity(0.45), radius: 18, y: 2)
                        .accessibilityAddTraits(.isHeader)
                    buttons(p).padding(.vertical, 6)
                    notes(p)
                    storyBlock(p)
                    sections(p)
                }
                .padding(.trailing, Metrics.gutter)
                .padding(.vertical, 20)
                // Room inside the scroll view's edge for a focused button's lift and ring.
                .padding(.leading, 36)
            }
            .padding(.leading, -36)
        }
        .padding(.leading, Metrics.gutter)
        .padding(.top, 40)
        .background {
            GeometryReader { geo in
                TmdbImage(url: p.backdrop ?? p.poster)
                    .frame(width: geo.size.width, height: geo.size.height)
                    .clipped()
                    .scaleEffect(1.06)
                    .blur(radius: 14)
            }
            .ignoresSafeArea()
        }
        #else
        stacked(p)
        #endif
    }

    #if !os(tvOS)
    private func stacked(_ p: TmdbTitle) -> some View {
        ZStack(alignment: .top) {
            // Backdrop full-bleed at the top; the details rise over it in a glass sheet.
            GeometryReader { geo in
                TmdbImage(url: p.backdrop ?? p.poster)
                    .frame(width: geo.size.width, height: geo.size.height * 0.62)
                    .overlay {
                        LinearGradient(colors: [.clear, Palette.night.opacity(0.6)], startPoint: UnitPoint(x: 0.5, y: 0.5), endPoint: .bottom)
                    }
                    .clipped()
                    .ignoresSafeArea(edges: .top)
            }
            .ignoresSafeArea(edges: .horizontal)
            ScrollView {
                VStack(spacing: 0) {
                    Color.clear
                        .containerRelativeFrame(.vertical) { h, _ in h * (Metrics.isPad ? 0.42 : 0.38) }
                    VStack(alignment: .leading, spacing: 16) {
                        HStack(alignment: .bottom, spacing: 16) {
                            TmdbImage(url: p.poster ?? p.backdrop)
                                .frame(width: Metrics.pick(110, pad: 160, tv: 110), height: Metrics.pick(165, pad: 240, tv: 165))
                                .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous).strokeBorder(Color.white.opacity(0.18), lineWidth: 1))
                                .padding(.top, -Metrics.pick(70, pad: 110, tv: 70))
                                .accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 6) {
                                Text(p.title)
                                    .display(Metrics.pick(28, pad: 40, tv: 28), weight: 700, scaled: true)
                                    .foregroundStyle(Palette.ink)
                                    .fixedSize(horizontal: false, vertical: true)
                                    .accessibilityAddTraits(.isHeader)
                                metaLines(p, size: 14)
                            }
                        }
                        statusLine(p)
                        buttons(p)
                        notes(p)
                        storyBlock(p)
                        sections(p)
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.top, 20)
                    .padding(.bottom, 60)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .glassSurface(shape: glassSheetShape(), weight: .thick)
                }
            }
            .animation(Motion.spring, value: model.expanded)
        }
    }
    #endif
}

/// An image from an absolute URL (TMDB's), on a dim card until it arrives.
private struct TmdbImage: View {
    let url: String?
    @State private var loaded = false

    var body: some View {
        Palette.surface2.overlay {
            GeometryReader { geo in
                CachedImage(url: url.flatMap(URL.init(string:)), loaded: $loaded)
                    .frame(width: geo.size.width, height: geo.size.height)
                    .clipped()
            }
        }
    }
}

/// A cast or crew member: round photo, name, and the role or job.
private struct TmdbPersonCard: View {
    let person: TmdbPerson
    @Environment(\.isFocused) private var isFocused

    var body: some View {
        let d = Metrics.pick(72, pad: 84, tv: 120)
        VStack(spacing: 6) {
            TmdbImage(url: person.photo)
                .frame(width: d, height: d)
                .clipShape(Circle())
                .overlay { if isFocused { Circle().stroke(Color.white.opacity(0.92), lineWidth: 3) } }
            Text(person.name)
                .bodyText(Metrics.pick(12.5, tv: 18), weight: 600, style: .caption1)
                .foregroundStyle(Palette.text)
                .lineLimit(1)
            if let s = person.subtitle {
                Text(s)
                    .bodyText(Metrics.pick(11.5, tv: 16), style: .caption2)
                    .foregroundStyle(Palette.muted)
                    .lineLimit(1)
            }
        }
        .frame(width: Metrics.pick(92, pad: 104, tv: 160))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([person.name, person.subtitle].compactMap { $0 }.joined(separator: ", "))
    }
}

/// A poster in "More like this".
private struct TmdbMoreCard: View {
    let item: TmdbMore

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            TmdbImage(url: item.poster)
                .frame(width: Metrics.posterWidth, height: Metrics.posterHeight)
                .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                .overlay {
                    if item.poster == nil {
                        Text(item.title).bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.ink2)
                            .multilineTextAlignment(.center).padding(10)
                    }
                }
            Text(item.title).bodyText(Metrics.pick(13, tv: 20), weight: 600).foregroundStyle(Palette.text).lineLimit(1)
            Text(item.titleId != nil ? "In your library" : (item.year.map(String.init) ?? " "))
                .bodyText(Metrics.pick(12, tv: 18)).foregroundStyle(Palette.muted)
        }
        .frame(width: Metrics.posterWidth, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(item.title)\(item.year.map { ", \($0)" } ?? ""), \(item.titleId != nil ? "in your library" : "not in the library")")
    }
}

/// Label and value lines ("Status: Ended", "Original language: English") on a glass card; the
/// About block of a title page, here or in the library.
struct FactsBlock: View {
    let rows: [TitleFacts.Row]

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
            ForEach(rows) { r in
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    Text(r.label)
                        .bodyText(Metrics.pick(13, tv: 20), style: .footnote)
                        .foregroundStyle(Palette.muted)
                        .frame(width: Metrics.pick(110, pad: 140, tv: 260), alignment: .leading)
                    Text(r.value)
                        .bodyText(Metrics.pick(14, tv: 22), style: .subheadline)
                        .foregroundStyle(Palette.soft)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .accessibilityElement(children: .combine)
            }
        }
        .padding(Metrics.pick(14, tv: 22))
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(16, tv: 22)), weight: .thin)
        #if os(tvOS)
        .focusable()
        #endif
    }
}
