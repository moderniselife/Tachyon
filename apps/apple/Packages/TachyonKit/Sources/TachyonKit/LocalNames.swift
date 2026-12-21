import Foundation

// Local media (no server): what a file's path says it is. Same rules, and the same test cases, as
// apps/android/.../local/LocalNames.kt, so every app files a drive the same way.

public enum LocalKind {
    public static let movie = "movie"
    public static let episode = "episode"
    public static let track = "track"
    /// A video whose name says nothing (home videos, clips).
    public static let video = "video"
}

public struct ParsedName: Equatable, Sendable {
    public var kind: String
    public var title: String
    public var year: Int?
    public var show: String?
    public var season: Int?
    public var episode: Int?
    public var artist: String?
    public var album: String?
    public var track: Int?
    public var disc: Int?

    public init(kind: String, title: String, year: Int? = nil, show: String? = nil, season: Int? = nil, episode: Int? = nil,
                artist: String? = nil, album: String? = nil, track: Int? = nil, disc: Int? = nil) {
        self.kind = kind; self.title = title; self.year = year; self.show = show; self.season = season
        self.episode = episode; self.artist = artist; self.album = album; self.track = track; self.disc = disc
    }
}

/// Works out title, season, episode, album and so on from where a file is and what it is called.
/// Conservative: when the name doesn't say, it says less rather than something wrong.
public enum LocalNames {
    public static let videoExt: Set<String> = ["mkv", "mp4", "m4v", "mov", "avi", "webm", "ts", "m2ts", "mts", "wmv", "mpg", "mpeg", "flv", "3gp", "ogv"]
    public static let audioExt: Set<String> = ["mp3", "flac", "m4a", "aac", "ogg", "oga", "opus", "wav", "wma", "aiff", "aif", "alac", "ape"]
    public static let imageExt: Set<String> = ["jpg", "jpeg", "png", "webp"]
    public static let subtitleExt: Set<String> = ["srt", "vtt", "ass", "ssa", "sub"]
    /// Poster file names, best first (without the extension).
    public static let posterNames = ["poster", "folder", "cover", "front", "movie", "albumart", "thumb"]

    public static func fileExtension(_ name: String) -> String {
        guard let dot = name.lastIndex(of: ".") else { return "" }
        return String(name[name.index(after: dot)...]).lowercased()
    }
    public static func isVideo(_ name: String) -> Bool { videoExt.contains(fileExtension(name)) }
    public static func isAudio(_ name: String) -> Bool { audioExt.contains(fileExtension(name)) }

    private static func rx(_ pattern: String, _ options: NSRegularExpression.Options = []) -> NSRegularExpression {
        try! NSRegularExpression(pattern: pattern, options: options)
    }
    private static let junk = rx("^(480p|576p|720p|1080p|1080i|2160p|4k|uhd|hdr|hdr10|dv|x264|x265|h264|h265|hevc|avc|xvid|divx|bluray|blu-ray|bdrip|brrip|webrip|web-dl|webdl|web|hdtv|dvdrip|dvd|remux|proper|repack|extended|unrated|aac|ac3|eac3|dts|ddp5|truehd|atmos|10bit|multi|internal)$", .caseInsensitive)
    private static let year = rx("^[(\\[]?((?:19|20)\\d\\d)[)\\]]?$")
    private static let sxe = rx("\\bS(\\d{1,2})[ ._-]?E(\\d{1,3})(?:[ ._-]?E\\d{1,3})*\\b", .caseInsensitive)
    private static let nxm = rx("\\b(\\d{1,2})x(\\d{2,3})\\b", .caseInsensitive)
    private static let seasonDir = rx("^(?:(?:season|series|staffel|saison|temporada)[ ._-]*(\\d{1,2})|S(\\d{1,2}))$", .caseInsensitive)
    private static let discDir = rx("^(?:disc|cd|disk)[ ._-]*(\\d+)$", .caseInsensitive)
    private static let trackPrefix = rx("^(?:(\\d{1,2})[-.](\\d{1,3})|(\\d{1,3}))(?:\\s*[-.)]\\s*|\\s+)(.+)$")
    private static let episodePrefix = rx("^(?:(?:episode|ep|e)[ ._-]*)?(\\d{1,3})(?:\\s*[-.)]\\s*|\\s+)(.+)$|^(?:episode|ep|e)[ ._-]*(\\d{1,3})$", .caseInsensitive)
    private static let titleYear = rx("^(.*?)\\s*[(\\[]((?:19|20)\\d\\d)[)\\]]\\s*$")

    private static func match(_ r: NSRegularExpression, _ s: String, full: Bool = false) -> [String]? {
        let ns = s as NSString
        let range = NSRange(location: 0, length: ns.length)
        guard let m = r.firstMatch(in: s, range: range) else { return nil }
        if full && m.range != range { return nil }
        return (0..<m.numberOfRanges).map { i in
            m.range(at: i).location == NSNotFound ? "" : ns.substring(with: m.range(at: i))
        }
    }
    private static func matchRange(_ r: NSRegularExpression, _ s: String) -> (groups: [String], range: NSRange)? {
        let ns = s as NSString
        guard let m = r.firstMatch(in: s, range: NSRange(location: 0, length: ns.length)) else { return nil }
        return ((0..<m.numberOfRanges).map { ns.substring(with: m.range(at: $0)) }, m.range)
    }

    /// Dots and underscores to spaces (not the dot in "Mr. Robot"), then tidy the spaces.
    public static func clean(_ raw: String) -> String {
        var s = raw.replacingOccurrences(of: "_", with: " ")
        s = rx("(?<=\\S)\\.(?=\\S)").stringByReplacingMatches(in: s, range: NSRange(location: 0, length: (s as NSString).length), withTemplate: " ")
        s = rx("\\s+").stringByReplacingMatches(in: s, range: NSRange(location: 0, length: (s as NSString).length), withTemplate: " ")
        return s.trimmingCharacters(in: CharacterSet(charactersIn: " -."))
    }

    private static func isJunk(_ w: String) -> Bool {
        match(junk, w, full: true) != nil || match(junk, w.components(separatedBy: "-").first ?? w, full: true) != nil
    }

    /// The title part of a name: cut at the first release word, the last year before it ends the title.
    private static func titleOf(_ raw: String) -> (String, Int?) {
        let words = clean(raw).split(separator: " ").map(String.init)
        var end = words.count
        for (i, w) in words.enumerated() where i > 0 && isJunk(w) { end = i; break }
        var yearAt = -1
        if end > 1 { for i in 1..<end where match(year, words[i], full: true) != nil { yearAt = i } }
        if yearAt < 0 { return (clean(words.prefix(end).joined(separator: " ")), nil) }
        let y = Int(match(year, words[yearAt])![1])
        return (clean(words.prefix(yearAt).joined(separator: " ")), y)
    }

    private static func seasonOfDir(_ name: String) -> Int? {
        let t = clean(name)
        if t.lowercased() == "specials" { return 0 }
        guard let g = match(seasonDir, t, full: true) else { return nil }
        return Int(g[1].isEmpty ? g[2] : g[1])
    }

    private static func stripYear(_ s: String) -> (String, Int?) {
        let t = s.trimmingCharacters(in: .whitespaces)
        if let g = match(titleYear, t, full: true) { return (clean(g[1]), Int(g[2])) }
        return (t, nil)
    }

    /// `dirs` are the folders from the library root down to the file; `fileName` includes the extension.
    public static func parse(dirs: [String], fileName: String) -> ParsedName {
        let base = fileName.contains(".") ? String(fileName[..<fileName.lastIndex(of: ".")!]) : fileName
        return isAudio(fileName) ? parseTrack(dirs, base) : parseVideo(dirs, base)
    }

    private static func parseTrack(_ dirs: [String], _ base: String) -> ParsedName {
        var title = clean(base)
        var track: Int?
        var disc: Int?
        if let g = match(trackPrefix, title, full: true) {
            if !g[1].isEmpty { disc = Int(g[1]); track = Int(g[2]) } else { track = Int(g[3]) }
            title = clean(g[4])
        }
        var albumDir = dirs.last
        var artistDir = dirs.count >= 2 ? dirs[dirs.count - 2] : nil
        if let a = albumDir, let g = match(discDir, clean(a), full: true) {
            if disc == nil { disc = Int(g[1]) }
            albumDir = artistDir
            artistDir = dirs.count >= 3 ? dirs[dirs.count - 3] : nil
        }
        let split = albumDir.map { stripYear(clean($0)) }
        let album = split?.0.isEmpty == false ? split?.0 : nil
        var artist = artistDir.map(clean).flatMap { $0.isEmpty ? nil : $0 }
        if track == nil, artist == nil, let r = title.range(of: " - ") {
            let a = title[..<r.lowerBound].trimmingCharacters(in: .whitespaces)
            artist = a.isEmpty ? nil : a
            title = title[r.upperBound...].trimmingCharacters(in: .whitespaces)
        }
        return ParsedName(kind: LocalKind.track, title: title.isEmpty ? clean(base) : title, year: split?.1, artist: artist, album: album, track: track, disc: disc)
    }

    private static func parseVideo(_ dirs: [String], _ base: String) -> ParsedName {
        let name = clean(base)
        let seasonFromDir = dirs.last.flatMap(seasonOfDir)
        let showDir: String? = seasonFromDir != nil ? (dirs.count >= 2 ? dirs[dirs.count - 2] : nil) : dirs.last

        if let hit = matchRange(sxe, name) ?? matchRange(nxm, name), let season = Int(hit.groups[1]), let episode = Int(hit.groups[2]) {
            let ns = name as NSString
            let before = titleOf(ns.substring(to: hit.range.location)).0
            let after = titleOf(ns.substring(from: hit.range.location + hit.range.length)).0
            var show = before
            if show.isEmpty, let d = showDir { show = titleOf(d).0 }
            return ParsedName(kind: LocalKind.episode, title: after.isEmpty ? "Episode \(episode)" : after, show: show.isEmpty ? nil : show, season: season, episode: episode)
        }
        if let season = seasonFromDir {
            if let e = match(episodePrefix, name, full: true), let ep = Int(e[1].isEmpty ? e[3] : e[1]) {
                let show = showDir.map { titleOf($0).0 }.flatMap { $0.isEmpty ? nil : $0 }
                let t = titleOf(e[2]).0
                return ParsedName(kind: LocalKind.episode, title: t.isEmpty ? "Episode \(ep)" : t, show: show, season: season, episode: ep)
            }
        }
        let (t, y) = titleOf(name)
        let dirYear = dirs.last.flatMap { stripYear(clean($0)).1 }
        if let y { return ParsedName(kind: LocalKind.movie, title: t, year: y) }
        if let dirYear {
            let folderTitle = stripYear(clean(dirs.last!)).0
            return ParsedName(kind: LocalKind.movie, title: folderTitle.isEmpty ? t : folderTitle, year: dirYear)
        }
        return ParsedName(kind: LocalKind.video, title: t.isEmpty ? name : t)
    }
}
