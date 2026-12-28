import SwiftUI
import TachyonKit
import Observation

@MainActor
@Observable
final class TitleModel {
    var detail: TitleDetail?
    var episodes: [EpisodeCard] = []
    var seasonId: String?
    var error: String?
    var loadingEpisodes = false
    var watchedOverride: Bool?
    /// Episodes marked or unmarked on this page, ahead of the next load (id to watched).
    var episodeWatched: [String: Bool] = [:]
    var watchlistOverride: Bool?
    var favoriteOverride: Bool?
    /// "Not for me" (one star, 2 of 10) set or cleared on this page, ahead of the next load.
    var dislikeOverride: Bool?
    /// A one-line result to show (after marking the wrong language).
    var notice: String?
    /// "Marked as watched": a short line above the buttons that goes by itself.
    var watchedNote: String?
    private var watchedNoteTask: Task<Void, Never>?

    func say(_ text: String) {
        watchedNote = text
        watchedNoteTask?.cancel()
        watchedNoteTask = Task {
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled { watchedNote = nil }
        }
    }

    static func isWatched(_ d: TitleDetail, override: Bool?) -> Bool {
        override ?? (d.watched || (d.kind == .movie && Format.clamp(d.card.progress) >= 0.95))
    }
    /// The version picked on the title page; nil plays the server's default.
    var pickedFile: String?
    /// Seasons the library doesn't have (aired, or not out yet): requestable from the page.
    var missing: MissingReport?
    var requesting: Int?
    var justRequested: Set<Int> = []
    /// Single missing episodes asked for on this page (season, episode).
    var requestingEpisode: EpisodeRef?
    var justRequestedEpisodes: Set<EpisodeRef> = []
    /// This profile's hearts and 1-10 ratings, for the episode rows.
    var loved: Set<String> = []
    var ratings: [String: Int] = [:]

    func load(id: String, app: AppModel) async {
        guard let client = app.client else { return }
        if let m = try? await client.marks() {
            loved = Set(m.favorites)
            ratings = m.ratings
        }
        do {
            let d = try await client.title(id: id)
            if Task.isCancelled { return }
            detail = d
            error = nil
            if d.kind == .show || d.kind == .season {
                if seasonId == nil || !d.seasons.contains(where: { $0.id == seasonId }) {
                    seasonId = defaultSeason(d)
                }
                await loadEpisodes(showId: id, app: app)
            }
            if d.kind == .show, app.requestsStatus?.enabled == true, app.requestsStatus?.canRequest == true {
                missing = try? await client.missing(titleId: id)
            }
        } catch {
            if Task.isCancelled { return }
            self.error = error.localizedDescription
            app.handle(error)
        }
    }

    private func defaultSeason(_ d: TitleDetail) -> String? {
        guard !d.seasons.isEmpty else { return nil }
        if let n = d.next?.seasonNumber, let s = d.seasons.first(where: { $0.number == n }) { return s.id }
        return d.seasons[0].id
    }

    func loadEpisodes(showId: String, app: AppModel) async {
        guard let client = app.client, let d = detail else { return }
        // Shows with seasons list one season at a time; flat shows (absolute numbering) list everything.
        let source = d.seasons.isEmpty ? showId : (seasonId ?? d.seasons[0].id)
        loadingEpisodes = true
        defer { loadingEpisodes = false }
        do {
            let kids = try await client.children(id: source)
            if Task.isCancelled { return }
            episodes = kids.compactMap(\.episode)
            episodeWatched = [:]
        } catch {
            if Task.isCancelled { return }
            self.error = error.localizedDescription
            app.handle(error)
        }
    }

    func requestSeason(_ number: Int, app: AppModel) async {
        guard let client = app.client, let tmdb = missing?.tmdbId else { return }
        requesting = number
        defer { requesting = nil }
        do {
            try await client.createRequest(mediaType: "tv", tmdbId: tmdb, seasons: [number])
            justRequested.insert(number)
        } catch {
            app.handle(error)
            notice = error.localizedDescription
        }
    }

    func requestEpisode(season: Int, episode: Int, app: AppModel) async {
        guard let client = app.client, let tmdb = missing?.tmdbId else { return }
        let ref = EpisodeRef(season: season, episode: episode)
        requestingEpisode = ref
        defer { requestingEpisode = nil }
        do {
            try await client.createRequest(mediaType: "tv", tmdbId: tmdb, episodes: [ref])
            justRequestedEpisodes.insert(ref)
        } catch {
            app.handle(error)
            notice = error.localizedDescription
        }
    }

    func selectSeason(_ id: String, showId: String, app: AppModel) async {
        seasonId = id
        episodes = []
        await loadEpisodes(showId: showId, app: app)
    }

    func toggleWatchlist(id: String, app: AppModel) async {
        guard let client = app.client, let d = detail else { return }
        let target = !(watchlistOverride ?? d.inWatchlist)
        watchlistOverride = target
        do {
            try await client.setWatchlist(id: id, on: target)
            app.refreshToken += 1
        } catch {
            watchlistOverride = !target
            self.error = error.localizedDescription
            app.handle(error)
        }
    }

    func toggleFavorite(id: String, app: AppModel) async {
        guard let client = app.client, let d = detail else { return }
        let target = !(favoriteOverride ?? d.favorite)
        favoriteOverride = target
        do {
            try await client.setFavorite(id: id, on: target)
            // loving it takes back a "Not for me"
            if target, isDisliked(d) {
                dislikeOverride = false
                try await client.setRating(id: id, rating: nil)
            }
            app.tasteChanged()
        } catch {
            favoriteOverride = !target
            self.error = error.localizedDescription
            app.handle(error)
        }
    }

    /// "Not for me": the lowest rating but one star, so recommendations leave this title and ones
    /// like it out.
    static let dislikeRating = 2

    func isDisliked(_ d: TitleDetail) -> Bool {
        dislikeOverride ?? ((d.userRating ?? Int.max) <= Self.dislikeRating)
    }

    func toggleDislike(app: AppModel) async {
        guard let client = app.client, let d = detail else { return }
        let target = !isDisliked(d)
        dislikeOverride = target
        do {
            try await client.setRating(id: d.id, rating: target ? Self.dislikeRating : nil)
            if target, favoriteOverride ?? d.favorite {
                favoriteOverride = false
                try await client.setFavorite(id: d.id, on: false)
            }
            app.tasteChanged()
        } catch {
            dislikeOverride = !target
            self.error = error.localizedDescription
            app.handle(error)
        }
    }

    /// The heart on an episode.
    func toggleLove(_ id: String, app: AppModel) async {
        guard let client = app.client else { return }
        let on = !loved.contains(id)
        if on { loved.insert(id) } else { loved.remove(id) }
        do {
            try await client.setFavorite(id: id, on: on)
            app.tasteChanged()
        } catch {
            if on { loved.remove(id) } else { loved.insert(id) }
            app.handle(error)
        }
    }

    /// 1-5 stars (stored as 1-10), or nil to clear.
    func rate(_ id: String, stars: Int?, app: AppModel) async {
        guard let client = app.client else { return }
        let before = ratings[id]
        ratings[id] = stars.map { $0 * 2 }
        do {
            try await client.setRating(id: id, rating: stars.map { $0 * 2 })
            app.tasteChanged()
        } catch {
            ratings[id] = before
            app.handle(error)
        }
    }

    /// What "Report a problem" offers (loaded with the page; empty on an older server).
    var problems: [IssueProblem] = []

    func loadProblems(app: AppModel) async {
        guard problems.isEmpty, let client = app.client else { return }
        problems = (try? await client.issueProblems()) ?? []
    }

    func report(id: String, problem: IssueProblem, message: String?, app: AppModel) async {
        guard let client = app.client else { return }
        do {
            // the device's recent memory and playback notes go with it (no titles or names)
            let full = DiagnosticsLog.shared.attaching(to: message)
            try await client.reportIssue(titleId: id, problem: problem.key, message: full)
            reportNotice = "Thanks. Your report (\(problem.label.lowercased())) was sent."
        } catch {
            reportNotice = error.localizedDescription
        }
    }

    /// What the last report said back.
    var reportNotice: String?

    func markWrongLanguage(id: String, label: String, app: AppModel) async {
        guard let client = app.client else { return }
        do {
            let r = try await client.markWrongLanguage(id: id)
            notice = r.summary(label)
            app.refreshToken += 1
        } catch {
            notice = error.localizedDescription
        }
    }

    func isEpisodeWatched(_ ep: EpisodeCard) -> Bool { episodeWatched[ep.id] ?? ep.watched }

    /// Marks one episode watched, or takes it back (the same routes as the whole title's button).
    func toggleEpisodeWatched(_ ep: EpisodeCard, app: AppModel) async {
        guard let client = app.client else { return }
        let target = !isEpisodeWatched(ep)
        episodeWatched[ep.id] = target
        say(target ? "Marked \(ep.code) as watched" : "Marked \(ep.code) as unwatched")
        do {
            try await client.setWatched(id: ep.id, watched: target)
            app.refreshToken += 1
        } catch {
            episodeWatched[ep.id] = !target
            say("That didn't go through. Try again.")
        }
    }

    func toggleWatched(id: String, app: AppModel) async {
        guard let client = app.client, let d = detail else { return }
        let target = !Self.isWatched(d, override: watchedOverride)
        watchedOverride = target
        say(target ? "Marked as watched" : "Marked as unwatched")
        do {
            try await client.setWatched(id: id, watched: target)
            app.refreshToken += 1
        } catch {
            watchedOverride = !target
            say("That didn't go through. Try again.")
        }
    }
}

struct TitleView: View {
    @Environment(AppModel.self) private var app
    let id: String
    @State private var model = TitleModel()
    /// "Something else" asks for a few words before it is sent.
    @State private var describing: (id: String, problem: IssueProblem)?
    @State private var describeText = ""
    @State private var trailerNote: String?
    @State private var testingConnection = false
    #if os(macOS)
    private let sizeClass: UserInterfaceSizeClass? = .regular
    #else
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    var body: some View {
        Group {
            if let d = model.detail {
                content(d)
            } else if let error = model.error {
                ErrorBanner(message: error) { Task { await model.load(id: id, app: app) } }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                Spinner().frame(maxHeight: .infinity)
            }
        }
        .ambientPage()
        .shareToolbarItem(url: model.detail.flatMap { app.client?.shareLink(.title, id: $0.id) }, title: model.detail?.card.title ?? "")
        .onChange(of: model.detail?.art, initial: true) { _, art in app.setAmbient(art) }
        .task {
            // Get the file ready on the server while the page is read, so Play starts at once.
            try? await app.client?.warm(id: id)
        }
        .task(id: app.refreshToken) {
            // Folding or unfolding rebuilds the shell; pick the already-loaded page back up instead of refetching.
            if let cached = app.titleModels[id], cached !== model { model = cached }
            if app.titleModels.count > 12 { app.titleModels = [:] }
            app.titleModels[id] = model
            await model.load(id: id, app: app)
        }
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.hidden, for: .navigationBar)
        #endif
    }

    // MARK: Pieces

    private func playId(_ d: TitleDetail) -> String { d.next?.id ?? d.id }

    /// The version chooser is for a movie or episode with more than one file.
    private func chosenVersion(_ d: TitleDetail) -> Version? {
        guard d.next == nil, d.versions.count > 1 else { return nil }
        return VersionPicker.resolve(d.versions, picked: model.pickedFile)
    }

    /// Only a version other than the server's default needs to be sent.
    private func playFileId(_ d: TitleDetail) -> String? {
        guard let v = chosenVersion(d), v.fileId != VersionPicker.defaultVersion(d.versions)?.fileId else { return nil }
        return v.fileId
    }

    @ViewBuilder
    private func versionRows(_ g: VersionPicker.Group, chosen: Version) -> some View {
        ForEach(g.versions) { v in
            Button {
                model.pickedFile = v.fileId
            } label: {
                Label(VersionPicker.text(v), systemImage: v.fileId == chosen.fileId ? "checkmark" : "film")
            }
        }
    }

    @ViewBuilder
    private func versionMenu(_ d: TitleDetail) -> some View {
        if let chosen = chosenVersion(d) {
            let groups = VersionPicker.groups(d.versions)
            Menu {
                ForEach(groups) { g in
                    if groups.count > 1 {
                        Section(g.name) { versionRows(g, chosen: chosen) }
                    } else {
                        versionRows(g, chosen: chosen)
                    }
                }
            } label: {
                Label(chosen.label, systemImage: "film.stack")
            }
            .buttonStyle(SecondaryButtonStyle())
            .accessibilityLabel("Version: \(chosen.label)")
        }
    }

    private func isWatched(_ d: TitleDetail) -> Bool {
        TitleModel.isWatched(d, override: model.watchedOverride)
    }

    private func factsLine(_ d: TitleDetail) -> String {
        var line = Format.facts(genres: d.genres, firstAired: d.firstAired, lastAired: d.lastAired, seasonCount: d.seasonCount)
        let cert = d.certification(region: Locale.current.region?.identifier)
        if d.kind == .movie {
            var parts: [String] = []
            if let y = d.year { parts.append(String(y)) }
            if let c = cert { parts.append(c) }
            if let r = d.runtimeMs { parts.append(Format.duration(ms: r)) }
            if let g = d.genres.first { parts.insert(g, at: 0) }
            line = parts.joined(separator: " \u{00B7} ")
        } else if let c = cert {
            // Shows: after the years (genre, years, rating, seasons), as on the TMDB page.
            var parts = line.isEmpty ? [] : line.components(separatedBy: " \u{00B7} ")
            let at = min(parts.count, (d.genres.isEmpty ? 0 : 1) + (Format.year(of: d.firstAired) == nil ? 0 : 1))
            parts.insert(c, at: at)
            line = parts.joined(separator: " \u{00B7} ")
        }
        return line
    }

    /// TMDB, Rotten Tomatoes, IMDb and Metacritic, as far as the server has them.
    @ViewBuilder
    private func ratingsLine(_ d: TitleDetail, size: CGFloat) -> some View {
        if let r = d.ratings, !r.line.isEmpty {
            Label(r.line, systemImage: "star.fill")
                .labelStyle(.titleAndIcon)
                .bodyText(size, weight: 600, style: .footnote)
                .foregroundStyle(Palette.soft)
                .accessibilityLabel("Ratings: \(r.line)")
        }
    }

    private func buttons(_ d: TitleDetail) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            if let note = model.watchedNote {
                Label(note, systemImage: "checkmark.circle.fill")
                    .bodyText(Metrics.pick(14, tv: 24), weight: 600, style: .footnote)
                    .foregroundStyle(Palette.soft)
                    .transition(.opacity)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            ScrollView(.horizontal, showsIndicators: false) {
                buttonRow(d).padding(.vertical, 8).padding(.horizontal, 8)
            }
            .scrollClipDisabled()
            .padding(.horizontal, -8)
        }
        .animation(.default, value: model.watchedNote)
    }

    /// Play and Mark watched; Watchlist, Favourite and Download as icons; the rest under More.
    private func buttonRow(_ d: TitleDetail) -> some View {
        HStack(spacing: Metrics.pick(10, tv: 18)) {
            Button { app.play(playId(d), fileId: playFileId(d)) } label: {
                Label(Format.playLabel(next: d.next, progress: d.card.progress), systemImage: "play.fill")
            }
            .buttonStyle(PrimaryButtonStyle())
            .disabled(!d.card.playable && d.next == nil)

            Button {
                Task { await model.toggleWatched(id: d.id, app: app) }
            } label: {
                Label(isWatched(d) ? (d.kind == .movie || d.kind == .episode ? "Watched" : "All watched") : (d.kind == .movie || d.kind == .episode ? "Mark watched" : "Mark all watched"), systemImage: isWatched(d) ? "checkmark.circle.fill" : "checkmark")
            }
            .buttonStyle(SecondaryButtonStyle())
            .accessibilityLabel(isWatched(d) ? "Watched. Mark as unwatched" : "Mark as watched")

            if d.kind == .movie || d.kind == .show {
                Button { Task { await playTrailer(d) } } label: {
                    Label("Watch trailer", systemImage: "film")
                }
                .buttonStyle(SecondaryButtonStyle())
            }

            let inList = model.watchlistOverride ?? d.inWatchlist
            Button {
                Task { await model.toggleWatchlist(id: d.id, app: app) }
            } label: {
                Image(systemName: inList ? "bookmark.fill" : "bookmark")
            }
            .buttonStyle(IconButtonStyle())
            .accessibilityLabel(inList ? "Remove from watchlist" : "Add to watchlist")

            let fav = model.favoriteOverride ?? d.favorite
            Button {
                Task { await model.toggleFavorite(id: d.id, app: app) }
            } label: {
                Image(systemName: fav ? "heart.fill" : "heart")
            }
            .buttonStyle(IconButtonStyle())
            .accessibilityLabel(fav ? "Loved. Remove the heart" : "Love this")

            if d.kind == .movie || d.kind == .show {
                let disliked = model.isDisliked(d)
                Button {
                    Task { await model.toggleDislike(app: app) }
                } label: {
                    Image(systemName: disliked ? "hand.thumbsdown.fill" : "hand.thumbsdown")
                }
                .buttonStyle(IconButtonStyle())
                .accessibilityLabel(disliked ? "Not for you. Tachyon won't suggest it. Undo" : "Not for me")
            }

            #if os(iOS)
            if d.kind == .movie || d.kind == .episode {
                DownloadButton(
                    titleId: d.id,
                    durationMs: d.runtimeMs,
                    sourceBytes: (d.versions.first { $0.fileId == playFileId(d) } ?? VersionPicker.defaultVersion(d.versions))?.size,
                    fileId: playFileId(d),
                    compact: true
                )
            }
            #endif

            moreMenu(d)
        }
        .alert("Wrong language", isPresented: Binding(get: { model.notice != nil }, set: { if !$0 { model.notice = nil } })) {
            Button("OK", role: .cancel) { model.notice = nil }
        } message: {
            Text(model.notice ?? "")
        }
        .alert("Trailer", isPresented: Binding(get: { trailerNote != nil }, set: { if !$0 { trailerNote = nil } })) {
            Button("OK", role: .cancel) { trailerNote = nil }
        } message: {
            Text(trailerNote ?? "")
        }
        .alert("Report a problem", isPresented: Binding(get: { model.reportNotice != nil }, set: { if !$0 { model.reportNotice = nil } })) {
            Button("OK", role: .cancel) { model.reportNotice = nil }
        } message: {
            Text(model.reportNotice ?? "")
        }
        .alert("What's wrong?", isPresented: Binding(get: { describing != nil }, set: { if !$0 { describing = nil } })) {
            TextField("Describe the problem", text: $describeText)
            Button("Send") {
                if let d = describing {
                    let text = describeText
                    Task { await model.report(id: d.id, problem: d.problem, message: text, app: app) }
                }
                describing = nil
            }
            Button("Cancel", role: .cancel) { describing = nil }
        }
        .sheet(isPresented: $testingConnection) {
            ConnectionTestSheet(titleId: playId(d)) { testingConnection = false }
                .environment(app)
                .environment(\.accent, app.accentColor)
                .preferredColorScheme(.dark)
        }
        .task { await model.loadProblems(app: app) }
    }

    /// Everything that isn't used every day: versions, shuffle, wrong language.
    private func playTrailer(_ d: TitleDetail) async {
        guard let client = app.client else { return }
        do {
            app.playYouTube(try await client.titleTrailer(id: d.id))
        } catch {
            trailerNote = "There's no trailer for this one."
        }
    }

    private func moreMenu(_ d: TitleDetail) -> some View {
        Menu {
            if let chosen = chosenVersion(d) {
                let groups = VersionPicker.groups(d.versions)
                Menu("Version: \(chosen.label)") {
                    ForEach(groups) { g in
                        if groups.count > 1 {
                            Section(g.name) { versionRows(g, chosen: chosen) }
                        } else {
                            versionRows(g, chosen: chosen)
                        }
                    }
                }
            }
            if d.kind != .movie, model.episodes.contains(where: { $0.playable }) {
                Button {
                    if let pick = model.episodes.filter({ $0.playable }).randomElement() { app.play(pick.id) }
                } label: {
                    Label("Shuffle", systemImage: "shuffle")
                }
            }
            if d.card.playable || d.next != nil {
                Menu("Wrong language") {
                    ForEach(wrongLanguageTargets(d)) { t in
                        Button(t.label.prefix(1).uppercased() + t.label.dropFirst()) {
                            Task { await model.markWrongLanguage(id: t.id, label: t.label, app: app) }
                        }
                    }
                }
            }
            if d.card.playable || d.next != nil {
                Button {
                    testingConnection = true
                } label: {
                    Label("Test playback connection", systemImage: "network")
                }
            }
            if !model.problems.isEmpty {
                let targets = wrongLanguageTargets(d)
                Menu("Report a problem") {
                    if targets.count > 1 {
                        ForEach(targets) { t in
                            Menu(t.label.prefix(1).uppercased() + t.label.dropFirst()) { problemRows(id: t.id) }
                        }
                    } else if let t = targets.first {
                        problemRows(id: t.id)
                    }
                }
            }
        } label: {
            Image(systemName: "ellipsis")
        }
        .buttonStyle(IconButtonStyle())
        .accessibilityLabel("More")
    }

    /// The problems to pick from, under their headings; "Something else" asks for a few words.
    @ViewBuilder
    private func problemRows(id: String) -> some View {
        let kinds = model.problems.reduce(into: [String]()) { out, p in if !out.contains(p.kind) { out.append(p.kind) } }
        ForEach(kinds, id: \.self) { kind in
            Section(IssueProblem.heading(kind)) {
                ForEach(model.problems.filter { $0.kind == kind }) { p in
                    Button(p.label) {
                        if p.key == "other" {
                            describeText = ""
                            describing = (id, p)
                        } else {
                            Task { await model.report(id: id, problem: p, message: nil, app: app) }
                        }
                    }
                }
            }
        }
    }

    /// What "Wrong language" can mark from this page.
    private func wrongLanguageTargets(_ d: TitleDetail) -> [WrongLanguageTarget] {
        switch d.kind {
        case .movie: return [WrongLanguageTarget(id: d.id, label: "this film")]
        case .episode: return [WrongLanguageTarget(id: d.id, label: "this episode")]
        default:
            var out: [WrongLanguageTarget] = []
            if let sid = model.seasonId, let s = d.seasons.first(where: { $0.id == sid }) {
                out.append(WrongLanguageTarget(id: sid, label: s.number.map { "season \($0)" } ?? "this season"))
            }
            out.append(WrongLanguageTarget(id: d.id, label: "the whole show"))
            return out
        }
    }

    private func tagRow(_ d: TitleDetail) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                if let b = d.badge { BadgePill(badge: b) }
                ForEach(d.tags, id: \.self) { tag in
                    Text(tag)
                        .bodyText(Metrics.pick(12, tv: 16), weight: 600, style: .caption1)
                        .foregroundStyle(Palette.soft)
                        .padding(.horizontal, 10)
                        .padding(.vertical, Metrics.pick(5, tv: 7))
                        .glassSurface(shape: Capsule(), weight: .thin)
                }
            }
        }
    }

    @ViewBuilder
    private func seasonPicker(_ d: TitleDetail) -> some View {
        if d.seasons.count > 1 {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 10) {
                    Text("Season")
                        .bodyText(Metrics.pick(14, tv: 20), style: .subheadline)
                        .foregroundStyle(Palette.muted)
                    ForEach(Array(d.seasons.enumerated()), id: \.element.id) { idx, s in
                        let label = s.number.map(String.init) ?? String(idx + 1)
                        Button {
                            Task { await model.selectSeason(s.id, showId: d.id, app: app) }
                        } label: {
                            Text(label)
                                .bodyText(Metrics.pick(15, tv: 20), weight: 600, style: .subheadline)
                                .foregroundStyle(model.seasonId == s.id ? Palette.night : Palette.soft)
                                .frame(minWidth: Metrics.pick(40, tv: 52), minHeight: Metrics.pick(38, tv: 48))
                                .background(model.seasonId == s.id ? Palette.ink : Color.white.opacity(0.08), in: Capsule())
                        }
                        .buttonStyle(FocusRingStyle(radius: 24))
                        .accessibilityLabel("Season \(label)")
                        .accessibilityAddTraits(model.seasonId == s.id ? [.isButton, .isSelected] : [.isButton])
                    }
                }
                .padding(.vertical, 10)
                .padding(.horizontal, 8)
            }
            .scrollClipDisabled()
        }
    }

    /// Seasons the library doesn't have: whole aired seasons that are missing, and seasons not out
    /// yet (the next one of a show still running, too), each with a Request button.
    @ViewBuilder
    private func notInLibrary(_ d: TitleDetail) -> some View {
        if d.kind == .show, let m = model.missing {
            let have = Set(d.seasons.compactMap(\.number))
            let absent = m.seasons.filter { $0.wholeSeasonMissing && !have.contains($0.number) }
            let coming = m.upcomingSeasons.filter { !have.contains($0.number) }
            if !absent.isEmpty || !coming.isEmpty {
                VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
                    Text("Not in your library")
                        .display(Metrics.pick(18, tv: 28))
                        .padding(.top, Metrics.pick(12, tv: 24))
                    ForEach(absent) { s in
                        seasonRequestRow(number: s.number, title: s.name ?? "Season \(s.number)",
                                         detail: "\(s.episodeCount) episode\(s.episodeCount == 1 ? "" : "s") out", requested: m.isRequested(s.number))
                    }
                    ForEach(coming) { s in
                        seasonRequestRow(number: s.number, title: s.name ?? "Season \(s.number)",
                                         detail: upcomingDetail(s), requested: m.isRequested(s.number))
                    }
                }
            }
        }
    }

    private func upcomingDetail(_ s: MissingReport.Upcoming) -> String {
        if let d = s.airDate, !d.isEmpty { return "Starts \(d). Request it and it's fetched when it airs." }
        return s.announced ? "No date yet. Request it and it's fetched when it airs."
            : "Not announced yet. Request it and it's fetched when it airs."
    }

    private func seasonRequestRow(number: Int, title: String, detail: String, requested: Bool) -> some View {
        let done = requested || model.justRequested.contains(number)
        return HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).bodyText(Metrics.pick(15, tv: 22), weight: 600, style: .headline)
                Text(detail).bodyText(Metrics.pick(13, tv: 18), style: .footnote).foregroundStyle(Palette.muted)
            }
            Spacer(minLength: 8)
            #if os(tvOS)
            // One button for every state, never disabled, so the remote's focus stays on it (see requestControl in TmdbTitleView).
            Button {
                if !done && model.requesting == nil { Task { await model.requestSeason(number, app: app) } }
            } label: {
                Text(done ? "Requested" : (model.requesting == number ? "Requesting…" : "Request"))
            }
            .buttonStyle(SecondaryButtonStyle())
            .opacity(done ? 0.6 : 1)
            .accessibilityLabel(done ? "\(title), requested" : "Request \(title)")
            #else
            if done {
                Text("Requested").bodyText(Metrics.pick(13, tv: 18), weight: 600, style: .footnote).foregroundStyle(Palette.soft)
            } else {
                Button {
                    Task { await model.requestSeason(number, app: app) }
                } label: {
                    Text(model.requesting == number ? "Requesting…" : "Request")
                }
                .buttonStyle(SecondaryButtonStyle())
                .disabled(model.requesting != nil)
                .accessibilityLabel("Request \(title)")
            }
            #endif
        }
        .padding(Metrics.pick(14, tv: 22))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(16, tv: 22)), weight: .thin)
    }

    @ViewBuilder
    private func episodeList(_ d: TitleDetail) -> some View {
        if d.kind != .movie {
            VStack(alignment: .leading, spacing: Metrics.pick(4, tv: 10)) {
                if model.episodes.isEmpty && model.loadingEpisodes {
                    Spinner()
                } else {
                    // The library's episodes, with the aired ones it doesn't have in their places
                    // (dimmed, each with Request), as on the web and Android.
                    let season = d.seasons.first { $0.id == model.seasonId }?.number
                    let gaps = model.missing?.seasons.first { $0.number == season && !$0.wholeSeasonMissing }?.missing ?? []
                    LazyVStack(spacing: Metrics.pick(6, tv: 12)) {
                        ForEach(EpisodeSlot.merge(model.episodes, gaps: gaps)) { slot in
                            switch slot {
                            case .have(let ep):
                                EpisodeRow(
                                    episode: ep,
                                    isNext: ep.id == d.next?.id,
                                    loved: model.loved.contains(ep.id),
                                    stars: ((model.ratings[ep.id] ?? 0) + 1) / 2,
                                    watched: model.isEpisodeWatched(ep),
                                    onWatched: { Task { await model.toggleEpisodeWatched(ep, app: app) } },
                                    onLove: { Task { await model.toggleLove(ep.id, app: app) } },
                                    onRate: { stars in Task { await model.rate(ep.id, stars: stars, app: app) } }
                                )
                            case .missing(let gap):
                                if let season, let m = model.missing {
                                    let ref = EpisodeRef(season: season, episode: gap.episode)
                                    MissingEpisodeRow(
                                        season: season, episode: gap,
                                        requested: m.isRequested(season: season, episode: gap.episode) || model.justRequestedEpisodes.contains(ref),
                                        busy: model.requestingEpisode == ref
                                    ) { Task { await model.requestEpisode(season: season, episode: gap.episode, app: app) } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The tagline, in italics, above the story.
    @ViewBuilder
    private func tagline(_ d: TitleDetail, size: CGFloat) -> some View {
        if let t = d.facts?.tagline {
            Text(t).bodyText(size, weight: 500, style: .callout).italic().foregroundStyle(Palette.soft)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    /// Status, networks, studios, languages, countries and IMDb id, when the server sent them.
    @ViewBuilder
    private func aboutFacts(_ d: TitleDetail) -> some View {
        let rows = d.facts?.aboutRows() ?? []
        if !rows.isEmpty {
            VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
                Text("About")
                    .display(Metrics.pick(18, tv: 28))
                    .foregroundStyle(Palette.text)
                    .accessibilityAddTraits(.isHeader)
                    .padding(.top, Metrics.pick(12, tv: 24))
                FactsBlock(rows: rows)
            }
        }
    }

    @ViewBuilder
    private func content(_ d: TitleDetail) -> some View {
        #if os(tvOS)
        HStack(alignment: .top, spacing: 60) {
            VStack(alignment: .leading, spacing: 22) {
                ArtView(art: d.art, title: d.title, shape: .poster, titleSize: 44, pixelWidth: 700)
                    .frame(width: 300, height: 450)
                    .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                tagRow(d).frame(width: 300)
                Text(factsLine(d)).bodyText(18).foregroundStyle(Palette.muted)
                ratingsLine(d, size: 18)
                if let n = d.episodeCount {
                    Text(n == 1 ? "1 episode" : "\(n) episodes")
                        .bodyText(18).foregroundStyle(Palette.muted)
                }
            }
            .frame(width: 300)
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    Text(d.title).display(80, weight: 700).foregroundStyle(Palette.text).lineLimit(2).minimumScaleFactor(0.5)
                        .shadow(color: .black.opacity(0.45), radius: 18, y: 2)
                    tagline(d, size: 24)
                    if d.overview != nil || d.overviewRich != nil {
                        RichDescription(blocks: d.overviewRich, fallback: d.overview, size: 24, lineLimit: 4, maxBlocks: 3)
                            .frame(maxWidth: 900, alignment: .leading)
                            .shadow(color: .black.opacity(0.45), radius: 14, y: 1)
                    }
                    buttons(d).padding(.vertical, 6)
                    seasonPicker(d)
                    episodeList(d)
                    notInLibrary(d)
                    aboutFacts(d)
                }
                .padding(.trailing, Metrics.gutter)
                .padding(.vertical, 20)
                // Room inside the scroll view's edge for a focused button's lift and ring: the
                // view clips there, which cut the left of Play and the season label in half.
                .padding(.leading, 36)
            }
            .padding(.leading, -36)
        }
        .padding(.leading, Metrics.gutter)
        .padding(.top, 40)
        .background {
            // The artwork fills the screen, lightly blurred all over, under a layer as dark as this
            // art needs for the white text and episode rows to read (bright posters washed it out).
            GeometryReader { geo in
                ArtView(art: d.art, title: "", shape: .backdrop, pixelWidth: 1600)
                    .frame(width: geo.size.width, height: geo.size.height)
                    .clipped()
                    .scaleEffect(1.06)
                    .blur(radius: 14)
                    .overlay { ArtScrim(art: d.art) }
            }
            .ignoresSafeArea()
        }
        #else
        if sizeClass == .regular, d.kind != .movie {
            splitContent(d)
        } else {
            stackedContent(d)
        }
        #endif
    }

    #if !os(tvOS)
    /// Regular width (iPad, a foldable's inner display): artwork and details on one side, the episodes
    /// beside them. On the iOS 27.1 SDK the two panes sit around the fold.
    private func splitContent(_ d: TitleDetail) -> some View {
        FoldSplit(axis: .horizontal, primaryFraction: 0.42) {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    ArtView(art: d.art, title: d.title, shape: .poster, titleSize: 22, pixelWidth: 600)
                        .frame(width: 200, height: 300)
                        .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous).strokeBorder(Color.white.opacity(0.18), lineWidth: 1))
                    Text(d.title)
                        .display(36, weight: 700, scaled: true)
                        .foregroundStyle(Palette.ink)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    Text(factsLine(d)).bodyText(14, style: .subheadline).foregroundStyle(Palette.ink2)
                    if let n = d.episodeCount {
                        Text(n == 1 ? "1 episode" : "\(n) episodes")
                            .bodyText(13, style: .footnote).foregroundStyle(Palette.ink2)
                    }
                    ratingsLine(d, size: 13)
                    tagRow(d)
                    buttons(d)
                    tagline(d, size: 15)
                    RichDescription(blocks: d.overviewRich, fallback: d.overview)
                    aboutFacts(d)
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.top, 12)
                .padding(.bottom, 40)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        } secondary: {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    seasonPicker(d)
                    episodeList(d)
                    notInLibrary(d)
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.top, 12)
                .padding(.bottom, 40)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .animation(Motion.spring, value: model.episodes.count)
        }
    }

    private func stackedContent(_ d: TitleDetail) -> some View {
        ZStack(alignment: .top) {
            // Backdrop full-bleed at the top; the details rise over it in a glass sheet.
            GeometryReader { geo in
                ArtView(art: d.art, title: "", shape: .backdrop, pixelWidth: 1200)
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
                            ArtView(art: d.art, title: d.title, shape: .poster, titleSize: 16, pixelWidth: 360)
                                .frame(width: Metrics.pick(110, pad: 160, tv: 110), height: Metrics.pick(165, pad: 240, tv: 165))
                                .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous).strokeBorder(Color.white.opacity(0.18), lineWidth: 1))
                                .padding(.top, -Metrics.pick(70, pad: 110, tv: 70))
                            VStack(alignment: .leading, spacing: 6) {
                                Text(d.title)
                                    .display(Metrics.pick(28, pad: 40, tv: 28), weight: 700, scaled: true)
                                    .foregroundStyle(Palette.ink)
                                    .fixedSize(horizontal: false, vertical: true)
                                    .accessibilityAddTraits(.isHeader)
                                Text(factsLine(d)).bodyText(14, style: .subheadline).foregroundStyle(Palette.ink2)
                                if let n = d.episodeCount {
                                    Text(n == 1 ? "1 episode" : "\(n) episodes")
                                        .bodyText(13, style: .footnote).foregroundStyle(Palette.ink2)
                                }
                            }
                        }
                        ratingsLine(d, size: 13)
                        tagRow(d)
                        buttons(d)
                        tagline(d, size: 15)
                        RichDescription(blocks: d.overviewRich, fallback: d.overview)
                        seasonPicker(d)
                        episodeList(d)
                        notInLibrary(d)
                        aboutFacts(d)
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.top, 20)
                    .padding(.bottom, 60)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .glassSurface(shape: glassSheetShape(), weight: .thick)
                }
            }
            .animation(Motion.spring, value: model.episodes.count)
        }
    }
    #endif
}

/// An episode in a season's list: one the library has, or an aired one it's missing.
enum EpisodeSlot: Identifiable {
    case have(EpisodeCard)
    case missing(MissingReport.MissingEpisode)

    var id: String {
        switch self {
        case .have(let e): return e.id
        case .missing(let m): return "missing-\(m.episode)"
        }
    }

    /// The library's episodes in their order, each missing one placed before the first episode
    /// numbered after it (episodes without a number keep their place).
    static func merge(_ have: [EpisodeCard], gaps: [MissingReport.MissingEpisode]) -> [EpisodeSlot] {
        let numbers = Set(have.compactMap(\.episodeNumber))
        var pending = gaps.filter { !numbers.contains($0.episode) }.sorted { $0.episode < $1.episode }
        var out: [EpisodeSlot] = []
        for e in have {
            if let n = e.episodeNumber {
                while let g = pending.first, g.episode < n {
                    out.append(.missing(g))
                    pending.removeFirst()
                }
            }
            out.append(.have(e))
        }
        out.append(contentsOf: pending.map { .missing($0) })
        return out
    }
}

/// An aired episode the library doesn't have, dimmed, with Request.
struct MissingEpisodeRow: View {
    let season: Int
    let episode: MissingReport.MissingEpisode
    let requested: Bool
    let busy: Bool
    let onRequest: () -> Void

    private var code: String { String(format: "S%02d E%02d", season, episode.episode) }

    var body: some View {
        HStack(spacing: Metrics.pick(12, tv: 24)) {
            AsyncImage(url: episode.still.flatMap(URL.init(string:))) { img in
                img.resizable().aspectRatio(contentMode: .fill)
            } placeholder: {
                Color.white.opacity(0.06)
            }
            .frame(width: Metrics.pick(120, pad: 160, tv: 172), height: Metrics.pick(68, pad: 90, tv: 96))
            .clipShape(RoundedRectangle(cornerRadius: Radius.poster - 4, style: .continuous))
            .opacity(0.45)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(code).bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
                Text(episode.name ?? "Episode \(episode.episode)")
                    .bodyText(Metrics.pick(16, tv: 24), weight: 600, style: .headline)
                    .foregroundStyle(Palette.text.opacity(0.7))
                    .lineLimit(2)
                Text("Not in your library").bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
            }
            Spacer(minLength: 4)
            #if os(tvOS)
            // One button for every state, never disabled, so the remote's focus stays on it.
            Button(requested ? "Requested" : (busy ? "Requesting…" : "Request")) {
                if !requested && !busy { onRequest() }
            }
            .buttonStyle(SecondaryButtonStyle())
            .opacity(requested ? 0.6 : 1)
            .accessibilityLabel(requested ? "\(code), \(episode.name ?? ""), requested" : "Request \(code), \(episode.name ?? "")")
            #else
            if requested {
                Text("Requested").bodyText(Metrics.pick(12, tv: 16), weight: 600, style: .caption1).foregroundStyle(Palette.muted)
            } else {
                Button(busy ? "Requesting…" : "Request", action: onRequest)
                    .buttonStyle(SecondaryButtonStyle())
                    .disabled(busy)
                    .accessibilityLabel("Request \(code), \(episode.name ?? "")")
            }
            #endif
        }
        .padding(Metrics.pick(6, tv: 14))
        .background(Color.white.opacity(0.04), in: RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous))
        .accessibilityElement(children: .contain)
    }
}

struct EpisodeRow: View {
    @Environment(AppModel.self) private var app
    let episode: EpisodeCard
    let isNext: Bool
    var loved = false
    /// The profile's 1-5 stars; 0 = not rated.
    var stars = 0
    /// Whether this profile has watched it (the page's own change shows at once), and the tap that flips it.
    var watched = false
    var onWatched: (() -> Void)?
    var onLove: (() -> Void)?
    var onRate: ((Int?) -> Void)?

    /// "S01 E04 · 52m · ★ 8.4" (TMDB's score).
    private var codeLine: String {
        var line = Format.episodeLine(code: episode.code, durationMs: episode.durationMs)
        if let r = episode.rating { line += String(format: " \u{00B7} \u{2605} %.1f", r) }
        return line
    }

    @ViewBuilder
    private var marks: some View {
        if loved || stars > 0 {
            HStack(spacing: 4) {
                if loved { Image(systemName: "heart.fill") }
                if stars > 0 { Text(String(repeating: "\u{2605}", count: stars)) }
            }
            .bodyText(Metrics.pick(11, tv: 16), weight: 600, style: .caption1)
            .foregroundStyle(app.accentColor)
            .accessibilityHidden(true)
        }
    }

    @ViewBuilder
    private var rateMenu: some View {
        Button { onWatched?() } label: {
            Label(watched ? "Mark as unwatched" : "Mark as watched", systemImage: watched ? "eye.slash" : "checkmark.circle")
        }
        Button { onLove?() } label: {
            Label(loved ? "Remove the heart" : "Love this episode", systemImage: loved ? "heart.slash" : "heart")
        }
        Menu {
            ForEach([5, 4, 3, 2, 1], id: \.self) { n in
                let text = String(repeating: "\u{2605}", count: n) + String(repeating: "\u{2606}", count: 5 - n)
                Button { onRate?(n) } label: {
                    if stars == n { Label(text, systemImage: "checkmark") } else { Text(text) }
                }
            }
            if stars > 0 {
                Button(role: .destructive) { onRate?(nil) } label: { Label("Clear rating", systemImage: "xmark") }
            }
        } label: {
            Label(stars > 0 ? "Your rating: \(stars) of 5" : "Rate this episode", systemImage: "star")
        }
    }

    private var state: (text: String, accent: Bool) {
        if watched { return ("Watched", false) }
        if let left = Format.left(positionMs: episode.positionMs, durationMs: episode.durationMs) { return (left, false) }
        if !episode.playable { return ("Unavailable", false) }
        return (episode.ready ? "Ready" : "", true)
    }

    var body: some View {
        Button { app.play(episode.id) } label: {
            HStack(spacing: Metrics.pick(12, tv: 24)) {
                ArtView(art: episode.art, title: "", shape: .landscape, pixelWidth: 420)
                    .frame(width: Metrics.pick(120, pad: 160, tv: 172), height: Metrics.pick(68, pad: 90, tv: 96))
                    .overlay(alignment: .bottom) {
                        if let p = episode.progress, p > 0 { ProgressBar(value: p) }
                        else if watched { ProgressBar(value: 1) }
                    }
                    .clipShape(RoundedRectangle(cornerRadius: Radius.poster - 4, style: .continuous))
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 8) {
                        Text(codeLine)
                            .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                            .foregroundStyle(Palette.muted)
                        marks
                    }
                    Text(episode.title)
                        .bodyText(Metrics.pick(16, tv: 24), weight: 600, style: .headline)
                        .foregroundStyle(Palette.text)
                        .lineLimit(2)
                    if let o = episode.overview, !o.isEmpty {
                        Text(o)
                            .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                            .foregroundStyle(Palette.muted)
                            .lineLimit(Metrics.isTV ? 1 : 2)
                    }
                    if let c = episode.credits, !c.line.isEmpty, Metrics.isTV || Metrics.isPad {
                        Text(c.line)
                            .bodyText(Metrics.pick(11, tv: 16), style: .caption2)
                            .foregroundStyle(Palette.ink3)
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: 4)
                if !state.text.isEmpty {
                    Text(state.text)
                        .bodyText(Metrics.pick(12, tv: 16), weight: 600, style: .caption1)
                        .foregroundStyle(state.accent ? app.accentColor : Palette.muted)
                }
                #if os(iOS)
                // Room for the heart and download buttons drawn over the row's trailing edge.
                Color.clear.frame(width: (onLove != nil ? 72 : 36) + (onWatched != nil ? 36 : 0), height: 1)
                #endif
            }
            .padding(Metrics.pick(6, tv: 14))
            // Every episode sits in the same box (as on Android); the one up next a little brighter.
            .background(Color.white.opacity(isNext ? 0.12 : 0.07), in: RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous))
        }
        .buttonStyle(FocusRingStyle(radius: Radius.landscape))
        .disabled(!episode.playable)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(episode.code), \(episode.title). \(state.text)" + (loved ? ". Loved" : "") + (stars > 0 ? ". You rated it \(stars) of 5" : ""))
        .accessibilityHint("Plays this episode")
        // Love and rate: a long press on the phone, iPad and Apple TV remote.
        .contextMenu { if onLove != nil || onWatched != nil { rateMenu } }
        #if os(iOS)
        .overlay(alignment: .trailing) {
            HStack(spacing: 0) {
                if onWatched != nil {
                    Button { onWatched?() } label: {
                        Image(systemName: watched ? "checkmark.circle.fill" : "checkmark.circle")
                            .font(.system(size: 17, weight: .semibold))
                            .foregroundStyle(watched ? app.accentColor : Palette.muted)
                            .frame(width: 36, height: 44)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(watched ? "Watched \(episode.code). Mark as unwatched" : "Mark \(episode.code) as watched")
                }
                if onLove != nil {
                    Button { onLove?() } label: {
                        Image(systemName: loved ? "heart.fill" : "heart")
                            .font(.system(size: 15, weight: .semibold))
                            .foregroundStyle(loved ? app.accentColor : Palette.muted)
                            .frame(width: 36, height: 44)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(loved ? "Loved \(episode.code). Remove the heart" : "Love \(episode.code)")
                }
                if episode.playable {
                    DownloadButton(titleId: episode.id, durationMs: episode.durationMs, compact: true)
                }
            }
            .padding(.trailing, 4)
        }
        #endif
    }
}

/// A part of a title that "Wrong language" can mark.
struct WrongLanguageTarget: Identifiable {
    let id: String
    let label: String
}
