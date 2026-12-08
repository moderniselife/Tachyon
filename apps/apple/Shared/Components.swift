import SwiftUI
import TachyonKit
import UIKit

// MARK: - Images

struct CachedImage: View {
    let url: URL?
    @Binding var loaded: Bool
    @State private var image: UIImage?

    var body: some View {
        ZStack {
            if let image {
                Image(uiImage: image)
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
    case poster, landscape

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
        }
    }

    var body: some View {
        Color(hex: art.bg)
            .overlay(alignment: .bottomLeading) {
                if !loaded {
                    Text(title)
                        .display(titleSize, weight: 700)
                        .foregroundStyle(Color(hex: art.ink))
                        .lineLimit(4)
                        .minimumScaleFactor(0.6)
                        .multilineTextAlignment(.leading)
                        .padding(titleSize * 0.7)
                }
            }
            .overlay {
                GeometryReader { geo in
                    CachedImage(url: model.client?.mediaURL(source, width: pixelWidth), loaded: $loaded)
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
            Text(Metrics.isTV ? badge.label.uppercased() : badge.label)
                .bodyText(Metrics.pick(11, tv: 16), weight: 600, style: .caption2)
                .foregroundStyle(.white)
                .padding(.horizontal, Metrics.pick(8, tv: 12))
                .padding(.vertical, Metrics.pick(4, tv: 6))
                .background(Palette.badge(badge), in: RoundedRectangle(cornerRadius: Metrics.pick(6, tv: 8)))
                .accessibilityLabel(badge.label)
        }
    }
}

struct ProgressBar: View {
    let value: Double
    var height: CGFloat = 4
    @Environment(\.accent) private var accent

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Rectangle().fill(Color.black.opacity(0.45))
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
                .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius))
            if Metrics.isTV {
                Text(card.meta)
                    .bodyText(18, style: .footnote)
                    .foregroundStyle(Palette.muted)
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
                .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius + 2))
            HStack {
                Text(caption).lineLimit(1)
                Spacer(minLength: 4)
                if let trailing { Text(trailing).lineLimit(1) }
            }
            .bodyText(Metrics.pick(13, tv: 18), style: .footnote)
            .foregroundStyle(Palette.muted)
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

    func makeBody(configuration: Configuration) -> some View {
        Ring(configuration: configuration, radius: radius, scale: scale)
    }

    private struct Ring: View {
        let configuration: ButtonStyleConfiguration
        let radius: CGFloat
        let scale: CGFloat
        @Environment(\.isFocused) private var isFocused
        @Environment(\.accent) private var accent

        var body: some View {
            configuration.label
                .overlay {
                    if isFocused {
                        // Design: 4px page-coloured gap, then a 3px accent ring.
                        RoundedRectangle(cornerRadius: radius + 4)
                            .strokeBorder(Palette.bg, lineWidth: 4)
                            .padding(-4)
                        RoundedRectangle(cornerRadius: radius + 7)
                            .strokeBorder(accent, lineWidth: 3)
                            .padding(-7)
                    }
                }
                .scaleEffect(isFocused ? 1.03 * scale : (configuration.isPressed ? 0.97 : 1))
                .opacity(configuration.isPressed ? 0.85 : 1)
                .animation(.easeOut(duration: 0.15), value: isFocused)
        }
    }
}

// MARK: - Buttons

struct PrimaryButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Inner(configuration: configuration)
    }

    private struct Inner: View {
        let configuration: ButtonStyleConfiguration
        @Environment(\.isFocused) private var isFocused
        @Environment(\.accent) private var accent

        var body: some View {
            configuration.label
                .bodyText(Metrics.pick(16, pad: 17, tv: 24), weight: 600, style: .headline)
                .foregroundStyle(Palette.bg)
                .padding(.horizontal, Metrics.pick(22, tv: 36))
                .padding(.vertical, Metrics.pick(12, tv: 18))
                .background(Palette.text, in: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 14)))
                .overlay {
                    if isFocused {
                        RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 14) + 4).strokeBorder(Palette.bg, lineWidth: 4).padding(-4)
                        RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 14) + 7).strokeBorder(accent, lineWidth: 3).padding(-7)
                    }
                }
                .scaleEffect(isFocused ? 1.04 : (configuration.isPressed ? 0.97 : 1))
                .animation(.easeOut(duration: 0.15), value: isFocused)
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
        @Environment(\.accent) private var accent

        var body: some View {
            configuration.label
                .bodyText(Metrics.pick(16, pad: 17, tv: 24), weight: 500, style: .headline)
                .foregroundStyle(Palette.text)
                .padding(.horizontal, Metrics.pick(20, tv: 32))
                .padding(.vertical, Metrics.pick(12, tv: 18))
                .background(Palette.chip, in: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 14)))
                .overlay {
                    if isFocused {
                        RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 14) + 4).strokeBorder(Palette.bg, lineWidth: 4).padding(-4)
                        RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 14) + 7).strokeBorder(accent, lineWidth: 3).padding(-7)
                    }
                }
                .scaleEffect(isFocused ? 1.04 : (configuration.isPressed ? 0.97 : 1))
                .animation(.easeOut(duration: 0.15), value: isFocused)
        }
    }
}

struct Chip: View {
    let label: String
    let selected: Bool

    var body: some View {
        Text(label)
            .bodyText(Metrics.pick(14, tv: 22), weight: 600, style: .subheadline)
            .foregroundStyle(selected ? Palette.bg : Palette.soft)
            .padding(.horizontal, Metrics.pick(14, tv: 26))
            .frame(minHeight: Metrics.pick(34, tv: 56))
            .background(selected ? Palette.text : Palette.chip, in: Capsule())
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
            .display(Metrics.pick(19, pad: 22, tv: 28), weight: 600, scaled: true)
            .foregroundStyle(Palette.text)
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
