import SwiftUI
import TachyonKit
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

// MARK: - Images

struct CachedImage: View {
    let url: URL?
    @Binding var loaded: Bool
    /// Show the whole picture (a logo) instead of filling the frame.
    var fit = false
    /// A point to keep in view when the picture is cropped to fill the frame (the backdrop's faces).
    var focus: Focus?
    @State private var image: UIImage?

    var body: some View {
        ZStack {
            if let image {
                if let focus, !fit {
                    // Only the frame the caller gave decides the size; the picture is moved inside it.
                    GeometryReader { geo in
                        let o = CropFocus.offset(focus, image: (Double(image.size.width), Double(image.size.height)), box: (Double(geo.size.width), Double(geo.size.height)))
                        Image(uiImage: image)
                            .resizable()
                            .aspectRatio(contentMode: .fill)
                            .frame(width: geo.size.width, height: geo.size.height)
                            .offset(x: CGFloat(o.dx), y: CGFloat(o.dy))
                            .transition(.opacity)
                    }
                } else {
                    Image(uiImage: image)
                        .resizable()
                        .aspectRatio(contentMode: fit ? .fit : .fill)
                        .transition(.opacity)
                }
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
        if let d = ImageCache.shared.cachedData(for: url), let img = UIImage(data: d) {
            image = img
            loaded = true
            return
        }
        if let d = await ImageCache.shared.data(for: url), let img = UIImage(data: d) {
            withAnimation(.easeOut(duration: 0.2)) { image = img }
            loaded = true
        }
    }
}

enum ArtShape {
    case poster, landscape, backdrop

    var ratio: CGFloat { self == .poster ? 2.0 / 3.0 : 16.0 / 9.0 }
}

/// Coloured stand-in (art.bg / art.ink with the title) that is replaced by the artwork once it loads.
struct ArtView: View {
    @Environment(AppModel.self) private var model
    let art: Art
    let title: String
    var shape: ArtShape = .poster
    var titleSize: CGFloat = 18
    var pixelWidth: Int = 400
    @State private var loaded = false

    private var source: String? {
        switch shape {
        case .poster: return art.poster ?? art.thumb
        case .landscape: return art.thumb ?? art.backdrop ?? art.poster
        case .backdrop: return art.backdrop ?? art.thumb ?? art.poster
        }
    }

    var body: some View {
        // Until art arrives (or for a title with none yet): a dark card lit by the title's own
        // colour, the name in white. A flat pastel slab with tinted text looked unfinished.
        ZStack {
            Palette.night
            LinearGradient(colors: [Color(hex: art.bg).opacity(0.55), Color(hex: art.bg).opacity(0.12)], startPoint: .topLeading, endPoint: .bottomTrailing)
            RadialGradient(colors: [Color(hex: art.bg).opacity(0.45), .clear], center: UnitPoint(x: 0.2, y: 0.1), startRadius: 0, endRadius: 260)
            LinearGradient(colors: [.clear, Palette.night.opacity(0.7)], startPoint: .center, endPoint: .bottom)
        }
            .overlay(alignment: .bottomLeading) {
                if !loaded {
                    Text(title)
                        .display(titleSize, weight: 700)
                        .foregroundStyle(Palette.text)
                        .shadow(color: .black.opacity(0.35), radius: 8, y: 2)
                        .lineLimit(4)
                        .minimumScaleFactor(0.6)
                        .multilineTextAlignment(.leading)
                        .padding(titleSize * 0.7)
                }
            }
            .overlay {
                GeometryReader { geo in
                    CachedImage(url: model.client?.mediaURL(source, width: pixelWidth), loaded: $loaded, focus: source == art.backdrop ? art.backdropFocus : nil)
                        .frame(width: geo.size.width, height: geo.size.height)
                        .clipped()
                }
            }
            .accessibilityHidden(true)
    }
}

// MARK: - Badges and progress

struct BadgePill: View {
    let badge: Badge

    var body: some View {
        if badge != .other, !badge.label.isEmpty {
            Text(badge.label)
                .bodyText(Metrics.pick(11, tv: 16), weight: 600, style: .caption2)
                .foregroundStyle(.white)
                .padding(.horizontal, Metrics.pick(9, tv: 14))
                .padding(.vertical, Metrics.pick(4, tv: 6))
                .glassSurface(shape: Capsule(), weight: .thin)
                .background(Palette.badge(badge).opacity(0.30), in: Capsule())
                .accessibilityLabel(badge.label)
        }
    }
}

struct ProgressBar: View {
    let value: Double
    var height: CGFloat = 3
    @Environment(\.accent) private var accent

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Rectangle().fill(Color.white.opacity(0.22))
                Rectangle().fill(accent).frame(width: geo.size.width * Format.clamp(value))
            }
        }
        .frame(height: height)
        .accessibilityHidden(true)
    }
}

// MARK: - Cards

struct PosterCard: View {
    let card: MediaCard
    /// Set on search results: "Play" at the bottom-left of the poster.
    var pill: SearchPill?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ArtView(art: card.art, title: card.title, shape: .poster, titleSize: Metrics.pick(15, pad: 18, tv: 22), pixelWidth: Metrics.isTV ? 500 : 340)
                .frame(width: Metrics.posterWidth, height: Metrics.posterHeight)
                .overlay(alignment: .top) {
                    if let b = card.badge { BadgePill(badge: b).padding(.top, 8) }
                }
                .overlay(alignment: .bottom) {
                    if let p = card.progress, p > 0 { ProgressBar(value: p) }
                }
                .searchPill(pill)
                .clipShape(RoundedRectangle(cornerRadius: Radius.poster, style: .continuous))
            Text(card.title)
                .bodyText(Metrics.pick(13, tv: 20), weight: 500, style: .footnote)
                .foregroundStyle(Palette.ink)
                .lineLimit(1)
                .frame(width: Metrics.posterWidth, alignment: .leading)
            if !card.meta.isEmpty {
                Text(card.meta)
                    .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                    .foregroundStyle(Palette.ink2)
                    .lineLimit(1)
                    .frame(width: Metrics.posterWidth, alignment: .leading)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityText)
    }

    private var accessibilityText: String {
        var parts = [card.title]
        if let b = card.badge, !b.label.isEmpty { parts.append(b.label) }
        if !card.meta.isEmpty { parts.append(card.meta) }
        if pill != nil { parts.append("in the library") }
        return parts.joined(separator: ", ")
    }
}

struct LandscapeCard: View {
    let card: MediaCard

    private var caption: String {
        if let e = card.episode { return e.code }
        return card.meta
    }

    private var trailing: String? {
        if let e = card.episode { return Format.left(positionMs: e.positionMs, durationMs: e.durationMs) }
        return nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ArtView(art: card.art, title: card.episode?.showTitle ?? card.title, shape: .landscape, titleSize: Metrics.pick(17, pad: 20, tv: 30), pixelWidth: Metrics.isTV ? 700 : 480)
                .frame(width: Metrics.landscapeWidth, height: Metrics.landscapeHeight)
                .overlay(alignment: .bottom) {
                    if let p = card.progress, p > 0 { ProgressBar(value: p, height: Metrics.pick(4, tv: 6)) }
                }
                .clipShape(RoundedRectangle(cornerRadius: Radius.landscape, style: .continuous))
            Text(card.episode?.showTitle ?? card.title)
                .bodyText(Metrics.pick(13, tv: 20), weight: 500, style: .footnote)
                .foregroundStyle(Palette.ink)
                .lineLimit(1)
                .frame(width: Metrics.landscapeWidth, alignment: .leading)
            HStack {
                Text(caption).lineLimit(1)
                Spacer(minLength: 4)
                if let trailing { Text(trailing).lineLimit(1) }
            }
            .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
            .foregroundStyle(Palette.ink2)
            .frame(width: Metrics.landscapeWidth)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([card.episode?.showTitle ?? card.title, card.episode?.code, trailing].compactMap { $0 }.joined(separator: ", "))
    }
}

// MARK: - Focus ring (tvOS) and press feedback (iOS)

struct FocusRingStyle: ButtonStyle {
    var radius: CGFloat = 14
    var scale: CGFloat = 1.0
    /// How far outside the label the ring sits; nil is the standard gap. Items packed side by side
    /// (the Apple TV top bar's tabs) pass a small one so the ring stays off the neighbouring tab.
    var gap: CGFloat? = nil

    func makeBody(configuration: Configuration) -> some View {
        Ring(configuration: configuration, radius: radius, scale: scale, gap: gap ?? Ring.defaultGap)
    }

    private struct Ring: View {
        let configuration: ButtonStyleConfiguration
        let radius: CGFloat
        let scale: CGFloat
        let gap: CGFloat
        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        static let defaultGap: CGFloat = Metrics.isTV ? 12 : 6

        var body: some View {
            configuration.label
                .overlay {
                    if isFocused {
                        // Focused cards lift and catch a light edge, held off the art and the text
                        // under it so the ring never touches (or clips) what it frames.
                        RoundedRectangle(cornerRadius: radius + gap, style: .continuous)
                            .strokeBorder(Color.white.opacity(0.92), lineWidth: 3)
                            .padding(-gap)
                    }
                }
                .scaleEffect(isFocused && !reduceMotion ? 1.05 * scale : (configuration.isPressed ? 0.97 : 1))
                .opacity(configuration.isPressed ? 0.85 : 1)
                .animation(Motion.spring, value: isFocused)
        }
    }
}

// MARK: - Buttons

/// Primary: the one opaque control, a white capsule with night text.
struct PrimaryButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Inner(configuration: configuration)
    }

    private struct Inner: View {
        let configuration: ButtonStyleConfiguration
        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .bodyText(Metrics.pick(16, pad: 17, tv: 24), weight: 600, style: .headline)
                .foregroundStyle(Palette.night)
                .padding(.horizontal, Metrics.pick(22, tv: 36))
                .padding(.vertical, Metrics.pick(12, tv: 18))
                .background(Palette.ink, in: Capsule())
                .overlay {
                    // a crisp white edge just outside, never a coloured ring (docs/design.md)
                    if isFocused { Capsule().stroke(Color.white.opacity(0.92), lineWidth: 3).padding(-6) }
                }
                .scaleEffect(isFocused && !reduceMotion ? 1.05 : (configuration.isPressed ? 0.97 : 1))
                .animation(Motion.quick, value: isFocused)
                .animation(Motion.quick, value: configuration.isPressed)
        }
    }
}

/// Secondary: a glass capsule.
/// A round glass button holding just an icon (watchlist, favourite, download, more).
struct IconButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Inner(configuration: configuration)
    }

    private struct Inner: View {
        let configuration: ButtonStyleConfiguration
        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .font(.system(size: Metrics.pick(18, tv: 28), weight: .semibold))
                .foregroundStyle(Palette.ink)
                .frame(width: Metrics.pick(44, tv: 72), height: Metrics.pick(44, tv: 72))
                .background(Palette.chip, in: Circle())
                .overlay {
                    if isFocused { Circle().stroke(Color.white.opacity(0.92), lineWidth: 3).padding(-5) }
                }
                .contentShape(Circle())
                .scaleEffect(isFocused && !reduceMotion ? 1.1 : (configuration.isPressed ? 0.95 : 1))
                .animation(Motion.quick, value: isFocused)
                .animation(Motion.quick, value: configuration.isPressed)
        }
    }
}

struct SecondaryButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Inner(configuration: configuration)
    }

    private struct Inner: View {
        let configuration: ButtonStyleConfiguration
        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .bodyText(Metrics.pick(16, pad: 17, tv: 24), weight: 600, style: .headline)
                .foregroundStyle(Palette.ink)
                .padding(.horizontal, Metrics.pick(20, tv: 32))
                .padding(.vertical, Metrics.pick(12, tv: 18))
                .background(Palette.chip, in: Capsule())
                .overlay {
                    if isFocused { Capsule().stroke(Color.white.opacity(0.92), lineWidth: 3).padding(-6) }
                }
                .scaleEffect(isFocused && !reduceMotion ? 1.05 : (configuration.isPressed ? 0.97 : 1))
                .animation(Motion.quick, value: isFocused)
                .animation(Motion.quick, value: configuration.isPressed)
        }
    }
}

struct Chip: View {
    let label: String
    let selected: Bool

    var body: some View {
        Text(label)
            .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
            .foregroundStyle(selected ? Palette.night : Palette.ink2)
            .padding(.horizontal, Metrics.pick(13, tv: 26))
            .frame(minHeight: Metrics.pick(32, tv: 56))
            .background(Capsule().fill(selected ? Palette.ink : Palette.chip))
    }
}

// MARK: - Layout helpers

struct ErrorBanner: View {
    let message: String
    var retry: (() -> Void)?

    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "exclamationmark.triangle")
                .font(.system(size: Metrics.pick(28, tv: 48)))
                .foregroundStyle(Palette.muted)
            Text(message)
                .bodyText(Metrics.pick(15, tv: 24))
                .foregroundStyle(Palette.soft)
                .multilineTextAlignment(.center)
            if let retry {
                Button("Try again", action: retry).buttonStyle(SecondaryButtonStyle())
            }
        }
        .padding(Metrics.gutter)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
    }
}

struct SectionTitle: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .display(Metrics.pick(17, pad: 20, tv: 30), weight: 600, scaled: true)
            .foregroundStyle(Palette.text)
            .accessibilityAddTraits(.isHeader)
    }
}

/// A row's title that is also its "See all" (docs/design.md): the title and a small chevron.
struct RowTitleLink: View {
    let title: String

    var body: some View {
        HStack(spacing: Metrics.pick(4, tv: 8)) {
            Text(title)
                .display(Metrics.pick(17, pad: 20, tv: 30), weight: 600, scaled: true)
                .foregroundStyle(Palette.text)
            Image(systemName: "chevron.right")
                .font(.system(size: Metrics.pick(14, tv: 24), weight: .semibold))
                .foregroundStyle(Palette.ink3)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(title), see all")
        .accessibilityAddTraits(.isHeader)
    }
}

struct Spinner: View {
    var body: some View {
        ProgressView()
            .controlSize(Metrics.isTV ? .large : .regular)
            .tint(Palette.muted)
            .frame(maxWidth: .infinity, minHeight: 120)
    }
}
