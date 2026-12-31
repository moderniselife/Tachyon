import SwiftUI
import TachyonKit
#if os(iOS) || os(tvOS)
import AVFAudio
#endif

struct SettingsView: View {
    @Environment(AppModel.self) private var app
    @State private var status = Loadable<ServerStatus>()
    @State private var confirmSignOut = false
    @State private var dubOffer: DubLanguages?
    /// What the audio output takes now, for the Automatic note; refreshed when the route changes.
    @State private var outputChannels = AudioOutput.maximumChannels()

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
                            Text("Bring quiet titles up and loud ones down to a common level.").foregroundStyle(Palette.muted)
                        }
                    }
                    .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
                    VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
                        Text("Keep surround sound")
                            .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
                        HStack(spacing: Metrics.pick(10, tv: 20)) {
                            ForEach([(nil, "Automatic"), (true, "On"), (false, "Off")] as [(Bool?, String)], id: \.1) { choice, label in
                                Button { app.setKeepSurround(choice) } label: { Chip(label: label, selected: app.keepSurround == choice) }
                                    .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                                    .accessibilityAddTraits(app.keepSurround == choice ? [.isButton, .isSelected] : [.isButton])
                            }
                        }
                        Text(SurroundChoice.note(setting: app.keepSurround, outputChannels: outputChannels)).foregroundStyle(Palette.muted)
                            .bodyText(Metrics.pick(13, tv: 22), style: .subheadline)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    StillWatchingRows()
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

                group("Streaming") { StreamQualityRow() }

                group("Subtitles") { SubtitleSettingsRows() }

                if let offer = dubOffer, offer.offered {
                    group("AI dubbing") { DubSettingsRows(offer: offer) }
                }

                #if os(iOS)
                group("Downloads") { DownloadSettingsRows() }
                #endif

                group("Your taste") {
                    Text("The genres, shows and movies \(app.profile?.name ?? "this profile") loves. Discover on the Search page is built from them, on every device.")
                        .bodyText(Metrics.pick(13, tv: 22))
                        .foregroundStyle(Palette.muted)
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Change your picks") { app.editTaste() }
                        .buttonStyle(SecondaryButtonStyle())
                }

                group("Hide categories") { HideCategoriesRows() }

                group("Plex watch history") { PlexSettingsRows() }

                group("Watch history from other services") { HistoryImportRows() }

                if app.youtubeStatus?.visible == true {
                    group("YouTube") { YouTubeSignInRows() }
                }

                group("Email") { EmailSettingsRows() }

                #if !os(tvOS)
                group("Sign in a TV") { PairPhoneRows() }
                #endif

                group("Connection test") {
                    Text("See how good your connection to Tachyon is. If you have watched something, it also tests the link from Tachyon to where that title is stored (a disk, a cloud drive or a debrid service) and tells you which one is the slow part.")
                        .bodyText(Metrics.pick(13, tv: 22))
                        .foregroundStyle(Palette.muted)
                        .fixedSize(horizontal: false, vertical: true)
                    ConnectionTestRows(useLastPlayed: true)
                }

                group("Discord") { DiscordRows() }

                group("Profile") {
                    row("Watching as", value: app.profile?.name ?? "")
                    if app.profiles.count > 1 {
                        Button("Switch profile") { app.switchProfile() }
                            .buttonStyle(SecondaryButtonStyle())
                    }
                    Button("Switch server") { app.showServers = true }
                        .buttonStyle(SecondaryButtonStyle())
                    EditProfileRow()
                    OpensInRow()
                    GrownUpsRow()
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
                        Text(e).bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                    }
                    Button("Add another server") { app.changeServer() }
                        .buttonStyle(SecondaryButtonStyle())
                }

                #if os(iOS)
                group("CarPlay") { CarPlaySettingsRows() }
                #endif

                #if os(tvOS)
                group("Top shelf") {
                    Button {} label: {
                        Text(TopShelfStore.loadReport() ?? "Not run yet: go to the Home screen with Tachyon in the top row.")
                            .bodyText(22).foregroundStyle(Palette.soft).frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.vertical, 6).padding(.horizontal, 4)
                    }
                    .buttonStyle(FocusRingStyle(radius: 14, scale: 0.94))
                    Button("Refresh the top shelf") { app.syncTopShelf() }
                        .buttonStyle(SecondaryButtonStyle())
                }
                #endif

                group("Account") {
                    Button("Clear image cache") { ImageCache.shared.clear() }
                        .buttonStyle(SecondaryButtonStyle())
                    Button("Sign out") { app.signOut() }
                        .buttonStyle(SecondaryButtonStyle())
                }

                #if !os(tvOS)
                group("Diagnostics") {
                    Text("Tachyon keeps a small log on this device while a video plays: memory, temperature and how the stream is playing. No titles, names or addresses. It is added to problem reports, and you can send it by hand.")
                        .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                        .foregroundStyle(Palette.muted)
                    ShareLink(item: DiagnosticsReport(), preview: SharePreview("Tachyon diagnostics")) {
                        Text("Share diagnostics")
                    }
                    .buttonStyle(SecondaryButtonStyle())
                }
                #endif

                Text("Tachyon for Apple \u{00B7} \(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "1.0") (build \(Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"))")
                    .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                    .foregroundStyle(Palette.muted)
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, Metrics.pick(12, tv: 24))
            // Left-aligned like every other page; on a TV a readable measure, not a thin centred strip.
            .frame(maxWidth: Metrics.isTV ? 1500 : .infinity, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .ambientPage()
        .task { await status.run(app: app) { try await $0.status() } }
        #if os(iOS) || os(tvOS)
        .onReceive(NotificationCenter.default.publisher(for: AVAudioSession.routeChangeNotification)) { _ in
            outputChannels = AudioOutput.maximumChannels()
        }
        #endif
        .task {
            // hidden unless the server has dubbing on and this profile may use it
            guard let client = app.client, await client.dubbingOn(), let offer = try? await client.dubLanguages() else { return }
            dubOffer = offer
        }
    }

    @ViewBuilder
    private func group<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 18)) {
            Text(title)
                .bodyText(Metrics.pick(14, tv: 24), weight: 600, style: .subheadline)
                .foregroundStyle(Palette.muted)
                .accessibilityAddTraits(.isHeader)
            VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 16)) {
                content()
            }
            .padding(Metrics.pick(14, tv: 24))
            .frame(maxWidth: .infinity, alignment: .leading)
            .glassSurface(shape: RoundedRectangle(cornerRadius: Radius.panel, style: .continuous), weight: .thick)
        }
    }

    @ViewBuilder
    private func row(_ key: String, value: String) -> some View {
        let line = HStack {
            Text(key).foregroundStyle(Palette.muted)
            Spacer(minLength: 12)
            Text(value).foregroundStyle(Palette.text).lineLimit(1).truncationMode(.middle)
        }
        .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
        .accessibilityElement(children: .combine)
        #if os(tvOS)
        // The remote only moves between things that take focus, and the page scrolls only to
        // them: information rows take focus too, so all of Settings can be reached and read.
        Button {} label: { line.padding(.vertical, 6).padding(.horizontal, 4) }
            .buttonStyle(FocusRingStyle(radius: 14, scale: 0.94))
        #else
        line
        #endif
    }
}

#if os(iOS)
/// Settings › CarPlay: the video switch being tried out, and what happened in the car.
private struct CarPlaySettingsRows: View {
    @AppStorage(CarPlayLog.videoKey) private var video = false
    @State private var lines: [String] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Toggle(isOn: $video) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Show films and Live TV as video")
                    Text("For cars with video while parked. Off, they play as sound. Reconnect to the car after changing it.")
                        .bodyText(12).foregroundStyle(Palette.muted)
                }
            }
            .bodyText(14, style: .subheadline)
            Text("Recent CarPlay events").bodyText(13).foregroundStyle(Palette.soft)
            if lines.isEmpty {
                Text("Nothing yet: connect to the car and try something.").bodyText(12).foregroundStyle(Palette.muted)
            } else {
                ForEach(Array(lines.reversed().enumerated()), id: \.offset) { _, l in
                    Text(l).font(.system(size: 11, design: .monospaced)).foregroundStyle(Palette.soft)
                        .fixedSize(horizontal: false, vertical: true)
                }
                HStack {
                    Button("Refresh") { lines = CarPlayLog.lines }.buttonStyle(SecondaryButtonStyle())
                    Button("Clear") { CarPlayLog.clear(); lines = [] }.buttonStyle(SecondaryButtonStyle())
                }
            }
        }
        .onAppear { lines = CarPlayLog.lines }
    }
}
#endif

/// Settings › Playback › "Ask if I'm still watching": on unless switched off, after 3 episodes in a row unless another number is picked.
private struct StillWatchingRows: View {
    @AppStorage(StillWatching.askKey) private var ask = true
    @AppStorage(StillWatching.limitKey) private var limit = StillWatching.defaultLimit

    var body: some View {
        Toggle(isOn: $ask) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Ask if I'm still watching")
                Text("After several episodes in a row start by themselves with no button pressed, wait for an answer instead of playing the next one.").foregroundStyle(Palette.muted)
            }
        }
        .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
        if ask {
            Picker(selection: Binding(get: { StillWatching.valid(limit) }, set: { limit = $0 })) {
                ForEach(StillWatching.choices, id: \.self) { n in Text("\(n) episodes").tag(n) }
            } label: {
                Text("Ask after this many episodes in a row")
            }
            .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
        }
    }
}

/// Settings › Streaming quality: Auto plays the best version; the others cap bitrate and height.
private struct StreamQualityRow: View {
    @AppStorage(StreamQuality.key) private var raw = StreamQuality.auto.rawValue

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Picker(selection: $raw) {
                ForEach(StreamQuality.allCases) { q in Text(q.title).tag(q.rawValue) }
            } label: {
                Text("Streaming quality")
            }
            Text((StreamQuality(rawValue: raw) ?? .auto).detail).foregroundStyle(Palette.muted)
        }
        .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
    }
}

/// The profile's subtitle language and "always show subtitles" (fetched from OpenSubtitles when a
/// file has none). Saved on the server, so it follows the profile to every device.
private struct SubtitleSettingsRows: View {
    @Environment(AppModel.self) private var app
    @State private var language = ""
    @State private var always = false
    @State private var loaded = false
    @State private var error: String?

    var body: some View {
        Group {
            Picker(selection: Binding(get: { language }, set: { v in language = v; save(language: v) })) {
                Text("No preference").tag("")
                ForEach(SubtitleLogic.options(including: language.isEmpty ? "en" : language), id: \.code) { l in
                    Text(l.name).tag(l.code)
                }
            } label: {
                Text("Subtitle language")
            }
            .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
            Toggle(isOn: Binding(get: { always }, set: { v in always = v; save(always: v) })) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Always show subtitles")
                    Text(language.isEmpty
                         ? "Pick a language first."
                         : "On for everything in \(SubtitleLogic.languageName(language)). When a file has none, Tachyon downloads them as it starts.")
                        .foregroundStyle(Palette.muted)
                }
            }
            .disabled(language.isEmpty || !loaded)
            .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
            if let error {
                Text(error).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.wait)
            }
        }
        .task { await load() }
    }

    private func load() async {
        guard let client = app.client, let p = try? await client.subtitlePreferences() else { return }
        language = p.subtitleLanguage ?? ""
        always = p.autoSubtitles ?? false
        loaded = true
    }

    private func save(language: String? = nil, always: Bool? = nil) {
        guard let client = app.client else { return }
        Task {
            do {
                let p = try await client.setSubtitlePreferences(language: language, always: always)
                self.language = p.subtitleLanguage ?? ""
                self.always = p.autoSubtitles ?? false
                error = nil
            } catch {
                self.error = "Couldn't save that."
            }
        }
    }
}

/// The profile's dub language (what plays by itself, when a title isn't already in it) and how the
/// dub is mixed. Saved on the server, so it follows the profile to every device.
private struct DubSettingsRows: View {
    @Environment(AppModel.self) private var app
    let offer: DubLanguages
    @State private var language: String
    @State private var mix: String
    @State private var error: String?

    init(offer: DubLanguages) {
        self.offer = offer
        _language = State(initialValue: offer.preferredLanguage ?? "")
        _mix = State(initialValue: offer.preferredMix ?? "duck")
    }

    var body: some View {
        Group {
            Picker(selection: Binding(get: { language }, set: { v in language = v; save(language: v) })) {
                Text("No dub").tag("")
                ForEach(offer.languages) { l in
                    Text(l.name).tag(l.code)
                }
            } label: {
                Text("Dub language")
            }
            .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
            Picker(selection: Binding(get: { mix }, set: { v in mix = v; save(mix: v) })) {
                ForEach(offer.mixes) { m in
                    Text(m.name).tag(m.id)
                }
            } label: {
                Text("Dub sound")
            }
            .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
            Text(language.isEmpty
                 ? "Pick a language and Tachyon speaks titles in it, made by AI while you watch. You can also pick one from the player's audio menu."
                 : "Titles play with an AI voice in \(DubLogic.name(of: language, in: offer.languages)) unless they are already in it. In the player, choose Original sound to hear the film as it is. The first seconds can take a little while to prepare.")
                .bodyText(Metrics.pick(13, tv: 20), style: .footnote)
                .foregroundStyle(Palette.muted)
            if let error {
                Text(error).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.wait)
            }
        }
    }

    private func save(language: String? = nil, mix: String? = nil) {
        guard let client = app.client else { return }
        Task {
            do {
                let p = try await client.setDubPreferences(language: language, mix: mix)
                self.language = p.dubLanguage ?? ""
                self.mix = p.dubMix ?? self.mix
                error = nil
            } catch {
                self.error = "Couldn't save that."
            }
        }
    }
}

/// Settings > Discord: get a code to send to the Tachyon helper on Discord, which links this
/// account so it can look up what went wrong when you report something; unlink any time.
private struct DiscordRows: View {
    @Environment(AppModel.self) private var app
    @State private var status: DiscordStatus?
    @State private var code: DiscordCode?
    @State private var error: String?
    @State private var watch: Task<Void, Never>?

    var body: some View {
        Group {
            if status?.linked == true {
                note("Linked. When you report a problem on Discord, the Tachyon helper can see your devices, what you played and how it went, and your reports, so it doesn't have to ask.")
                Button("Unlink Discord") { unlink() }.buttonStyle(SecondaryButtonStyle())
            } else if let code {
                Text(code.code)
                    .font(.system(size: Metrics.pick(34, tv: 56), weight: .semibold, design: .monospaced))
                    .tracking(6)
                    .foregroundStyle(Palette.text)
                    .accessibilityLabel("Code \(code.code.map(String.init).joined(separator: " "))")
                note(code.hint.replacingOccurrences(of: "CODE", with: code.code) + " The code works for ten minutes; this shows when it's linked.")
                Button("Cancel") { watch?.cancel(); self.code = nil }.buttonStyle(SecondaryButtonStyle())
            } else {
                note("Link your Discord account so the Tachyon helper on Discord can look up your devices, plays and reports when you ask it for help. You can unlink any time.")
                Button("Link Discord") { start() }.buttonStyle(PrimaryButtonStyle())
                if let error {
                    Text(error).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.wait)
                }
            }
        }
        .task { status = try? await app.client?.discordStatus() }
        .onDisappear { watch?.cancel() }
    }

    private func note(_ s: String) -> some View {
        Text(s)
            .bodyText(Metrics.pick(13, tv: 22))
            .foregroundStyle(Palette.muted)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func start() {
        guard let client = app.client else { return }
        error = nil
        Task {
            do {
                let c = try await client.discordCode()
                code = c
                watch?.cancel()
                // watch for the link while the code shows (ten minutes)
                watch = Task {
                    for _ in 0..<150 {
                        try? await Task.sleep(for: .seconds(4))
                        if Task.isCancelled { return }
                        if let s = try? await client.discordStatus(), s.linked {
                            status = s
                            code = nil
                            return
                        }
                    }
                    code = nil
                }
            } catch {
                self.error = "Couldn't get a code. Try again."
            }
        }
    }

    private func unlink() {
        guard let client = app.client else { return }
        Task {
            if (try? await client.discordUnlink()) != nil {
                status = try? await client.discordStatus()
            }
        }
    }
}

/// "When Tachyon opens": ask who's watching, carry on as the last profile (this device), or open
/// as one profile (every app on the account; a PIN still asks).
private struct OpensInRow: View {
    @Environment(AppModel.self) private var app
    @State private var message: String?

    private var choice: String {
        if let d = app.profiles.first(where: { $0.isDefault == true }) { return d.id }
        return app.askProfileOnLaunch ? "ask" : "last"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Picker(selection: Binding(get: { choice }, set: { pick($0) })) {
                Text("Ask who's watching").tag("ask")
                Text("Carry on as the last profile").tag("last")
                ForEach(app.profiles) { p in Text("Open as \(p.name)").tag(p.id) }
            } label: {
                Text("When Tachyon opens")
            }
            .disabled(app.profile?.maxRating != nil)
            Text(message ?? "Open as a profile is for every app on this account; the other two are for this device.")
                .foregroundStyle(Palette.muted)
        }
        .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
    }

    private func pick(_ v: String) {
        message = nil
        Task {
            if v == "ask" || v == "last" {
                app.setAskProfileOnLaunch(v == "ask")
                if app.profiles.contains(where: { $0.isDefault == true }) { message = await app.setDefaultProfile(nil) }
            } else {
                message = await app.setDefaultProfile(v)
                if message == nil, app.profiles.first(where: { $0.id == v })?.needsPin == true {
                    message = "That profile has a PIN, so Tachyon still asks for it."
                }
            }
        }
    }
}

/// "Grown-ups only": for a profile the kids watch on sometimes.
private struct GrownUpsRow: View {
    @Environment(AppModel.self) private var app
    @State private var on = false
    @State private var loaded = false
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Toggle(isOn: Binding(get: { on }, set: { v in on = v; save(v) })) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Grown-ups only")
                    Text("The kids' cartoons in this profile's history stop counting, and no children's titles are suggested here.")
                        .foregroundStyle(Palette.muted)
                }
            }
            .disabled(!loaded)
            if let error {
                Text(error).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.wait)
            }
        }
        .bodyText(Metrics.pick(14, tv: 26), style: .subheadline)
        .task {
            guard let client = app.client, let p = try? await client.subtitlePreferences() else { return }
            on = p.noKids ?? false
            loaded = true
        }
    }

    private func save(_ v: Bool) {
        error = nil
        Task {
            guard let client = app.client else { return }
            do {
                _ = try await client.setNoKids(v)
                app.refreshToken &+= 1
            } catch {
                self.error = error.localizedDescription
                on = !v
            }
        }
    }
}

/// "Edit profile": rename one of the account's profiles (the first is named after the sign-in).
private struct EditProfileRow: View {
    @Environment(AppModel.self) private var app
    @State private var renaming: Profile?

    var body: some View {
        Menu {
            ForEach(app.profiles) { p in
                // a profile with a rating limit renames only itself (the server refuses the rest)
                if app.profile?.maxRating == nil || p.id == app.profile?.id {
                    Button(p.name) { renaming = p }
                }
            }
        } label: {
            Label("Edit profile", systemImage: "pencil")
        }
        .buttonStyle(SecondaryButtonStyle())
        .sheet(item: $renaming) { p in
            RenameProfileSheet(profile: p) { name, color, icon in await app.editProfile(p.id, name: name, color: color, icon: icon) }
        }
    }
}
