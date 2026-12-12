import SwiftUI
import TachyonKit

/// Links this profile's Plex account. Phones, iPads and Macs open Plex's sign-in page; an Apple TV
/// shows a four-character code to type at plex.tv/link on another device.
struct PlexLinkView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    var label = "Link Plex"
    var primary = false
    var onLinked: (String?) -> Void = { _ in }

    @State private var pin: PlexLinkStart?
    @State private var problem: String?
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            if let pin {
                if Metrics.isTV {
                    Text("On your phone or computer, go to plex.tv/link and enter")
                        .bodyText(Metrics.pick(15, tv: 28))
                        .foregroundStyle(Palette.soft)
                    Text(pin.code.map(String.init).joined(separator: " "))
                        .display(Metrics.pick(40, tv: 96), weight: 700)
                        .foregroundStyle(Palette.text)
                        .accessibilityLabel("Code \(pin.code.map(String.init).joined(separator: " "))")
                } else {
                    Text("Sign in to Plex in the page that opened and allow Tachyon.")
                        .bodyText(Metrics.pick(15, tv: 28))
                        .foregroundStyle(Palette.soft)
                        .fixedSize(horizontal: false, vertical: true)
                    if let url = URL(string: pin.url) {
                        Button("Open Plex again") { openURL(url) }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                }
                HStack(spacing: 12) {
                    ProgressView()
                    Text("Waiting for Plex…").bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                    Button("Cancel") { self.pin = nil }
                        .buttonStyle(SecondaryButtonStyle())
                }
            } else {
                if primary {
                    Button(action: start) { Text(busy ? "Opening Plex…" : label) }
                        .buttonStyle(PrimaryButtonStyle())
                        .disabled(busy)
                } else {
                    Button(action: start) { Text(busy ? "Opening Plex…" : label) }
                        .buttonStyle(SecondaryButtonStyle())
                        .disabled(busy)
                }
                if let problem {
                    Text(problem)
                        .bodyText(Metrics.pick(13, tv: 22))
                        .foregroundStyle(Color(red: 1, green: 0.82, blue: 0.81))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .task(id: pin?.code) { await poll() }
    }

    private func start() {
        guard let client = app.client else { return }
        busy = true
        problem = nil
        Task {
            defer { busy = false }
            do {
                let p = try await client.plexLinkStart(short: Metrics.isTV)
                pin = p
                if !Metrics.isTV, let url = URL(string: p.url) { openURL(url) }
            } catch {
                problem = "Couldn’t reach plex.tv. Check the server is online and try again."
            }
        }
    }

    private func poll() async {
        guard pin != nil, let client = app.client else { return }
        while !Task.isCancelled, pin != nil {
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            if Task.isCancelled { return }
            guard let r = try? await client.plexLinkPoll() else { continue }
            if r.status == "linked" {
                pin = nil
                onLinked(r.username)
                return
            }
            if r.status == "expired" {
                pin = nil
                problem = "That sign-in timed out. Try linking again."
                return
            }
        }
    }
}

/// Settings › Plex watch history.
struct PlexSettingsRows: View {
    @Environment(AppModel.self) private var app
    @State private var status: PlexWatchStatus?

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            if let s = status, s.linked {
                Text("Linked\(s.username.map { " as \($0)" } ?? ""). Watched and in-progress titles come across from Plex, and what you finish here is marked watched on Plex.")
                    .bodyText(Metrics.pick(13, tv: 22))
                    .foregroundStyle(Palette.muted)
                    .fixedSize(horizontal: false, vertical: true)
                if let e = s.error {
                    Text(e).bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.soft)
                }
                Toggle(isOn: Binding(get: { s.sendToPlex ?? true }, set: { v in
                    Task {
                        try? await app.client?.plexWatchPrefs(sendToPlex: v)
                        await load()
                    }
                })) {
                    Text("Mark what I finish here as watched on Plex")
                }
                .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
                HStack(spacing: 12) {
                    Button(s.syncing == true ? "Syncing…" : "Sync now") {
                        Task {
                            try? await app.client?.plexSyncNow()
                            await load()
                        }
                    }
                    .buttonStyle(SecondaryButtonStyle())
                    .disabled(s.syncing == true)
                    Button("Unlink") {
                        Task {
                            try? await app.client?.plexUnlink()
                            await load()
                        }
                    }
                    .buttonStyle(SecondaryButtonStyle())
                }
            } else {
                Text("Bring in what \(app.profile?.name ?? "this profile") watched on Plex, and keep marking things watched on Plex as you watch here.")
                    .bodyText(Metrics.pick(13, tv: 22))
                    .foregroundStyle(Palette.muted)
                    .fixedSize(horizontal: false, vertical: true)
                PlexLinkView { _ in Task { await load() } }
            }
        }
        .task { await load() }
    }

    private func load() async {
        status = try? await app.client?.plexWatchStatus()
    }
}
