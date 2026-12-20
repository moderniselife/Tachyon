import SwiftUI
import TachyonKit

/// The screen an invite link opens: pick a username and password, and the account is made on the inviting server.
struct JoinView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let invite: InviteLink
    @State private var serverName: String
    @State private var usable: Bool?
    @State private var username = ""
    @State private var password = ""
    @State private var error: String?
    @State private var busy = false

    init(invite: InviteLink) {
        self.invite = invite
        _serverName = State(initialValue: invite.name)
    }

    private var signedInTo: String? {
        guard app.phase != .needsServer, app.phase != .launching, app.phase != .needsLogin,
              let host = app.client?.baseURL.host else { return nil }
        return host
    }

    var body: some View {
        OnboardingFrame(heading: "Join \(serverName)", subheading: "Pick a username and password for your account on this server.") {
            Text("Server: \(invite.address)")
                .bodyText(Metrics.pick(12, tv: 20)).foregroundStyle(Palette.muted)
                .accessibilityLabel("Server address \(invite.address)")
            if let signedInTo {
                Text("You are signed in to \(signedInTo) on this device. Joining signs you out of it here.")
                    .bodyText(Metrics.pick(14, tv: 24)).foregroundStyle(Palette.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if usable != false {
                Field(title: "Username", text: $username)
                Field(title: "Password", text: $password, secure: true)
            }
            if let error { ErrorBox(message: error) }
            if usable != false {
                Button {
                    Task {
                        busy = true
                        error = await app.join(invite, username: username, password: password)
                        busy = false
                        if error == nil { dismiss() }
                    }
                } label: {
                    HStack {
                        if busy { ProgressView().tint(Palette.bg) }
                        Text("Join")
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(PrimaryButtonStyle())
                .disabled(busy || username.isEmpty || password.isEmpty || usable == nil)
            }
            Button("Cancel") { dismiss() }.buttonStyle(SecondaryButtonStyle())
        }
        .task {
            guard let url = ServerAddress.normalize(invite.server) else { usable = false; error = ApiError.invalidServer.message; return }
            do {
                let info = try await TachyonClient(baseURL: url).inviteInfo(code: invite.code)
                if let n = info.serverName, !n.trimmingCharacters(in: .whitespaces).isEmpty { serverName = n }
                usable = info.valid
            } catch let e as ApiError where e.status == 404 {
                usable = false
                error = "This invite is invalid, expired or already used. Ask for a new one."
            } catch let failure {
                _ = failure
                self.error = "Couldn't reach \(url.host ?? invite.server). If you are away from home, ask whoever invited you whether this server is open to the internet."
            }
        }
    }
}
