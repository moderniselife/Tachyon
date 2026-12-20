import SwiftUI
import TachyonKit

/// A profile's circle: its colour and, inside, its icon or the first letter of its name.
struct ProfileAvatar: View {
    @Environment(AppModel.self) private var app
    let profile: Profile?
    let size: CGFloat
    var fontSize: CGFloat = 16

    var body: some View {
        Text(profile?.mark ?? "?")
            .bodyText(fontSize, weight: 600)
            .foregroundStyle(Palette.bg)
            .frame(width: size, height: size)
            .background(Color(hex: profile?.color ?? app.accent.hex), in: Circle())
            .accessibilityHidden(true)
    }
}
