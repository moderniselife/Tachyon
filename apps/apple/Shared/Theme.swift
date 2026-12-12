import SwiftUI
import TachyonKit
import CoreText
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

// MARK: - Colours

extension Color {
    init(hex: String) {
        let rgb = RGB(hex: hex) ?? RGB(hex: "#000000")!
        self.init(red: rgb.r, green: rgb.g, blue: rgb.b)
    }
}

/// Design tokens ("Glass over film", see docs/design.md). Names are kept for existing call sites.
enum Palette {
    static let night = Color(hex: "#05060A")
    static let ink = Color(hex: "#F7F8FC")
    static let ink2 = Color(hex: "#F0F3FF").opacity(0.68)
    static let ink3 = Color(hex: "#F0F3FF").opacity(0.44)
    static let accentDefault = Color(hex: "#8AA9FF")
    static let live = Color(hex: "#FF453A")

    static let bg = night
    static let text = ink
    static let muted = ink2
    static let soft = Color(hex: "#F0F3FF").opacity(0.82)
    static let surface = Color(hex: "#0B0D14")
    static let surface2 = Color(hex: "#151823")
    static let chip = Color.white.opacity(0.08)
    static let hairline = Color.white.opacity(0.12)

    /// Badge tint; draw it at 30 % on glass (see BadgePill).
    static func badge(_ badge: Badge) -> Color {
        switch badge {
        case .bingeReady: return Color(hex: "#60A5FA")
        case .newEpisode: return Color(hex: "#A78BFA")
        case .returning: return Color(hex: "#FBBF24")
        case .newSeries: return Color(hex: "#4ADE80")
        case .ended, .other: return Color(hex: "#94A3B8")
        }
    }
}

enum Radius {
    static let poster: CGFloat = 14
    static let landscape: CGFloat = 16
    static let panel: CGFloat = 24
    static let sheet: CGFloat = 32
}

enum Motion {
    /// Spring-like ease used for everything that answers a touch or focus move.
    static let spring = Animation.spring(response: 0.42, dampingFraction: 0.82)
    static let quick = Animation.spring(response: 0.25, dampingFraction: 0.85)
}

private struct AccentKey: EnvironmentKey {
    static let defaultValue = Palette.accentDefault
}

extension EnvironmentValues {
    var accent: Color {
        get { self[AccentKey.self] }
        set { self[AccentKey.self] = newValue }
    }
}

// MARK: - Platform metrics

enum Metrics {
    static var isTV: Bool {
        #if os(tvOS)
        return true
        #else
        return false
        #endif
    }

    /// iPad idiom, or any window whose horizontal size class is regular (the inner display of a
    /// foldable iPhone, an iPhone Max in landscape). Layout follows size class, not the idiom.
    static var isPad: Bool {
        #if os(tvOS)
        return false
        #elseif os(macOS)
        return true // a Mac window: the iPad (regular width) sizes
        #else
        return UIDevice.current.userInterfaceIdiom == .pad || isRegularWidth
        #endif
    }

    #if os(iOS)
    /// UI snapshots force a size class here, because a test window cannot change the device's own.
    static var regularWidthOverride: Bool?

    static var isRegularWidth: Bool {
        if let forced = regularWidthOverride { return forced }
        let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        let window = windows.first(where: \.isKeyWindow) ?? windows.first
        // A large iPhone on its side is regular width but compact height: it keeps phone sizes.
        guard let t = window?.traitCollection else { return false }
        return t.horizontalSizeClass == .regular && t.verticalSizeClass != .compact
    }
    #elseif os(macOS)
    static var isRegularWidth: Bool { true }
    #else
    static var isRegularWidth: Bool { false }
    #endif

    /// Pick by platform: phone, pad (falls back to phone) and TV.
    static func pick(_ phone: CGFloat, pad: CGFloat? = nil, tv: CGFloat) -> CGFloat {
        if isTV { return tv }
        if isPad { return pad ?? phone }
        return phone
    }

    static var gutter: CGFloat { pick(20, pad: 32, tv: 96) }
    static var posterWidth: CGFloat { pick(108, pad: 150, tv: 200) }
    static var posterHeight: CGFloat { posterWidth * 1.5 }
    static var landscapeWidth: CGFloat { pick(200, pad: 270, tv: 324) }
    static var landscapeHeight: CGFloat { landscapeWidth * 9 / 16 }
    static var rowSpacing: CGFloat { pick(12, pad: 16, tv: 24) }
    static var cardRadius: CGFloat { Radius.poster }
}

// MARK: - Fonts

enum TFamily: String {
    case display = "Instrument Sans"
    case body = "Inter"
}

enum FontRegistrar {
    /// Registers the bundled TTFs for the process (also done through Info.plist UIAppFonts on iOS).
    static func registerBundled() {
        let urls = (Bundle.main.urls(forResourcesWithExtension: "ttf", subdirectory: nil) ?? [])
        for url in urls {
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
    }
}

private let wghtAxis = NSNumber(value: 2003265652) // 'wght'

func tachyonFont(_ family: TFamily, size: CGFloat, weight: CGFloat, style: UIFont.TextStyle, scaled: Bool) -> Font {
    let variation: [NSNumber: NSNumber] = [wghtAxis: NSNumber(value: Double(weight))]
    let attrs: [UIFontDescriptor.AttributeName: Any] = [
        .family: family.rawValue,
        UIFontDescriptor.AttributeName(rawValue: kCTFontVariationAttribute as String): variation,
    ]
    #if os(macOS)
    let base = UIFont(descriptor: UIFontDescriptor(fontAttributes: attrs), size: size) ?? .systemFont(ofSize: size)
    #else
    let base = UIFont(descriptor: UIFontDescriptor(fontAttributes: attrs), size: size)
    #endif
    #if os(iOS)
    let final = scaled ? UIFontMetrics(forTextStyle: style).scaledFont(for: base) : base
    #else
    let final = base
    #endif
    return Font(final as CTFont)
}

private struct TFontModifier: ViewModifier {
    let family: TFamily
    let size: CGFloat
    let weight: CGFloat
    let style: UIFont.TextStyle
    let scaled: Bool
    @Environment(\.dynamicTypeSize) private var dynamicType

    func body(content: Content) -> some View {
        _ = dynamicType // re-evaluate when Dynamic Type changes
        let tracking: CGFloat = family == .display ? -size * (size >= 40 ? 0.03 : 0.02) : 0
        return content.font(tachyonFont(family, size: size, weight: weight, style: style, scaled: scaled)).tracking(tracking)
    }
}

extension View {
    /// Instrument Sans headings (fixed size scale, but they follow Dynamic Type on iOS when `scaled`).
    func display(_ size: CGFloat, weight: CGFloat = 600, scaled: Bool = false) -> some View {
        modifier(TFontModifier(family: .display, size: size, weight: weight, style: .title2, scaled: scaled))
    }

    /// Inter body text: scales with Dynamic Type on iOS.
    func bodyText(_ size: CGFloat, weight: CGFloat = 400, style: UIFont.TextStyle = .body) -> some View {
        modifier(TFontModifier(family: .body, size: size, weight: weight, style: style, scaled: true))
    }
}
