import SwiftUI
import TachyonKit

/// The one place the search chip colours live: "Play" is a dark glass chip, "Request" and
/// "Requested" a soft purple tint over a dark base (readable on a white poster). White text, an edge and a soft shadow.
enum SearchChipColors {
    // dark glass, and a soft purple tint over a dark base so it reads on a white poster
    static let playBackground = Color(red: 14 / 255, green: 16 / 255, blue: 28 / 255).opacity(0.78)
    static let playInk = Color.white
    static let playEdge = Color.white.opacity(0.35)
    static let askBackground = Color(red: 88 / 255, green: 94 / 255, blue: 172 / 255).opacity(0.88)
    static let askInk = Color.white
    static let askEdge = Color(red: 200 / 255, green: 204 / 255, blue: 255 / 255).opacity(0.75)
}

/// The small chip at the bottom-left of a search result: "Play" (the library has it), "+ Request" (it
/// can be requested) or "Requested". As a label it is part of a poster (`.searchPill(_:)`); the
/// search results draw it as a button of its own (`SearchChipCell`).
struct SearchPillView: View {
    let pill: SearchPill
    var busy = false

    private var background: Color { pill == .play ? SearchChipColors.playBackground : SearchChipColors.askBackground }
    private var ink: Color { pill == .play ? SearchChipColors.playInk : SearchChipColors.askInk }
    private var edge: Color { pill == .play ? SearchChipColors.playEdge : SearchChipColors.askEdge }
    private var symbol: String {
        switch pill {
        case .play: return "play.fill"
        case .request: return "plus"
        case .requested: return "checkmark"
        }
    }

    var body: some View {
        HStack(spacing: Metrics.pick(3, tv: 6)) {
            Image(systemName: symbol).font(.system(size: Metrics.pick(8, tv: 14), weight: .semibold))
            Text(busy ? "Requesting\u{2026}" : pill.label)
        }
        .bodyText(Metrics.pick(11, tv: 18), weight: 400, style: .caption2)
        .foregroundStyle(ink)
        .lineLimit(1)
        .padding(.horizontal, Metrics.pick(8, tv: 16))
        .padding(.vertical, Metrics.pick(3, tv: 7))
        .background(background, in: Capsule())
        .overlay(Capsule().strokeBorder(edge, lineWidth: 1))
        .shadow(color: .black.opacity(0.45), radius: 3, x: 0, y: 1)
    }
}

private struct SearchPillHiddenKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    /// Set by `SearchChipCell`: the cell draws the chip itself, so the poster inside leaves it out.
    var searchPillHidden: Bool {
        get { self[SearchPillHiddenKey.self] }
        set { self[SearchPillHiddenKey.self] = newValue }
    }
}

private struct SearchPillOverlay: ViewModifier {
    let pill: SearchPill?
    @Environment(\.searchPillHidden) private var hidden

    func body(content: Content) -> some View {
        content.overlay(alignment: .bottomLeading) {
            if let pill, !hidden {
                SearchPillView(pill: pill).padding(Metrics.pick(6, tv: 14)).accessibilityHidden(true)
            }
        }
    }
}

extension View {
    /// Puts the pill at the bottom-left of a poster or cover.
    func searchPill(_ pill: SearchPill?) -> some View {
        modifier(SearchPillOverlay(pill: pill))
    }
}

/// A search result with its chip as a button of its own, separate from the poster's tap.
/// On a phone or iPad the chip sits on the poster's bottom-left corner with a 44 point tap area. On
/// Apple TV it sits just under the card as its own focus target: Down from the poster reaches it, Up
/// goes back (a chip drawn over the poster can't be focused apart from it). A `nil` pill draws nothing.
struct SearchChipCell<Content: View>: View {
    let pill: SearchPill?
    /// What VoiceOver says: "Play Ted", "Request Ted".
    let label: String
    /// The height of the poster inside, so the chip lands on its bottom edge.
    let posterHeight: CGFloat
    var busy = false
    var action: (() -> Void)?
    @ViewBuilder var content: () -> Content

    var body: some View {
        if Metrics.isTV {
            VStack(alignment: .leading, spacing: 10) {
                content().environment(\.searchPillHidden, true)
                chip
            }
        } else {
            ZStack(alignment: .topLeading) {
                content().environment(\.searchPillHidden, true)
                chip.padding(.top, max(0, posterHeight - 39)).padding(.leading, 2)
            }
        }
    }

    @ViewBuilder private var chip: some View {
        if let pill {
            if let action, pill != .requested {
                Button(action: action) {
                    SearchPillView(pill: pill, busy: busy)
                        .frame(minWidth: Metrics.isTV ? 0 : 44, minHeight: Metrics.isTV ? 0 : 44, alignment: .leading)
                        .padding(.leading, Metrics.isTV ? 0 : 4)
                        .contentShape(Rectangle())
                }
                .buttonStyle(FocusRingStyle(radius: Metrics.isTV ? 24 : 12))
                .disabled(busy)
                .accessibilityLabel(label)
            } else {
                SearchPillView(pill: pill)
                    .padding(Metrics.isTV ? 0 : 6)
                    .accessibilityLabel(pill == .requested ? "Requested" : label)
            }
        }
    }
}
