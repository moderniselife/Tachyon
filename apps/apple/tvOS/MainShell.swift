import SwiftUI
import TachyonKit

/// Apple TV: a top tab bar (Home, Shows, Movies, Anime, Search, Settings) over the section content.
struct MainShell: View {
    @Environment(AppModel.self) private var app
    @State private var selection: AppSection = .home
    @Namespace private var heroNamespace

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                TopBar(selection: $selection)
                SectionContent(section: selection)
                    .id(selection)
            }
            .focusScope(heroNamespace)
            .environment(\.heroNamespace, heroNamespace)
            .tachyonDestinations()
        }
    }
}

private struct TopBar: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accent) private var accent
    @Binding var selection: AppSection

    var body: some View {
        HStack(spacing: 40) {
            Wordmark()
            ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 12) {
                ForEach(app.visibleSections) { section in
                    Button { selection = section } label: {
                        Group {
                            if section == .search {
                                Image(systemName: "magnifyingglass").font(.system(size: 26, weight: .medium))
                            } else {
                                Text(section.title)
                            }
                        }
                        .bodyText(22, weight: 500, style: .headline)
                        .foregroundStyle(selection == section ? Palette.text : Palette.muted)
                        .padding(.horizontal, 18)
                        .padding(.vertical, 10)
                        .overlay(alignment: .bottom) {
                            if selection == section {
                                Rectangle().fill(accent).frame(height: 3).padding(.horizontal, 18)
                            }
                        }
                    }
                    .buttonStyle(FocusRingStyle(radius: 12))
                    .accessibilityLabel(section.title)
                    .accessibilityAddTraits(selection == section ? [.isButton, .isSelected] : [.isButton])
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 14)
            }
            .scrollClipDisabled()
            Spacer(minLength: 0)
            Text(Date.now, style: .time)
                .bodyText(22)
                .foregroundStyle(Palette.muted)
                .accessibilityHidden(true)
            Button { app.switchProfile() } label: {
                Text(String((app.profile?.name ?? "?").prefix(1)).uppercased())
                    .bodyText(22, weight: 600)
                    .foregroundStyle(Palette.text)
                    .frame(width: 56, height: 56)
                    .background(Palette.surface2, in: Circle())
                    .overlay(Circle().strokeBorder(Palette.hairline, lineWidth: 1))
            }
            .buttonStyle(FocusRingStyle(radius: 28))
            .accessibilityLabel("Switch profile, currently \(app.profile?.name ?? "none")")
        }
        .padding(.horizontal, Metrics.gutter)
        .frame(height: 112)
    }
}
