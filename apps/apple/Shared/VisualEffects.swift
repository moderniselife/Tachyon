import SwiftUI

/// The heavy drawing effects, each with a switch (Settings > Diagnostics on iPhone and iPad).
///
/// Rotating an iPhone makes backboardd, the system process that draws the screen, grow past its
/// memory limit (about 3.4 GB) and restart the home screen. Which drawing does it is not known yet,
/// so on iPhone and iPad all three start off and can be turned on one at a time to find it. Apple TV
/// and the Mac keep them on.
enum VisualEffect {
    static let backdrop = "effects.backdrop"
    static let glass = "effects.glass"
    static let fades = "effects.fades"

    #if os(iOS)
    static let defaultOn = false
    #else
    static let defaultOn = true
    #endif
}

/// A frosted fill, or a plain dark one while glass is off.
struct FrostedFill<S: Shape>: View {
    let shape: S
    @AppStorage(VisualEffect.glass) private var glass = VisualEffect.defaultOn

    var body: some View {
        if glass {
            shape.fill(.ultraThinMaterial)
        } else {
            shape.fill(Palette.night.opacity(0.9))
        }
    }
}

private struct FadeMask<Fade: View>: ViewModifier {
    let fade: Fade
    @AppStorage(VisualEffect.fades) private var on = VisualEffect.defaultOn

    func body(content: Content) -> some View {
        if on {
            content.mask(fade)
        } else {
            content
        }
    }
}

extension View {
    /// `.mask` for a soft edge, skipped while fades are off.
    func fadeMask<Fade: View>(_ fade: Fade) -> some View { modifier(FadeMask(fade: fade)) }
}
