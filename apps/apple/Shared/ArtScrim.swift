import SwiftUI
import TachyonKit

/// A dark layer over full-screen artwork, as dark as this art needs for white text on it to stay
/// readable: a light touch on dark art, heavy on bright or white art (the Android TV rule). Until
/// the art is read it is as dark as it can get, so text is never unreadable while it loads.
struct ArtScrim: View {
    @Environment(AppModel.self) private var app
    let art: Art
    @State private var opacity = ArtContrast.max

    var body: some View {
        Palette.bg
            .opacity(opacity)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
            .task(id: art.backdrop ?? art.thumb ?? "") {
                guard let url = app.client?.mediaURL(art.backdrop ?? art.thumb, width: 64),
                      let data = await ImageCache.shared.data(for: url)
                else {
                    opacity = ArtContrast.min
                    return
                }
                let o = await Task.detached(priority: .utility) { ArtContrast.scrim(forImageData: data) }.value
                withAnimation(.easeOut(duration: 0.25)) { opacity = o }
            }
    }
}
