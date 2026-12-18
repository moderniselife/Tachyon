import SwiftUI
import TachyonKit

/// The small quiet glass chip at the bottom-left of a search result: "Play" (the library has it),
/// "+ Request" (it can be requested) or "Requested". Use it as an overlay with `.searchPill(_:)`.
struct SearchPillView: View {
    let pill: SearchPill

    private var tint: Color {
        pill == .play ? Color(hex: "#0E101C").opacity(0.62) : Color(hex: "#7B83F0").opacity(0.6)
    }
    private var border: Color {
        pill == .play ? Color.white.opacity(0.35) : Color(hex: "#C8CCFF").opacity(0.75)
    }
    private var symbol: String {
        switch pill {
        case .play: return "play.fill"
        case .request: return "plus"
        case .requested: return "checkmark"
        }
    }

    var body: some View {
        HStack(spacing: Metrics.pick(3, tv: 6)) {
            Image(systemName: symbol).font(.system(size: Metrics.pick(8, tv: 14), weight: .regular))
            Text(pill.label)
        }
        .bodyText(Metrics.pick(11, tv: 18), weight: 400, style: .caption2)
        .foregroundStyle(.white)
        .lineLimit(1)
        .padding(.horizontal, Metrics.pick(8, tv: 16))
        .padding(.vertical, Metrics.pick(3, tv: 7))
        .glassSurface(shape: Capsule(), weight: .thin)
        .background(tint, in: Capsule())
        .overlay(Capsule().strokeBorder(border, lineWidth: 1))
        .accessibilityHidden(true)
    }
}

extension View {
    /// Puts the pill at the bottom-left of a poster or cover.
    func searchPill(_ pill: SearchPill?) -> some View {
        overlay(alignment: .bottomLeading) {
            if let pill { SearchPillView(pill: pill).padding(Metrics.pick(6, tv: 14)) }
        }
    }
}
