import SwiftUI
import TachyonKit

/// A description drawn from the server's blocks (paragraphs, headings, lists, quotes, bold, italic,
/// links), or `fallback` as plain text when there are none (an older server, or nothing formatted).
/// Links open in the system browser on iPhone and iPad (only http and https ever reach here);
/// Apple TV has no browser, so links there are underlined text in the accent colour.
struct RichDescription: View {
    let blocks: [RichBlock]?
    let fallback: String?
    var size: CGFloat = 15
    var lineLimit: Int?
    /// Blocks drawn at most (Apple TV shows a short summary).
    var maxBlocks: Int = .max

    @Environment(\.accent) private var accent

    var body: some View {
        if let blocks, !blocks.isEmpty {
            VStack(alignment: .leading, spacing: size * 0.55) {
                ForEach(Array(blocks.prefix(maxBlocks).enumerated()), id: \.offset) { _, block in
                    blockView(block)
                }
            }
            .tint(accent)
            .frame(maxWidth: .infinity, alignment: .leading)
        } else if let fallback, !fallback.isEmpty {
            Text(fallback)
                .bodyText(size).foregroundStyle(Palette.soft)
                .lineLimit(lineLimit)
                .fixedSize(horizontal: false, vertical: lineLimit == nil)
        }
    }

    private func text(_ spans: [RichSpan], italic: Bool = false) -> AttributedString {
        var a = RichText.attributed(spans)
        // links in the accent colour, underlined (on Apple TV they are not tappable: no browser)
        for run in a.runs where run.link != nil {
            a[run.range].foregroundColor = accent
            a[run.range].underlineStyle = .single
        }
        if italic {
            for run in a.runs {
                var intent = run.inlinePresentationIntent ?? []
                intent.insert(.emphasized)
                a[run.range].inlinePresentationIntent = intent
            }
        }
        return a
    }

    @ViewBuilder private func blockView(_ block: RichBlock) -> some View {
        switch block.type {
        case "heading":
            Text(text(block.spans))
                .bodyText(size + (block.level <= 1 ? 5 : block.level == 2 ? 3 : 1), weight: 700, style: .headline)
                .foregroundStyle(Palette.text)
                .lineLimit(lineLimit)
                .fixedSize(horizontal: false, vertical: true)
        case "quote":
            HStack(alignment: .top, spacing: size * 0.7) {
                RoundedRectangle(cornerRadius: 1.5).fill(accent).frame(width: 3)
                Text(text(block.spans, italic: true))
                    .bodyText(size).foregroundStyle(Palette.soft)
                    .lineLimit(lineLimit)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .fixedSize(horizontal: false, vertical: true)
        case "list":
            VStack(alignment: .leading, spacing: size * 0.3) {
                ForEach(Array(block.items.enumerated()), id: \.offset) { i, item in
                    HStack(alignment: .firstTextBaseline, spacing: size * 0.5) {
                        Text(block.ordered ? "\(block.start + i)." : "\u{2022}")
                            .bodyText(size).foregroundStyle(Palette.muted)
                            .frame(minWidth: size * 1.1, alignment: .trailing)
                        Text(text(item))
                            .bodyText(size).foregroundStyle(Palette.soft)
                            .lineLimit(lineLimit)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        default:
            Text(text(block.spans))
                .bodyText(size).foregroundStyle(Palette.soft)
                .lineLimit(lineLimit)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}
