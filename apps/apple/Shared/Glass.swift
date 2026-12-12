import SwiftUI
import TachyonKit

// "Glass over film": materials, ambient backdrop and glass buttons. See docs/design.md.

enum GlassWeight {
    case thin, regular, thick
}

private struct GlassFallback<S: Shape>: ViewModifier {
    let shape: S
    let weight: GlassWeight
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    private var material: AnyShapeStyle {
        switch weight {
        case .thin: return AnyShapeStyle(Material.ultraThinMaterial)
        case .regular: return AnyShapeStyle(Material.ultraThinMaterial)
        case .thick: return AnyShapeStyle(Material.thickMaterial)
        }
    }

    private var sheen: Double {
        switch weight {
        case .thin: return 0.06
        case .regular: return 0.12
        case .thick: return 0.08
        }
    }

    // Everything is drawn behind the content, edges included, so whatever sits on the glass
    // (a poster lifted over a sheet's edge, say) is never crossed by a line.
    func body(content: Content) -> some View {
        if reduceTransparency {
            content.background {
                ZStack {
                    shape.fill(Palette.night.opacity(0.82))
                    shape.stroke(Color.white.opacity(0.14), lineWidth: 1)
                }
            }
        } else {
            content.background {
                ZStack {
                    shape.fill(material)
                    shape.fill(Color.white.opacity(sheen * 0.5))
                    shape.stroke(Color.white.opacity(weight == .thin ? 0.10 : 0.14), lineWidth: 1)
                    // Inner top highlight: the light edge that makes glass read as glass.
                    shape.stroke(
                        LinearGradient(colors: [Color.white.opacity(0.28), Color.white.opacity(0)], startPoint: .top, endPoint: UnitPoint(x: 0.5, y: 0.35)),
                        lineWidth: 1
                    )
                }
            }
        }
    }
}

extension View {
    /// Liquid Glass on iOS/tvOS 26, a frosted material with a thin edge and top highlight before that.
    @ViewBuilder
    func glassSurface<S: Shape>(shape: S, weight: GlassWeight = .regular) -> some View {
        #if compiler(>=6.2)
        if #available(iOS 26, tvOS 26, macOS 26, *) {
            if weight == .thick {
                // A sheet: the glass sits behind its content so a lifted poster stays on top of the edge.
                self.background { shape.fill(Palette.night.opacity(0.35)).glassEffect(.regular, in: shape) }
            } else {
                self.glassEffect(.regular, in: shape)
            }
        } else {
            self.modifier(GlassFallback(shape: shape, weight: weight))
        }
        #else
        self.modifier(GlassFallback(shape: shape, weight: weight))
        #endif
    }
}

/// Sheet shape: rounded on the top corners only.
func glassSheetShape() -> UnevenRoundedRectangle {
    UnevenRoundedRectangle(topLeadingRadius: Radius.sheet, bottomLeadingRadius: 0, bottomTrailingRadius: 0, topTrailingRadius: Radius.sheet)
}

// MARK: - Ambient backdrop

/// The current hero/title art, blurred heavily behind the screen at low opacity under a night scrim.
struct AmbientBackdrop: View {
    @Environment(AppModel.self) private var model
    let art: Art?
    @State private var loaded = false

    private var source: String? { art.flatMap { $0.backdrop ?? $0.thumb ?? $0.poster } }

    var body: some View {
        ZStack {
            Palette.night
            if let art {
                ZStack {
                    Color(hex: art.bg).opacity(0.5)
                    GeometryReader { geo in
                        CachedImage(url: model.client?.mediaURL(source, width: 240), loaded: $loaded)
                            .frame(width: geo.size.width, height: geo.size.height)
                            .clipped()
                    }
                    .scaleEffect(1.2)
                    .blur(radius: 70)
                    .saturation(1.4)
                    .opacity(0.55)
                }
                .id(source ?? art.bg)
                .transition(.opacity)
            }
            LinearGradient(colors: [Palette.night.opacity(0.2), Palette.night.opacity(0.92)], startPoint: .top, endPoint: .bottom)
        }
        .animation(.easeInOut(duration: 0.9), value: source)
        .ignoresSafeArea()
        .accessibilityHidden(true)
    }
}

// MARK: - Glass buttons

/// Round glass icon button (add to list, close, player controls).
struct GlassCircleButtonStyle: ButtonStyle {
    var size: CGFloat = Metrics.pick(44, tv: 72)

    func makeBody(configuration: Configuration) -> some View {
        Inner(configuration: configuration, size: size)
    }

    private struct Inner: View {
        let configuration: ButtonStyleConfiguration
        let size: CGFloat
        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .foregroundStyle(Palette.ink)
                .frame(width: size, height: size)
                .glassSurface(shape: Circle())
                .overlay {
                    if isFocused { Circle().stroke(Color.white.opacity(0.7), lineWidth: 3) }
                }
                .scaleEffect(isFocused && !reduceMotion ? 1.08 : (configuration.isPressed ? 0.94 : 1))
                .animation(Motion.quick, value: isFocused)
                .animation(Motion.quick, value: configuration.isPressed)
        }
    }
}

/// The ambient backdrop behind a page: the art of what was last played or opened, blurred
/// (docs/design.md, "ambient backdrop"). Every top-level and pushed page uses it, as on the web.
struct AmbientPage: ViewModifier {
    @Environment(AppModel.self) private var app

    func body(content: Content) -> some View {
        content.background { AmbientBackdrop(art: app.ambient) }
    }
}

extension View {
    func ambientPage() -> some View { modifier(AmbientPage()) }
}
