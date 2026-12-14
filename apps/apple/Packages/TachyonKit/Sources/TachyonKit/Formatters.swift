import Foundation

public enum Format {
    /// "7 Dec" from "2026-12-07" (a chart's week); the input itself if it isn't a date.
    public static func shortDate(_ iso: String) -> String {
        let p = DateFormatter()
        p.locale = Locale(identifier: "en_US_POSIX")
        p.dateFormat = "yyyy-MM-dd"
        guard let d = p.date(from: String(iso.prefix(10))) else { return iso }
        let f = DateFormatter()
        f.setLocalizedDateFormatFromTemplate("d MMM")
        return f.string(from: d)
    }

    /// "2h 11m", "48m", "1h".
    public static func duration(ms: Int) -> String {
        let minutes = max(0, ms) / 60_000
        let h = minutes / 60
        let m = minutes % 60
        if h > 0 && m > 0 { return "\(h)h \(m)m" }
        if h > 0 { return "\(h)h" }
        return "\(max(m, ms > 0 ? 1 : 0))m"
    }

    /// "6:02" or "1:02:03".
    public static func timecode(ms: Int) -> String {
        let total = max(0, ms) / 1000
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 { return String(format: "%d:%02d:%02d", h, m, s) }
        return String(format: "%d:%02d", m, s)
    }

    /// "−17:58" for time remaining.
    public static func remaining(positionMs: Int, durationMs: Int) -> String {
        "\u{2212}" + timecode(ms: max(0, durationMs - positionMs))
    }

    /// "14 min left", "1 min left", or nil when nothing is known or the item is finished.
    public static func left(positionMs: Int?, durationMs: Int?) -> String? {
        guard let positionMs, let durationMs, durationMs > positionMs else { return nil }
        let mins = Int((Double(durationMs - positionMs) / 60_000).rounded(.up))
        return "\(max(1, mins)) min left"
    }

    /// "1.25", "2" or "1": a number without trailing zeros (series index, playback speed).
    public static func trimmedNumber(_ v: Double) -> String {
        if v == v.rounded() { return String(Int(v)) }
        var s = String(format: "%.2f", v)
        while s.hasSuffix("0") { s.removeLast() }
        return s
    }

    /// 0...1 clamped progress.
    public static func clamp(_ p: Double?) -> Double {
        guard let p, p.isFinite else { return 0 }
        return min(1, max(0, p))
    }

    /// "Comedy · 2005–2013 · 9 seasons" style line from title detail pieces.
    public static func facts(genres: [String], firstAired: String?, lastAired: String?, seasonCount: Int?) -> String {
        var parts: [String] = []
        if let g = genres.first { parts.append(g) }
        if let a = year(of: firstAired) {
            if let b = year(of: lastAired), b != a { parts.append("\(a)\u{2013}\(b)") } else { parts.append("\(a)") }
        }
        if let n = seasonCount, n > 0 { parts.append(n == 1 ? "1 season" : "\(n) seasons") }
        return parts.joined(separator: " \u{00B7} ")
    }

    /// First four digits of an ISO date.
    public static func year(of iso: String?) -> Int? {
        guard let iso, iso.count >= 4 else { return nil }
        return Int(iso.prefix(4))
    }

    /// "Resume S02 E05", "Play E1", "Resume" or "Play".
    public static func playLabel(next: EpisodeCard?, progress: Double?) -> String {
        if let next {
            return "\((next.positionMs ?? 0) > 0 ? "Resume" : "Play") \(next.code)"
        }
        return (progress ?? 0) > 0 ? "Resume" : "Play"
    }

    /// "S02 E05 \u{00B7} 22m" style subtitle for an episode.
    public static func episodeLine(code: String, durationMs: Int?) -> String {
        if let d = durationMs, d > 0 { return "\(code) \u{00B7} \(duration(ms: d))" }
        return code
    }
}

public struct RGB: Equatable, Sendable {
    public let r: Double
    public let g: Double
    public let b: Double

    /// Parses "#RRGGBB", "RRGGBB" or "#RGB".
    public init?(hex: String) {
        var s = hex.trimmingCharacters(in: .whitespacesAndNewlines)
        if s.hasPrefix("#") { s.removeFirst() }
        if s.count == 3 { s = s.map { "\($0)\($0)" }.joined() }
        guard s.count == 6, let v = UInt32(s, radix: 16) else { return nil }
        r = Double((v >> 16) & 0xFF) / 255
        g = Double((v >> 8) & 0xFF) / 255
        b = Double(v & 0xFF) / 255
    }
}
