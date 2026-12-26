import SwiftUI
import CoreImage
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

private struct GlassSurface<S: Shape>: ViewModifier {
    let shape: S
    let weight: GlassWeight
    @AppStorage(VisualEffect.glass) private var glass = VisualEffect.defaultOn

    @ViewBuilder
    func body(content: Content) -> some View {
        if !glass {
            // Flat fills only: nothing for the screen server to sample or blur.
            content.background {
                ZStack {
                    if weight == .thick {
                        shape.fill(Palette.surface.opacity(0.96))
                    } else {
                        shape.fill(Color.black.opacity(0.35))
                        shape.fill(Color.white.opacity(0.08))
                    }
                    shape.stroke(Color.white.opacity(0.14), lineWidth: 1)
                }
            }
        } else {
            #if compiler(>=6.2)
            if #available(iOS 26, tvOS 26, macOS 26, *) {
                if weight == .thick {
                    // A sheet: the glass sits behind its content so a lifted poster stays on top of the edge.
                    content.background { shape.fill(Palette.night.opacity(0.35)).glassEffect(.regular, in: shape) }
                } else {
                    content.glassEffect(.regular, in: shape)
                }
            } else {
                content.modifier(GlassFallback(shape: shape, weight: weight))
            }
            #else
            content.modifier(GlassFallback(shape: shape, weight: weight))
            #endif
        }
    }
}

extension View {
    /// Liquid Glass on iOS/tvOS 26, a frosted material with a thin edge and top highlight before that,
    /// and a flat fill while glass is switched off (VisualEffect).
    func glassSurface<S: Shape>(shape: S, weight: GlassWeight = .regular) -> some View {
        modifier(GlassSurface(shape: shape, weight: weight))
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
    @AppStorage(VisualEffect.backdrop) private var showArt = VisualEffect.defaultOn

    private var source: String? { art.flatMap { $0.backdrop ?? $0.thumb ?? $0.poster } }

    var body: some View {
        #if os(iOS)
        if showArt { windowSized } else { Palette.night.ignoresSafeArea().accessibilityHidden(true) }
        #else
        layers
            .ignoresSafeArea()
            .accessibilityHidden(true)
        #endif
    }

    #if os(iOS)
    private var windowSized: some View {
        // Sized to the window, not to the page: a foldable's outer display puts the tab bar on a
        // side edge, and the page's frame (and its safe area) then stops short of that edge.
        GeometryReader { geo in
            let frame = geo.frame(in: .global)
            let window = Self.windowSize
            layers
                .frame(width: max(window.width, geo.size.width), height: max(window.height, geo.size.height))
                .offset(x: -frame.minX, y: -frame.minY)
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private static var windowSize: CGSize {
        let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        return (windows.first(where: \.isKeyWindow) ?? windows.first)?.bounds.size ?? .zero
    }
    #endif

    private var layers: some View {
        ZStack {
            Palette.night
            if let art {
                ZStack {
                    Color(hex: art.bg).opacity(0.5)
                    GeometryReader { geo in
                        // Blurred once, in the app, not live by the system: see AmbientArt.
                        AmbientArtImage(url: model.client?.mediaURL(source, width: 240), loaded: $loaded)
                            .frame(width: geo.size.width, height: geo.size.height)
                            .clipped()
                    }
                    .scaleEffect(1.2)
                    .opacity(0.55)
                }
                .id(source ?? art.bg)
                .transition(.opacity)
            }
            LinearGradient(colors: [Palette.night.opacity(0.2), Palette.night.opacity(0.92)], startPoint: .top, endPoint: .bottom)
        }
        .animation(.easeInOut(duration: 0.9), value: source)
    }
}

/// The ambient backdrop's art, blurred and saturated once in the app and drawn as a plain picture.
///
/// It used to be a live `.blur(radius: 70)` over a full-screen image on every page. The system's
/// render server (backboardd) draws live blurs, at full-screen size, for every page in the
/// navigation stack and every tab, and redraws them all whenever the screen changes size
/// (rotating, Picture in Picture). On iPhone and Apple TV its memory grew until iOS killed it,
/// which restarts the home screen. The source is only 240 px wide, so blurring it here first looks
/// the same and leaves backboardd nothing to do but draw a bitmap.
enum AmbientArt {
    final class Box: @unchecked Sendable {
        let image: CGImage
        init(_ image: CGImage) { self.image = image }
    }

    private static let cache: NSCache<NSString, Box> = {
        let c = NSCache<NSString, Box>()
        c.countLimit = 40
        return c
    }()
    private static let context = CIContext(options: [.cacheIntermediates: false])

    static func cached(_ url: URL) -> CGImage? { cache.object(forKey: url.absoluteString as NSString)?.image }

    /// Blur (about the old 70 pt, measured in the small source's pixels) and the old 1.4 saturation.
    static func make(_ data: Data, key: URL) -> Box? {
        guard let input = CIImage(data: data) else { return nil }
        let extent = input.extent
        let out = input.clampedToExtent()
            .applyingGaussianBlur(sigma: 10)
            .applyingFilter("CIColorControls", parameters: [kCIInputSaturationKey: 1.4])
            .cropped(to: extent)
        guard let cg = context.createCGImage(out, from: extent) else { return nil }
        let box = Box(cg)
        cache.setObject(box, forKey: key.absoluteString as NSString)
        return box
    }
}

/// Loads a backdrop's art and shows it already blurred (AmbientArt).
struct AmbientArtImage: View {
    let url: URL?
    @Binding var loaded: Bool
    @State private var image: CGImage?

    var body: some View {
        ZStack {
            if let image {
                Image(decorative: image, scale: 1)
                    .resizable()
                    .scaledToFill()
                    .transition(.opacity)
            }
        }
        .task(id: url) { await load() }
    }

    private func load() async {
        guard let url else {
            image = nil
            loaded = false
            return
        }
        if let c = AmbientArt.cached(url) {
            image = c
            loaded = true
            return
        }
        guard let data = await ImageCache.shared.data(for: url) else { return }
        let box = await Task.detached(priority: .utility) { AmbientArt.make(data, key: url) }.value
        guard let box, !Task.isCancelled else { return }
        withAnimation(.easeOut(duration: 0.2)) { image = box.image }
        loaded = true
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
