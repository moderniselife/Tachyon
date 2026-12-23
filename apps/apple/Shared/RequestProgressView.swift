import SwiftUI
import TachyonKit

/// The bar and words under a request that is on its way: state, percentage, speed, time left and,
/// for a series, how many episodes are in. Shows nothing for requests without progress.
struct RequestProgressView: View {
    let progress: RequestProgress?
    @Environment(\.accent) private var accent

    var body: some View {
        if let p = progress, p.state != "available", p.state != "waiting" {
            let moving = RequestProgressLogic.isMoving(p)
            let episodes = RequestProgressLogic.episodes(p)
            if moving || episodes != nil {
                VStack(alignment: .leading, spacing: 3) {
                    if moving {
                        if let f = RequestProgressLogic.fraction(p) {
                            ProgressBar(value: f, height: Metrics.pick(5, tv: 8))
                                .clipShape(Capsule())
                                .frame(maxWidth: Metrics.pick(260, tv: 420))
                        }
                        Text(RequestProgressLogic.line(p))
                            .bodyText(Metrics.pick(11, tv: 16), style: .caption2).foregroundStyle(Palette.muted).lineLimit(2)
                    }
                    if let episodes {
                        Text(episodes)
                            .bodyText(Metrics.pick(11, tv: 16), style: .caption2).foregroundStyle(Palette.muted)
                    }
                }
                .accessibilityElement(children: .combine)
                .accessibilityLabel([RequestProgressLogic.line(p), episodes].compactMap { $0 }.joined(separator: ", "))
            }
        }
    }
}
