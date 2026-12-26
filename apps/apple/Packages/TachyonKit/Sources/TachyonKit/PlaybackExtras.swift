import Foundation

// MARK: - Markers and skip buttons

/// Millisecond positions; each field is left out by the server when unknown.
public struct Markers: Decodable, Hashable, Sendable {
    public let introStartMs: Int?
    public let introEndMs: Int?
    public let creditsStartMs: Int?

    public init(introStartMs: Int? = nil, introEndMs: Int? = nil, creditsStartMs: Int? = nil) {
        self.introStartMs = introStartMs
        self.introEndMs = introEndMs
        self.creditsStartMs = creditsStartMs
    }
}

/// The contextual button shown while playing.
public enum SkipAction: Equatable, Sendable {
    case skipIntro(toMs: Int)
    case skipCredits(toMs: Int?)
    case nextEpisode

    public var label: String {
        switch self {
        case .skipIntro: return "Skip Intro"
        case .skipCredits: return "Skip Credits"
        case .nextEpisode: return "Next Episode"
        }
    }

    public var symbol: String {
        switch self {
        case .skipIntro, .skipCredits: return "forward.fill"
        case .nextEpisode: return "forward.end.fill"
        }
    }
}

public enum SkipLogic {
    /// The earliest a credits roll can plausibly start (docs/api.md, "Markers"): 40 minutes or
    /// longer, the last quarter and at most 15 minutes from the end; shorter, the last fifth and
    /// at most 5 minutes from the end.
    public static func earliestCreditsMs(durationMs: Int) -> Int {
        durationMs >= 40 * 60_000
            ? max(durationMs * 3 / 4, durationMs - 15 * 60_000)
            : max(durationMs * 4 / 5, durationMs - 5 * 60_000)
    }

    /// A credits marker the length allows; an unknown length can't be checked and passes.
    public static func creditsPlausible(_ creditsMs: Int, durationMs: Int?) -> Bool {
        guard let d = durationMs, d > 0 else { return true }
        return creditsMs >= earliestCreditsMs(durationMs: d) && creditsMs < d
    }

    /// Without a credits marker, "Next Episode" appears this long before the end.
    public static let nextWindowMs = 30_000

    /// Which button, if any, belongs at `positionMs`.
    public static func action(markers: Markers?, positionMs: Int, durationMs: Int?, hasNext: Bool) -> SkipAction? {
        if let m = markers {
            if let end = m.introEndMs {
                let start = m.introStartMs ?? 0
                if positionMs >= start, positionMs < end - 1_000 {
                    return .skipIntro(toMs: end)
                }
            }
            if let credits = m.creditsStartMs, creditsPlausible(credits, durationMs: durationMs), positionMs >= credits {
                return hasNext ? .nextEpisode : .skipCredits(toMs: durationMs)
            }
        }
        if hasNext, let d = durationMs, d > 0, d - positionMs <= nextWindowMs, positionMs > 0 {
            return .nextEpisode
        }
        return nil
    }
}

// MARK: - Trickplay

public struct TrickplayTile: Equatable, Sendable {
    public let sheet: Int
    public let column: Int
    public let row: Int

    public init(sheet: Int, column: Int, row: Int) {
        self.sheet = sheet
        self.column = column
        self.row = row
    }
}

public struct TrickplayManifest: Decodable, Hashable, Sendable {
    public let intervalMs: Int
    public let tileWidth: Int
    public let tileHeight: Int
    public let columns: Int
    public let rows: Int
    public let thumbCount: Int
    public let sheetCount: Int
    /// ".../titles/{id}/trickplay/{n}.jpg": replace `{n}`; add `?token=`.
    public let sheetUrl: String

    public var tilesPerSheet: Int { max(1, columns * rows) }

    /// Thumbnail i is in sheet floor(i / (columns*rows)) at tile i % (columns*rows), row by row.
    public func locate(positionMs: Int) -> TrickplayTile? {
        guard intervalMs > 0, thumbCount > 0, columns > 0 else { return nil }
        let index = min(max(0, positionMs) / intervalMs, thumbCount - 1)
        let within = index % tilesPerSheet
        return TrickplayTile(sheet: index / tilesPerSheet, column: within % columns, row: within / columns)
    }

    public func sheetPath(_ n: Int) -> String {
        sheetUrl.replacingOccurrences(of: "{n}", with: String(n))
    }
}

// MARK: - WebVTT (external subtitles for the custom iOS player)

public struct VTTCue: Equatable, Sendable {
    public let startMs: Int
    public let endMs: Int
    public let text: String

    public init(startMs: Int, endMs: Int, text: String) {
        self.startMs = startMs
        self.endMs = endMs
        self.text = text
    }
}

public enum WebVTT {
    public static func parse(_ source: String) -> [VTTCue] {
        let text = source.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        var cues: [VTTCue] = []
        for block in text.components(separatedBy: "\n\n") {
            let lines = block.components(separatedBy: "\n").filter { !$0.isEmpty }
            guard let timingIdx = lines.firstIndex(where: { $0.contains("-->") }) else { continue }
            let first = lines[0]
            if first.hasPrefix("WEBVTT") || first.hasPrefix("NOTE") || first.hasPrefix("STYLE") || first.hasPrefix("REGION") { continue }
            let parts = lines[timingIdx].components(separatedBy: "-->")
            guard parts.count == 2,
                  let start = parseTime(parts[0]),
                  let end = parseTime(parts[1].trimmingCharacters(in: .whitespaces).components(separatedBy: " ").first ?? "")
            else { continue }
            let body = lines[(timingIdx + 1)...].joined(separator: "\n")
            let clean = stripTags(body)
            if clean.isEmpty { continue }
            cues.append(VTTCue(startMs: start, endMs: end, text: clean))
        }
        return cues.sorted { $0.startMs < $1.startMs }
    }

    /// "00:01:02.500", "01:02.500" or "1:02,500" to milliseconds.
    public static func parseTime(_ raw: String) -> Int? {
        let s = raw.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: ",", with: ".")
        let comps = s.components(separatedBy: ":")
        guard (2...3).contains(comps.count) else { return nil }
        let secParts = comps[comps.count - 1].components(separatedBy: ".")
        guard let sec = Int(secParts[0]), let min = Int(comps[comps.count - 2]) else { return nil }
        let hours = comps.count == 3 ? Int(comps[0]) : 0
        guard let hours else { return nil }
        var ms = 0
        if secParts.count == 2 {
            let frac = String(secParts[1].prefix(3))
            guard let f = Int(frac) else { return nil }
            ms = f * Int(pow(10, Double(3 - frac.count)))
        }
        return ((hours * 60 + min) * 60 + sec) * 1000 + ms
    }

    static func stripTags(_ s: String) -> String {
        var out = ""
        var inTag = false
        for ch in s {
            if ch == "<" { inTag = true; continue }
            if ch == ">" { inTag = false; continue }
            if !inTag { out.append(ch) }
        }
        return out
            .replacingOccurrences(of: "&amp;", with: "&")
            .replacingOccurrences(of: "&lt;", with: "<")
            .replacingOccurrences(of: "&gt;", with: ">")
            .replacingOccurrences(of: "&nbsp;", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The cue showing at `ms`, if any (cues are sorted by start).
    public static func cue(at ms: Int, in cues: [VTTCue]) -> VTTCue? {
        var lo = 0
        var hi = cues.count - 1
        var candidate = -1
        while lo <= hi {
            let mid = (lo + hi) / 2
            if cues[mid].startMs <= ms { candidate = mid; lo = mid + 1 } else { hi = mid - 1 }
        }
        // Overlapping cues: look back a few for one that still covers ms.
        var i = candidate
        var steps = 0
        while i >= 0, steps < 4 {
            if ms < cues[i].endMs { return cues[i] }
            i -= 1
            steps += 1
        }
        return nil
    }
}
