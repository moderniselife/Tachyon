import Foundation

/// Subtitle timing: the step the player's Earlier/Later buttons move by, and how an offset reads.
enum SubtitleTiming {
    static let step = 250

    /// "In sync", "0.75 s later", "1 s earlier".
    static func label(_ ms: Int) -> String {
        if ms == 0 { return "In sync" }
        var n = String(format: "%.2f", Double(abs(ms)) / 1000)
        while n.hasSuffix("0") { n.removeLast() }
        if n.hasSuffix(".") { n.removeLast() }
        return ms > 0 ? "\(n) s later" : "\(n) s earlier"
    }
}
