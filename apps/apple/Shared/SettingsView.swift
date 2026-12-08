import SwiftUI
import TachyonKit

struct SettingsView: View {
    @Environment(AppModel.self) private var app
    @State private var status = Loadable<ServerStatus>()
    @State private var confirmSignOut = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(24, tv: 40)) {
                Text("Settings")
                    .display(Metrics.pick(30, pad: 38, tv: 64), weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                    .accessibilityAddTraits(.isHeader)

                group("Accent colour") {
                    HStack(spacing: Metrics.pick(16, tv: 28)) {
                        ForEach(Accent.allCases) { a in
                            Button { app.setAccent(a) } label: {
                                Circle()
                                    .fill(Color(hex: a.hex))
                                    .frame(width: Metrics.pick(40, tv: 64), height: Metrics.pick(40, tv: 64))
                                    .overlay {
                                        if app.accent == a {
                                            Image(systemName: "checkmark")
                                                .font(.system(size: Metrics.pick(16, tv: 26), weight: .bold))
                                                .foregroundStyle(Palette.bg)
                                        }
                                    }
                            }
                            .buttonStyle(FocusRingStyle(radius: Metrics.pick(20, tv: 32)))
                            .accessibilityLabel(a.name)
                            .accessibilityAddTraits(app.accent == a ? [.isButton, .isSelected] : [.isButton])
                        }
                    }
                    .padding(Metrics.pick(4, tv: 12))
                }

                group("Playback") {
                    Toggle(isOn: Binding(get: { app.evenOutVolume }, set: { app.setEvenOutVolume($0) })) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Even out volume")
                            Text("Turn loud titles down to a common level.").foregroundStyle(Palette.muted)
                        }
                    }
                    .bodyText(Metrics.pick(14, tv: 22), style: .subheadline)
                    #if os(iOS)
                    Toggle(isOn: Binding(get: { app.showCastButton }, set: { app.setShowCastButton($0) })) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Show cast button")
                            Text("AirPlay to an Apple TV or speaker from the player.").foregroundStyle(Palette.muted)
                        }
                    }
                    .bodyText(Metrics.pick(14, tv: 22), style: .subheadline)
                    #endif
                }

                #if os(iOS)
                group("Downloads") { DownloadSettingsRows() }
                #endif

                group("Profile") {
                    row("Watching as", value: app.profile?.name ?? "")
                    if app.profiles.count > 1 {
                        Button("Switch profile") { app.switchProfile() }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                }

                if !app.profiles.isEmpty {
                    group("Profiles") { ProfilesAdminView() }
                }

                group("Server") {
                    row("Address", value: app.serverDisplay)
                    if let user = app.user { row("Signed in as", value: user.name) }
                    if let s = status.value {
                        row("Version", value: s.version)
                        if let ms = s.medianStartMs { row("Median start", value: "\(Double(ms) / 1000) s") }
                        ForEach(s.sources, id: \.name) { src in
                            row(src.name, value: src.online ? "Online" + (src.latencyMs.map { " \u{00B7} \($0) ms" } ?? "") : "Offline")
                        }
                    } else if let e = status.error {
                        Text(e).bodyText(Metrics.pick(13, tv: 18)).foregroundStyle(Palette.muted)
                    }
                    Button("Change server") { app.changeServer() }
                        .buttonStyle(SecondaryButtonStyle())
                }

                group("Account") {
                    Button("Clear image cache") { ImageCache.shared.clear() }
                        .buttonStyle(SecondaryButtonStyle())
                    Button("Sign out") { app.signOut() }
                        .buttonStyle(SecondaryButtonStyle())
                }

                Text("Tachyon for Apple \u{00B7} \(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "1.0")")
                    .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                    .foregroundStyle(Palette.muted)
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, Metrics.pick(12, tv: 24))
            .frame(maxWidth: Metrics.isTV ? 1100 : .infinity, alignment: .leading)
        }
        .background(Palette.bg)
        .task { await status.run(app: app) { try await $0.status() } }
    }

    @ViewBuilder
    private func group<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            Text(title.uppercased())
                .bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .caption1)
                .tracking(1)
                .foregroundStyle(Palette.muted)
                .accessibilityAddTraits(.isHeader)
            VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 16)) {
                content()
            }
            .padding(Metrics.pick(14, tv: 24))
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.surface, in: RoundedRectangle(cornerRadius: Metrics.pick(16, tv: 22)))
        }
    }

    private func row(_ key: String, value: String) -> some View {
        HStack {
            Text(key).foregroundStyle(Palette.muted)
            Spacer(minLength: 12)
            Text(value).foregroundStyle(Palette.text).lineLimit(1).truncationMode(.middle)
        }
        .bodyText(Metrics.pick(14, tv: 22), style: .subheadline)
        .accessibilityElement(children: .combine)
    }
}
