import SwiftUI
import TachyonKit

/// Books on the Requests screen: Open Library search, audiobook or e-book requests, your book
/// requests and, for people who manage requests, the ones waiting for approval.
struct BookRequestsSection: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    let query: String
    /// Search's Audiobooks or E-books chip: that form only, and just the books to request (no
    /// form chips, no request lists).
    var only: String? = nil

    @State private var chosen = "audiobook"
    private var kind: String { only ?? chosen }
    @State private var result: BookSearchResult?
    @State private var searching = false
    @State private var searchError: String?
    @State private var mine: [BookRequest] = []
    @State private var waiting: [BookRequest] = []
    @State private var canManage = false
    @State private var loaded = false
    @State private var asked: [String: String] = [:]
    @State private var pending: String?
    @State private var actionError: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 22)) {
            if only == nil {
                HStack(spacing: 8) {
                    Button { chosen = "audiobook" } label: { Chip(label: "Audiobooks", selected: kind == "audiobook") }
                        .buttonStyle(FocusRingStyle(radius: 30))
                    Button { chosen = "ebook" } label: { Chip(label: "E-books", selected: kind == "ebook") }
                        .buttonStyle(FocusRingStyle(radius: 30))
                }
            } else if let result, !result.books.isEmpty {
                SectionTitle("Not on the server")
            }
            if let actionError { ErrorBanner(message: actionError) }
            if let searchError {
                ErrorBanner(message: searchError)
            } else if let result {
                if only == nil, query.count > 1, result.books.isEmpty, !searching {
                    Text("No matches.").bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                }
                ForEach(result.books) { bookRow($0) }
            }
            if only == nil {
                if !waiting.isEmpty {
                    SectionTitle("Books waiting for approval").padding(.top, 8)
                    ForEach(waiting) { requestRow($0, manage: true) }
                }
                SectionTitle("Your book requests").padding(.top, 8)
                if loaded, mine.isEmpty {
                    Text("No books requested yet. Audiobooks come as M4B when there is one, e-books as EPUB.")
                        .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                }
                ForEach(mine) { requestRow($0, manage: canManage) }
            }
        }
        .task { await loadMine() }
        .task(id: kind + "|" + query) { await search() }
        // While something is downloading, look again so its bar moves.
        .task(id: mine.contains { RequestProgressLogic.isMoving($0.progress) }) {
            while mine.contains(where: { RequestProgressLogic.isMoving($0.progress) }), !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
                if Task.isCancelled { return }
                await loadMine()
            }
        }
    }

    private func cover(_ url: String?, width: CGFloat) -> some View {
        ZStack {
            Palette.surface2
            if let s = url, let u = URL(string: s) { BookCover(url: u) }
        }
        .frame(width: width, height: width * 1.5)
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .accessibilityHidden(true)
    }

    private func bookRow(_ b: BookHit) -> some View {
        let state = asked["\(kind)-\(b.work)"] ?? b.requested
        return HStack(alignment: .top, spacing: Metrics.pick(12, tv: 24)) {
            cover(b.cover, width: Metrics.pick(64, tv: 120))
            VStack(alignment: .leading, spacing: 4) {
                Text(b.title).bodyText(Metrics.pick(16, tv: 26), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(2)
                Text(b.meta).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft)
                if b.inLibrary {
                    Text("In your library").bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(accent)
                } else if let state {
                    Text(MusicLogic.statusLabel(state)).bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote).foregroundStyle(accent)
                } else {
                    Button { Task { await request(b) } } label: {
                        Text(pending == "\(kind)-\(b.work)" ? "Requesting\u{2026}" : "Request \(BookLogic.kindLabel(kind).lowercased())")
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(pending != nil)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(Metrics.pick(12, tv: 20))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 20), style: .continuous), weight: .thick)
        .accessibilityElement(children: .contain)
    }

    private func requestRow(_ r: BookRequest, manage: Bool) -> some View {
        HStack(spacing: Metrics.pick(12, tv: 20)) {
            cover(r.cover, width: Metrics.pick(40, tv: 72))
            VStack(alignment: .leading, spacing: 2) {
                Text(r.title).bodyText(Metrics.pick(15, tv: 24), weight: 600, style: .headline).foregroundStyle(Palette.text).lineLimit(1)
                Text([BookLogic.kindLabel(r.kind), r.author, r.year.map(String.init), manage ? r.userName : nil].compactMap { $0 }.joined(separator: " \u{00B7} "))
                    .bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
                Text(MusicLogic.statusLabel(r.status))
                    .bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .caption1).foregroundStyle(accent)
                RequestProgressView(progress: r.progress)
                if let d = r.detail, (r.progress?.percent ?? 0) == 0 {
                    Text(d).bodyText(Metrics.pick(11, tv: 16), style: .caption2).foregroundStyle(Palette.muted).lineLimit(2)
                }
            }
            Spacer(minLength: 8)
            if manage, r.status == "pending" {
                Button { Task { await act(r, "approve") } } label: { Text("Approve") }.buttonStyle(PrimaryButtonStyle())
                Button { Task { await act(r, "decline") } } label: { Text("Decline") }.buttonStyle(SecondaryButtonStyle())
            }
            if r.status != "available" {
                Button { Task { await act(r, "remove") } } label: { Text("Remove") }
                    .buttonStyle(SecondaryButtonStyle())
                    .accessibilityLabel("Remove request for \(r.title)")
            }
        }
        .padding(Metrics.pick(10, tv: 16))
        .glassSurface(shape: RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 20), style: .continuous), weight: .thick)
    }

    private func search() async {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard q.count > 1, let client = app.client else {
            result = nil
            searchError = nil
            searching = false
            return
        }
        try? await Task.sleep(nanoseconds: 350_000_000)
        if Task.isCancelled { return }
        searching = true
        do {
            let r = try await client.bookSearch(q, kind: kind)
            if Task.isCancelled { return }
            result = r
            searchError = nil
        } catch {
            if Task.isCancelled { return }
            searchError = error.localizedDescription
        }
        searching = false
    }

    private func loadMine() async {
        guard let client = app.client else { return }
        if let l = try? await client.bookRequests() {
            mine = l.requests
            canManage = l.canManage
            if l.canManage, let all = try? await client.bookRequests(all: true) {
                waiting = all.requests.filter { $0.status == "pending" }
            } else {
                waiting = []
            }
        }
        loaded = true
    }

    private func request(_ b: BookHit) async {
        guard let client = app.client, pending == nil else { return }
        let key = "\(kind)-\(b.work)"
        pending = key
        actionError = nil
        do {
            asked[key] = try await client.requestBook(kind: kind, work: b.work).status
            await loadMine()
        } catch {
            actionError = error.localizedDescription
        }
        pending = nil
    }

    private func act(_ r: BookRequest, _ action: String) async {
        guard let client = app.client else { return }
        do {
            try await client.bookRequestAction(id: r.id, action: action)
        } catch {
            actionError = error.localizedDescription
        }
        await loadMine()
    }
}

/// A cover from Open Library, through the shared image cache.
private struct BookCover: View {
    let url: URL
    @State private var loaded = false

    var body: some View {
        CachedImage(url: url, loaded: $loaded)
    }
}
