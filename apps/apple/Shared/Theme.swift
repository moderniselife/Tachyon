import SwiftUI
import TachyonKit
import CoreText
import UIKit

// MARK: - Colours

extension Color {
    init(hex: String) {
        let rgb = RGB(hex: hex) ?? RGB(hex: "#000000")!
        self.init(red: rgb.r, green: rgb.g, blue: rgb.b)
    }
}

enum Palette {
    static let bg = Color(hex: "#07080C")
    static let text = Color(hex: "#F2F4F8")
    static let muted = Color(hex: "#9AA3B2")
    static let soft = Color(hex: "#C3C9D4")
    static let surface = Color(hex: "#10131B")
    static let surface2 = Color(hex: "#1A1E2A")
    static let chip = Color.white.opacity(0.08)
    static let hairline = Color.white.opacity(0.12)

    static func badge(_ badge: Badge) -> Color {
        switch badge {
        case .bingeReady: return Color(hex: "#2563EB")
        case .newEpisode: return Color(hex: "#7C3AED")
        case .returning: return Color(hex: "#C2410C")
        case .newSeries: return Color(hex: "#15803D")
        case .ended, .other: return Color(hex: "#3F4656")
        }
    }
}

private struct AccentKey: EnvironmentKey {
    static let defaultValue = Color(hex: "#7C9CFF")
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

    static var isPad: Bool {
        #if os(tvOS)
        return false
        #else
        return UIDevice.current.userInterfaceIdiom == .pad
        #endif
    }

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
    static var cardRadius: CGFloat { pick(10, pad: 12, tv: 14) }
}

// MARK: - Fonts

enum TFamily: String {
    case display = "Space Grotesk"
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
    let base = UIFont(descriptor: UIFontDescriptor(fontAttributes: attrs), size: size)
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
        return content.font(tachyonFont(family, size: size, weight: weight, style: style, scaled: scaled))
    }
}

extension View {
    /// Space Grotesk headings (fixed size scale, but they follow Dynamic Type on iOS when `scaled`).
    func display(_ size: CGFloat, weight: CGFloat = 600, scaled: Bool = false) -> some View {
        modifier(TFontModifier(family: .display, size: size, weight: weight, style: .title2, scaled: scaled))
    }

    /// Inter body text: scales with Dynamic Type on iOS.
    func bodyText(_ size: CGFloat, weight: CGFloat = 400, style: UIFont.TextStyle = .body) -> some View {
        modifier(TFontModifier(family: .body, size: size, weight: weight, style: style, scaled: true))
    }
}
