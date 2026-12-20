import SwiftUI
import TachyonKit

/// "Switch server": the servers this device knows. Each keeps its own sign-in, so picking one needs no new login.
struct ServersView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var confirmRemove: String?

    var body: some View {
        ScrollView {
            VStack(spacing: Metrics.pick(14, tv: 24)) {
                Text("Servers")
                    .display(Metrics.pick(28, tv: 56), weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                    .accessibilityAddTraits(.isHeader)
                ForEach(app.knownServers, id: \.self) { url in
                    let active = url == app.currentServer
                    HStack(spacing: 10) {
                        Button {
                            if active { dismiss() } else { Task { await app.switchServer(to: url); dismiss() } }
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(ServerList.label(url)).bodyText(Metrics.pick(16, tv: 26), weight: 600)
                                Text(active ? (app.phase == .needsLogin ? "In use, not signed in" : "In use, signed in")
                                            : (app.isSignedIn(to: url) ? "Signed in" : "Not signed in"))
                                    .bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .buttonStyle(SecondaryButtonStyle())
                        .accessibilityLabel("\(ServerList.label(url)), \(active ? "in use" : "switch to it")")
                        Button("Remove") { confirmRemove = url }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                }
                if let url = confirmRemove {
                    Text("Remove \(ServerList.label(url)) from this device? You are signed out of that server only.")
                        .bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.muted).multilineTextAlignment(.center)
                    HStack {
                        Button("Remove") {
                            let active = url == app.currentServer
                            app.removeServer(url)
                            confirmRemove = nil
                            if active { dismiss() }
                        }.buttonStyle(PrimaryButtonStyle())
                        Button("Keep it") { confirmRemove = nil }.buttonStyle(SecondaryButtonStyle())
                    }
                }
                Button("Add a server") { app.changeServer(); dismiss() }
                    .buttonStyle(PrimaryButtonStyle())
                Button("Close") { dismiss() }.buttonStyle(SecondaryButtonStyle())
            }
            .frame(maxWidth: Metrics.isTV ? 1000 : 520)
            .padding(Metrics.pick(24, tv: 60))
        }
        .background(Palette.bg.ignoresSafeArea())
    }
}
