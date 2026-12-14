import Foundation

enum PlayerSpeed {
    /// "Normal", "1.5×".
    static func label(_ r: Float) -> String {
        if r == 1 { return "Normal" }
        var n = String(format: "%.2f", r)
        while n.hasSuffix("0") { n.removeLast() }
        if n.hasSuffix(".") { n.removeLast() }
        return n + "\u{00D7}"
    }
}
