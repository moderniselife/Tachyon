import Foundation

/// The small label on a search result: Play (the library has it), Request, or Requested.
public enum SearchPill: String, Sendable, Equatable {
    case play, request, requested

    public var label: String {
        switch self {
        case .play: return "Play"
        case .request: return "Request"
        case .requested: return "Requested"
        }
    }

    /// A requestable title reads "Requested" once someone has asked for it (Seerr or Tachyon's own status).
    public static func forRequest(status: String?) -> SearchPill {
        switch status {
        case "pending", "processing", "approved", "searching", "sent": return .requested
        default: return .request
        }
    }
}

/// Search results from the library and from "can be requested", in one list ordered by how well
/// each name matches the typed text.
public enum SearchMix {
    /// Lowercase, no accents, no punctuation, single spaces.
    public static func fold(_ s: String) -> String {
        let plain = s.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil)
            .replacingOccurrences(of: "&", with: " and ")
        let parts = plain.lowercased().split { !($0.isLetter || $0.isNumber) }
        return parts.joined(separator: " ")
    }

    /// 0 exact title, 1 starts with the text, 2 contains it, 3 anything else.
    public static func score(query: String, title: String) -> Int {
        let q = fold(query)
        let t = fold(title)
        if q.isEmpty { return 3 }
        if t == q { return 0 }
        if t.hasPrefix(q) { return 1 }
        if t.contains(q) { return 2 }
        return 3
    }

    /// Best match first; equal scores keep the order they came in (so list library items first).
    public static func rank<T>(_ items: [T], query: String, name: (T) -> String) -> [T] {
        items.enumerated()
            .map { (i: $0.offset, s: score(query: query, title: name($0.element)), item: $0.element) }
            .sorted { $0.s != $1.s ? $0.s < $1.s : $0.i < $1.i }
            .map { $0.item }
    }

    /// One result: something the library has, or something that can only be requested.
    public enum Entry<L, R> {
        case library(L)
        case request(R)
    }

    /// Library items and requestable ones in one list, best match first, library first on a tie.
    public static func mix<L, R>(library: [L], requestable: [R], query: String, libraryName: (L) -> String, requestName: (R) -> String) -> [Entry<L, R>] {
        let all = library.map(Entry<L, R>.library) + requestable.map(Entry<L, R>.request)
        return rank(all, query: query) { e in
            switch e {
            case .library(let l): return libraryName(l)
            case .request(let r): return requestName(r)
            }
        }
    }

    /// Films and shows. A hit with a titleId is already in the library (the library search shows it).
    public static func titles(library: [TitleCard], requestable: [RequestHit], query: String) -> [Entry<TitleCard, RequestHit>] {
        mix(library: library, requestable: requestable.filter { $0.titleId == nil }, query: query, libraryName: { $0.title }, requestName: { $0.title })
    }

    public static func artists(library: [ArtistCard], requestable: [MusicArtist], query: String) -> [Entry<ArtistCard, MusicArtist>] {
        let have = Set(library.map { fold($0.name) })
        return mix(library: library, requestable: requestable.filter { !have.contains(fold($0.name)) }, query: query, libraryName: { $0.name }, requestName: { $0.name })
    }

    public static func albums(library: [AlbumCard], requestable: [MusicAlbum], query: String) -> [Entry<AlbumCard, MusicAlbum>] {
        let have = Set(library.map { fold("\($0.title) \($0.artist)") })
        return mix(library: library, requestable: requestable.filter { !$0.inLibrary && !have.contains(fold("\($0.title) \($0.artist)")) }, query: query, libraryName: { $0.title }, requestName: { $0.title })
    }

    public static func books(library: [BookCard], requestable: [BookHit], query: String) -> [Entry<BookCard, BookHit>] {
        let have = Set(library.map { fold("\($0.title) \($0.author ?? "")") })
        return mix(library: library, requestable: requestable.filter { !$0.inLibrary && !have.contains(fold("\($0.title) \($0.author ?? "")")) }, query: query, libraryName: { $0.title }, requestName: { $0.title })
    }
}

/// What the chips on a search result do.
public enum SearchChips {
    /// Films request in one tap. A show asks which seasons and an artist which albums, so those chips
    /// open the request page.
    public static func requestsInOneTap(mediaType: String) -> Bool { mediaType == "movie" }

    /// A film plays itself; a show plays its next (or resumed) episode, like the page's Play button,
    /// or its own id when the server has no next episode.
    public static func playTargetId(isShow: Bool, id: String, nextId: String?) -> String { isShow ? (nextId ?? id) : id }
}
