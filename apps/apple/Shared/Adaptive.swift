import SwiftUI

// Adaptive layout for foldables (iPhone Duo) and every other size change.
//
// The rule: layouts follow the *size class* (horizontalSizeClass), never the device idiom. The inner
// display of a foldable reports a regular width, so it gets the iPad layouts; the outer display stays
// compact. Folding or unfolding is just a size-class change, so state that lives above the layout
// switch (MainShell's selection and navigation paths, the player's controller) survives it.
//
// Fold-specific API (ArrangementView, hinge posture, ReservedRegion, toolbarVerticalEdge) arrives with
// the iOS 27.1 SDK. It is kept small and behind the TACHYON_IOS27_1_SDK compilation flag, which is OFF
// by default so the project still builds on older Xcode. Turn it on with
//   SWIFT_ACTIVE_COMPILATION_CONDITIONS = $(inherited) TACHYON_IOS27_1_SDK
// once building with Xcode that ships the iOS 27.1 SDK, and check the marked call sites.

/// Half-folded pose: the hinge runs horizontally, one half is the top, the other the bottom.
enum FoldPosture: Equatable {
    case flat
    case tabletop
}

private struct FoldPostureKey: EnvironmentKey {
    // `-TachyonForceTabletop` lets the pose be tried on any simulator or device.
    static let defaultValue: FoldPosture = ProcessInfo.processInfo.arguments.contains("-TachyonForceTabletop") ? .tabletop : .flat
}

private struct ToolbarEdgeKey: EnvironmentKey {
    static let defaultValue: VerticalEdge = .top
}

extension EnvironmentValues {
    /// Set from the hinge/posture API when it is available (see the flag above); flat otherwise.
    var foldPosture: FoldPosture {
        get { self[FoldPostureKey.self] }
        set { self[FoldPostureKey.self] = newValue }
    }

    /// Which vertical edge custom toolbars and overlays belong on. iOS 27.1 exposes this as the
    /// `toolbarVerticalEdge` trait; until that is wired up it stays at the top.
    var toolbarEdge: VerticalEdge {
        get { self[ToolbarEdgeKey.self] }
        set { self[ToolbarEdgeKey.self] = newValue }
    }
}

/// Two panes: side by side (`.horizontal`) or stacked (`.vertical`), split at `primaryFraction`.
/// On the iOS 27.1 SDK this is an `ArrangementView` (the system splits or overlays the two views
/// around the fold); everywhere else it is a plain proportional stack.
struct FoldSplit<Primary: View, Secondary: View>: View {
    var axis: Axis
    var primaryFraction: CGFloat = 0.5
    @ViewBuilder var primary: () -> Primary
    @ViewBuilder var secondary: () -> Secondary

    var body: some View {
        #if TACHYON_IOS27_1_SDK && os(iOS)
        if #available(iOS 27.1, *) {
            // UNVERIFIED signature: adjust to the shipped ArrangementView initialiser.
            ArrangementView {
                primary()
            } secondary: {
                secondary()
            }
        } else {
            fallback
        }
        #else
        fallback
        #endif
    }

    private var fallback: some View {
        GeometryReader { geo in
            let total = axis == .horizontal ? geo.size.width : geo.size.height
            let first = total * primaryFraction
            let layout = axis == .horizontal ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
            layout {
                primary()
                    .frame(width: axis == .horizontal ? first : nil, height: axis == .vertical ? first : nil)
                    .clipped()
                secondary()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }
}
