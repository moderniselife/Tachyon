import SwiftUI
import TachyonKit

struct Wordmark: View {
    @Environment(\.accent) private var accent

    var body: some View {
        HStack(spacing: 12) {
            Canvas { ctx, size in
                let s = size.width / 34
                var circle = Path()
                circle.addEllipse(in: CGRect(x: 17 * s, y: 10 * s, width: 14 * s, height: 14 * s))
                ctx.fill(circle, with: .color(accent))
                for (y, x0) in [(17.0, 2.0), (11.0, 6.0), (23.0, 6.0)] {
                    var line = Path()
                    line.move(to: CGPoint(x: CGFloat(x0) * s, y: CGFloat(y) * s))
                    line.addLine(to: CGPoint(x: 16 * s, y: CGFloat(y) * s))
                    ctx.stroke(line, with: .color(accent), style: StrokeStyle(lineWidth: 2 * s, lineCap: .round))
                }
            }
            .frame(width: Metrics.pick(30, tv: 44), height: Metrics.pick(30, tv: 44))
            Text("Tachyon")
                .display(Metrics.pick(22, tv: 34), weight: 700)
                .foregroundStyle(Palette.text)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Tachyon")
    }
}

struct Field: View {
    let title: String
    @Binding var text: String
    var secure = false
    var url = false

    var body: some View {
        Group {
            if secure {
                SecureField(title, text: $text)
            } else {
                TextField(title, text: $text)
            }
        }
        .bodyText(Metrics.pick(17, tv: 28))
        .foregroundStyle(Palette.text)
        #if os(iOS)
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
        .keyboardType(url ? .URL : .default)
        #endif
        .padding(.horizontal, Metrics.pick(16, tv: 28))
        .padding(.vertical, Metrics.pick(14, tv: 22))
        .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 22), style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Metrics.pick(14, tv: 22), style: .continuous).strokeBorder(Color.white.opacity(0.16)))
        .accessibilityLabel(title)
    }
}

/// The library's posters behind the sign-in screens: columns of them, every other one staggered,
/// each column with different posters so nothing repeats side by side.
struct PosterWall: View {
    let posters: [URL]
    /// Blurred and dimmed behind a card (iPad, Mac, TV); sharp across the top on a phone.
    var blurred: Bool

    private var columns: Int { Metrics.isTV ? 10 : (blurred ? 9 : 5) }
    private var gap: CGFloat { Metrics.pick(10, pad: 18, tv: 26) }

    var body: some View {
        GeometryReader { geo in
            HStack(alignment: .top, spacing: gap) {
                ForEach(0..<columns, id: \.self) { c in
                    VStack(spacing: gap) {
                        ForEach(0..<4, id: \.self) { r in
                            poster(posters.isEmpty ? nil : posters[(c * 4 + r) * 7 % posters.count])
                        }
                    }
                    .offset(y: c % 2 == 0 ? -Metrics.pick(60, pad: 90, tv: 120) : Metrics.pick(20, pad: 30, tv: 40))
                }
            }
            .frame(width: geo.size.width + 48)
            .offset(x: -24)
        }
        .blur(radius: blurred ? Metrics.pick(26, tv: 40) : 0)
        .saturation(1.4)
        .opacity(blurred ? 0.6 : 1)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func poster(_ url: URL?) -> some View {
        Color.white.opacity(0.05)
            .aspectRatio(2 / 3, contentMode: .fit)
            .overlay {
                if let url {
                    AsyncImage(url: url) { phase in
                        if let image = phase.image { image.resizable().scaledToFill() }
                    }
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: Metrics.pick(10, pad: 14, tv: 18), style: .continuous))
    }
}

/// A sign-in or setup screen: the poster wall and one glass card. On a phone the posters run sharp
/// across the top and the form sits under them.
struct OnboardingFrame<Content: View>: View {
    @Environment(AppModel.self) private var app
    let heading: String
    let subheading: String
    @ViewBuilder var content: Content
    @State private var posters: [URL] = []

    private var phone: Bool { !Metrics.isTV && !Metrics.isPad }

    var body: some View {
        ZStack {
            Palette.night.ignoresSafeArea()
            if phone {
                VStack(spacing: 0) {
                    PosterWall(posters: posters, blurred: false)
                        .frame(height: 440)
                        .clipped()
                    Spacer(minLength: 0)
                }
                .ignoresSafeArea()
                LinearGradient(stops: [.init(color: Palette.night.opacity(0.2), location: 0), .init(color: Palette.night.opacity(0.6), location: 0.32),
                                       .init(color: Palette.night, location: 0.55)], startPoint: .top, endPoint: .bottom)
                    .ignoresSafeArea()
            } else {
                PosterWall(posters: posters, blurred: true).ignoresSafeArea()
                RadialGradient(colors: [Palette.night.opacity(0.35), Palette.night.opacity(0.86)], center: .center, startRadius: 0,
                               endRadius: Metrics.pick(700, tv: 1300))
                    .ignoresSafeArea()
            }
            ScrollView {
                VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 30)) {
                    Wordmark().padding(.bottom, Metrics.pick(4, tv: 10))
                    Text(heading)
                        .display(Metrics.pick(32, tv: 72), weight: 600, scaled: true)
                        .foregroundStyle(Palette.text)
                        .accessibilityAddTraits(.isHeader)
                    Text(subheading)
                        .bodyText(Metrics.pick(15, tv: 26))
                        .foregroundStyle(Palette.muted)
                        .fixedSize(horizontal: false, vertical: true)
                    content
                }
                .padding(Metrics.pick(phone ? 24 : 40, tv: 64))
                .frame(maxWidth: Metrics.isTV ? 820 : (phone ? .infinity : 460), alignment: .leading)
                .background {
                    if !phone {
                        RoundedRectangle(cornerRadius: Metrics.pick(32, tv: 44), style: .continuous)
                            .fill(Palette.night.opacity(0.55))
                            .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Metrics.pick(32, tv: 44), style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: Metrics.pick(32, tv: 44), style: .continuous).strokeBorder(Color.white.opacity(0.12)))
                    }
                }
                .frame(maxWidth: .infinity, minHeight: 0)
                .padding(.top, phone ? 300 : Metrics.pick(48, tv: 96))
                .padding(.bottom, Metrics.pick(24, tv: 60))
            }
            .scrollBounceBehavior(.basedOnSize)
        }
        .preferredColorScheme(.dark)
        .task(id: app.client?.baseURL) {
            if let client = app.client { posters = await client.backdropPosters() }
        }
    }
}

/// An error under a form: a red-tinted box with an icon, wrapping onto as many lines as it needs.
struct ErrorBox: View {
    let message: String

    var body: some View {
        HStack(alignment: .top, spacing: Metrics.pick(10, tv: 18)) {
            Image(systemName: "exclamationmark.circle")
                .font(.system(size: Metrics.pick(17, tv: 30)))
                .foregroundStyle(Color(hex: "#FF8A80"))
            Text(message)
                .bodyText(Metrics.pick(14, tv: 24))
                .foregroundStyle(Color(hex: "#FFD2CE"))
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(Metrics.pick(14, tv: 24))
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(hex: "#FF453A").opacity(0.12), in: RoundedRectangle(cornerRadius: Metrics.pick(16, tv: 24), style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Metrics.pick(16, tv: 24), style: .continuous).strokeBorder(Color(hex: "#FF453A").opacity(0.35)))
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Error: \(message)")
    }
}

struct ServerEntryView: View {
    @Environment(AppModel.self) private var app
    @State private var text = ""
    @State private var finder = ServerFinder()
    @State private var noInvite = false

    var body: some View {
        OnboardingFrame(heading: "Connect to your server", subheading: "Pick your server if it is listed, or type the address you open Tachyon at in a browser. A bare address like 192.168.1.20 uses port 8790.") {
            if finder.scanning || !finder.found.isEmpty {
                Text(finder.found.isEmpty ? "Looking for servers on your network\u{2026}" : "Servers on your network")
                    .bodyText(Metrics.pick(14, tv: 24), weight: 600, style: .subheadline)
                    .foregroundStyle(Palette.ink2)
                ForEach(finder.found) { s in
                    Button {
                        text = s.url
                        Task { await app.connect(s.url) }
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(s.name).bodyText(Metrics.pick(17, tv: 28), weight: 600, style: .headline)
                                .foregroundStyle(Palette.text)
                            Text(s.url.replacingOccurrences(of: "http://", with: ""))
                                .bodyText(Metrics.pick(13, tv: 22), style: .caption1)
                                .foregroundStyle(Palette.ink2)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 14).padding(.vertical, 10)
                        .background(Palette.fill, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }
                    .buttonStyle(FocusRingStyle(radius: 12))
                    .disabled(app.busy)
                }
            }
            Field(title: "Server address", text: $text, url: true)
                .onAppear { if text.isEmpty { text = app.serverText } }
                .task { finder.scan() }
                .onDisappear { finder.stop() }
            if let e = app.errorMessage { ErrorBox(message: e) }
            Button {
                Task { await app.connect(text) }
            } label: {
                HStack {
                    if app.busy { ProgressView().tint(Palette.bg) }
                    Text("Connect")
                }
            }
            .buttonStyle(PrimaryButtonStyle())
            .disabled(app.busy || text.trimmingCharacters(in: .whitespaces).isEmpty)
            if app.knownServers.count > 0 {
                Text("Your servers").bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                ForEach(app.knownServers, id: \.self) { url in
                    Button { Task { await app.switchServer(to: url) } } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(ServerList.label(url)).bodyText(Metrics.pick(16, tv: 26), weight: 600)
                            Text(app.isSignedIn(to: url) ? "Signed in" : "Not signed in")
                                .bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .buttonStyle(SecondaryButtonStyle())
                }
            }
            if !finder.scanning {
                Button("Search the network again") { finder.scan() }
                    .buttonStyle(SecondaryButtonStyle())
            }
            #if !os(tvOS)
            // Someone sent an invite link and the app was installed from it. The clipboard is read only after the tap,
            // so iOS shows its paste prompt only then. (Apple TV has no clipboard.)
            Text("Got an invite link?").bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
            Button("Use the invite you copied") {
                #if os(macOS)
                let copied = NSPasteboard.general.string(forType: .string)
                #else
                let copied = UIPasteboard.general.string
                #endif
                if let invite = InviteLink.parse(copied) { app.pendingInvite = invite; noInvite = false } else { noInvite = true }
            }
            .buttonStyle(SecondaryButtonStyle())
            if noInvite {
                Text("There's no Tachyon invite on the clipboard. Open the link you were sent, or copy it first.")
                    .bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
            }
            #endif
        }
    }
}

struct LoginView: View {
    @Environment(AppModel.self) private var app
    @State private var username = ""
    @State private var password = ""
    @State private var code = ""

    var body: some View {
        OnboardingFrame(
            heading: app.setupNeeded ? "Create your account" : "Sign in",
            subheading: app.setupNeeded
                ? "This server is new. Choose an admin username and a password of at least 10 characters."
                : app.needsTwoFactorCode
                    ? "Enter the code from your authenticator app, or one of your recovery codes."
                    : "to \(app.serverDisplay)"
        ) {
            Field(title: "Username", text: $username)
                .onChange(of: username) { _, _ in app.needsTwoFactorCode = false; code = "" }
            Field(title: "Password", text: $password, secure: true)
            if app.needsTwoFactorCode && !app.setupNeeded {
                Field(title: "Code", text: $code)
                    #if os(iOS)
                    .textContentType(.oneTimeCode)
                    #endif
            }
            if let e = app.errorMessage { ErrorBox(message: e) }
            Button {
                Task {
                    if app.setupNeeded {
                        await app.createAdmin(username: username, password: password)
                    } else {
                        await app.signIn(username: username, password: password, code: code)
                    }
                }
            } label: {
                HStack {
                    if app.busy { ProgressView().tint(Palette.bg) }
                    Text(app.setupNeeded ? "Create account" : "Sign in")
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(PrimaryButtonStyle())
            .disabled(app.busy || username.isEmpty || password.isEmpty || (app.needsTwoFactorCode && code.isEmpty))
            if !app.setupNeeded {
                Text("Forgot your password? The person who runs this server can reset it from Settings.")
                    .bodyText(Metrics.pick(13, tv: 22))
                    .foregroundStyle(Palette.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !app.setupNeeded {
                EmailLinkSection(pairCode: Metrics.isTV ? app.tvPairCode : nil)
                PairTVSection()
            }
            Button("Use a different server") { app.changeServer() }
                .buttonStyle(SecondaryButtonStyle())
        }
    }
}

/// Numeric PIN pad for a PIN-protected profile (4 to 8 digits). Works with touch and the Siri Remote.
struct PinPadView: View {
    @Environment(AppModel.self) private var app
    let profile: Profile
    let onCancel: () -> Void
    @State private var pin = PinEntry()
    @State private var error: String?
    @State private var busy = false

    var body: some View {
        PinKeypad(
            title: "Enter PIN for \(profile.name)",
            avatarName: profile.name,
            avatarColor: profile.color,
            avatarIcon: profile.icon,
            count: pin.count,
            error: error,
            canSubmit: pin.canSubmit && !busy,
            confirmLabel: "Unlock",
            onDigit: { ch in pin.append(ch); error = nil },
            onDelete: { pin.deleteLast(); error = nil },
            onSubmit: { Task { await submit() } },
            onCancel: onCancel
        )
    }

    private func submit() async {
        guard pin.canSubmit, !busy else { return }
        busy = true
        let message = await app.unlock(profile, pin: pin.digits)
        busy = false
        if let message {
            error = message
            pin.clear()
        }
    }
}

/// The keypad itself: shared by profile unlock and by Settings -> Profiles (set, change, remove a PIN).
/// Every key is a focusable button, so the Siri Remote and the D-pad work.
struct PinKeypad: View {
    @Environment(AppModel.self) private var app
    let title: String
    let avatarName: String
    let avatarColor: String?
    /// An emoji instead of the first letter, when the profile picked one.
    var avatarIcon: String?
    let count: Int
    let error: String?
    let canSubmit: Bool
    let confirmLabel: String
    let onDigit: (Character) -> Void
    let onDelete: () -> Void
    let onSubmit: () -> Void
    let onCancel: () -> Void

    private let keys: [[String]] = [["1", "2", "3"], ["4", "5", "6"], ["7", "8", "9"]]

    private var keySize: CGFloat { Metrics.pick(64, pad: 72, tv: 100) }

    var body: some View {
        VStack(spacing: Metrics.pick(18, tv: 28)) {
            Text(avatarIcon.flatMap { $0.isEmpty ? nil : $0 } ?? String(avatarName.prefix(1)).uppercased())
                .display(Metrics.pick(34, tv: 64), weight: 700)
                .foregroundStyle(Palette.bg)
                .frame(width: Metrics.pick(72, tv: 130), height: Metrics.pick(72, tv: 130))
                .background(Color(hex: avatarColor ?? app.accent.hex), in: Circle())
                .accessibilityHidden(true)
            Text(title)
                .display(Metrics.pick(22, tv: 40), weight: 700, scaled: true)
                .foregroundStyle(Palette.text)
                .multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader)
            dots
            Text(error ?? " ")
                .bodyText(Metrics.pick(14, tv: 22))
                .foregroundStyle(Color(hex: "#F87171"))
                .multilineTextAlignment(.center)
                .frame(maxWidth: Metrics.pick(320, tv: 700))
                .accessibilityHidden(error == nil)
            VStack(spacing: Metrics.pick(12, tv: 18)) {
                ForEach(keys, id: \.self) { row in
                    HStack(spacing: Metrics.pick(12, tv: 18)) {
                        ForEach(row, id: \.self) { key in digit(key) }
                    }
                }
                HStack(spacing: Metrics.pick(12, tv: 18)) {
                    Button { onDelete() } label: {
                        Image(systemName: "delete.left").frame(width: keySize, height: keySize)
                    }
                    .buttonStyle(KeyStyle())
                    .accessibilityLabel("Delete")
                    digit("0")
                    Button { onSubmit() } label: {
                        Image(systemName: "checkmark").frame(width: keySize, height: keySize)
                    }
                    .buttonStyle(KeyStyle())
                    .disabled(!canSubmit)
                    .accessibilityLabel(confirmLabel)
                }
            }
            Button("Cancel", action: onCancel)
                .buttonStyle(SecondaryButtonStyle())
        }
        .padding(Metrics.pick(24, tv: 60))
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.bg)
    }

    private var dots: some View {
        HStack(spacing: 12) {
            ForEach(0..<max(PinEntry.minLength, count), id: \.self) { i in
                Circle()
                    .fill(i < count ? Palette.text : Color.clear)
                    .overlay(Circle().strokeBorder(Palette.muted, lineWidth: 1.5))
                    .frame(width: Metrics.pick(14, tv: 22), height: Metrics.pick(14, tv: 22))
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(count) digits entered")
    }

    private func digit(_ key: String) -> some View {
        Button {
            if let ch = key.first { onDigit(ch) }
        } label: {
            Text(key).display(Metrics.pick(26, tv: 40), weight: 600).frame(width: keySize, height: keySize)
        }
        .buttonStyle(KeyStyle())
        .accessibilityLabel(key)
    }
}

private struct KeyStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Inner(configuration: configuration)
    }

    private struct Inner: View {
        let configuration: ButtonStyleConfiguration
        @Environment(\.isFocused) private var isFocused
        @Environment(\.isEnabled) private var isEnabled
        @Environment(\.accent) private var accent

        var body: some View {
            configuration.label
                .foregroundStyle(isEnabled ? Palette.text : Palette.muted)
                .background(Palette.surface2, in: Circle())
                .overlay {
                    if isFocused { Circle().strokeBorder(accent, lineWidth: 3).padding(-4) }
                }
                .scaleEffect(isFocused ? 1.08 : (configuration.isPressed ? 0.94 : 1))
                .animation(.easeOut(duration: 0.12), value: isFocused)
        }
    }
}

struct ProfilePickerView: View {
    @Environment(AppModel.self) private var app
    @State private var pending: Profile?
    @State private var adding = false
    @State private var newName = ""
    @State private var addError: String?
    @State private var renaming: Profile?

    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: Metrics.pick(110, tv: 220)), spacing: Metrics.pick(20, tv: 48))]
    }

    var body: some View {
        if let p = pending {
            PinPadView(profile: p) { pending = nil }
        } else {
            picker
        }
    }

    private var picker: some View {
        ScrollView {
            VStack(spacing: Metrics.pick(28, tv: 56)) {
                Wordmark()
                Text("Who's watching?")
                    .display(Metrics.pick(30, tv: 64), weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                    .accessibilityAddTraits(.isHeader)
                LazyVGrid(columns: columns, spacing: Metrics.pick(24, tv: 56)) {
                    ForEach(app.profiles) { p in
                        Button {
                            if !app.pick(p) { pending = p }
                        } label: {
                            VStack(spacing: 12) {
                                Text(p.mark)
                                    .display(Metrics.pick(40, tv: 84), weight: 700)
                                    .foregroundStyle(Palette.bg)
                                    .frame(width: Metrics.pick(92, tv: 180), height: Metrics.pick(92, tv: 180))
                                    .background(Color(hex: p.color ?? app.accent.hex), in: Circle())
                                    .overlay(alignment: .bottomTrailing) {
                                        if p.needsPin {
                                            Image(systemName: "lock.fill")
                                                .font(.system(size: Metrics.pick(13, tv: 26)))
                                                .foregroundStyle(Palette.text)
                                                .padding(Metrics.pick(6, tv: 12))
                                                .background(Palette.surface2, in: Circle())
                                        }
                                    }
                                Text(p.name)
                                    .bodyText(Metrics.pick(16, tv: 26), weight: 500, style: .headline)
                                    .foregroundStyle(Palette.text)
                                    .lineLimit(1)
                                if p.isDefault == true {
                                    Label("Opens first", systemImage: "star.fill")
                                        .bodyText(Metrics.pick(12, tv: 20), weight: 500, style: .caption1)
                                        .foregroundStyle(Palette.soft)
                                }
                            }
                            .padding(Metrics.pick(6, tv: 14))
                        }
                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(16, tv: 30)))
                        .accessibilityLabel((p.needsPin ? "Profile \(p.name), PIN protected" : "Profile \(p.name)") + (p.isDefault == true ? ", opens first" : ""))
                        // press and hold: rename it, or make it the profile Tachyon opens in
                        .contextMenu {
                            Button { renaming = p } label: { Label("Edit profile", systemImage: "pencil") }
                            if p.isDefault == true {
                                Button { Task { addError = await app.setDefaultProfile(nil) } } label: {
                                    Label("Ask who's watching instead", systemImage: "person.2")
                                }
                            } else {
                                Button { Task { addError = await app.setDefaultProfile(p.id) } } label: {
                                    Label("Always open as \(p.name)", systemImage: "star")
                                }
                            }
                        }
                    }
                    Button { newName = ""; addError = nil; adding = true } label: {
                        VStack(spacing: 12) {
                            Image(systemName: "plus")
                                .font(.system(size: Metrics.pick(34, tv: 70), weight: .semibold))
                                .foregroundStyle(Palette.text)
                                .frame(width: Metrics.pick(92, tv: 180), height: Metrics.pick(92, tv: 180))
                                .background(Palette.surface2, in: Circle())
                            Text("Add profile")
                                .bodyText(Metrics.pick(16, tv: 26), weight: 500, style: .headline)
                                .foregroundStyle(Palette.soft)
                                .lineLimit(1)
                        }
                        .padding(Metrics.pick(6, tv: 14))
                    }
                    .buttonStyle(FocusRingStyle(radius: Metrics.pick(16, tv: 30)))
                    .accessibilityLabel("Add a profile")
                }
                .frame(maxWidth: Metrics.isTV ? 1200 : 520)
                if let addError {
                    Text(addError).bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(.orange).multilineTextAlignment(.center)
                }
                Button("Switch server") { app.showServers = true }
                    .buttonStyle(SecondaryButtonStyle())
                if !app.profiles.isEmpty {
                    Menu {
                        ForEach(app.profiles) { p in Button(p.name) { renaming = p } }
                    } label: {
                        Label("Edit profile", systemImage: "pencil")
                    }
                    .buttonStyle(SecondaryButtonStyle())
                }
                if app.profiles.count > 1 {
                    Menu {
                        Button("Ask who's watching") { Task { addError = await app.setDefaultProfile(nil) } }
                        ForEach(app.profiles) { p in
                            Button("Always open as \(p.name)") { Task { addError = await app.setDefaultProfile(p.id) } }
                        }
                    } label: {
                        Label("When Tachyon opens: \(app.profiles.first { $0.isDefault == true }.map { "open as \($0.name)" } ?? "ask")",
                              systemImage: "chevron.up.chevron.down")
                    }
                    .buttonStyle(SecondaryButtonStyle())
                }
                Button("Sign out") { app.signOut() }
                    .buttonStyle(SecondaryButtonStyle())
            }
            .frame(maxWidth: .infinity)
            .padding(Metrics.pick(24, tv: 60))
        }
        .background(Palette.bg)
        .sheet(item: $renaming) { p in
            RenameProfileSheet(profile: p) { name, color, icon in await app.editProfile(p.id, name: name, color: color, icon: icon) }
        }
        .sheet(isPresented: $adding) {
            NewProfileSheet { name, rating in
                addError = await app.addProfile(named: name, maxRating: rating)
                return addError
            }
        }
    }
}

struct SplashView: View {
    var body: some View {
        ZStack {
            Palette.bg.ignoresSafeArea()
            Wordmark()
        }
    }
}

/// Adding a profile: a name, and who it's for (a rating limit the server applies everywhere).
struct NewProfileSheet: View {
    let add: (String, String?) async -> String?
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var rating: String?
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 32)) {
                Text("New profile").display(Metrics.pick(26, tv: 44), weight: 600)
                    .foregroundStyle(Palette.text)
                Text("Each profile has its own Continue watching, list and recommendations.")
                    .bodyText(Metrics.pick(14, tv: 24), style: .subheadline).foregroundStyle(Palette.ink2)
                TextField("Name", text: $name)
                    .textContentType(.name)
                    .bodyText(Metrics.pick(17, tv: 28))
                    #if !os(tvOS)
                    .padding(.horizontal, 14).frame(minHeight: 48)
                    .background(Palette.fill, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    #endif
                Text("Who's it for?").bodyText(Metrics.pick(15, tv: 26), weight: 600, style: .headline)
                    .foregroundStyle(Palette.text)
                LazyVGrid(columns: [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)], spacing: 10) {
                    ForEach(ProfileAdmin.audiences, id: \.label) { a in
                        let on = rating == a.rating
                        Button { rating = a.rating } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(a.label).bodyText(Metrics.pick(15, tv: 26), weight: 600, style: .headline)
                                    .foregroundStyle(Palette.text)
                                Text(a.hint).bodyText(Metrics.pick(12.5, tv: 20), style: .caption1)
                                    .foregroundStyle(Palette.ink2)
                            }
                            .frame(maxWidth: .infinity, minHeight: Metrics.pick(56, tv: 96), alignment: .leading)
                            .padding(.horizontal, 12)
                            .background(Palette.fill, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(on ? Palette.text : Palette.hairline, lineWidth: on ? 2 : 1))
                        }
                        .buttonStyle(FocusRingStyle(radius: 12))
                        .accessibilityAddTraits(on ? .isSelected : [])
                        .accessibilityHint(a.hint)
                    }
                }
                if let rating {
                    Text("Anything rated above \(rating) is hidden on this profile, on every device. Change it later in Settings › Profiles.")
                        .bodyText(Metrics.pick(13, tv: 22), style: .footnote).foregroundStyle(Palette.ink2)
                }
                if let error {
                    Text(error).bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(.orange)
                }
                HStack(spacing: 12) {
                    Button("Cancel") { dismiss() }.buttonStyle(SecondaryButtonStyle())
                    Button(busy ? "Adding…" : "Add profile") {
                        busy = true
                        Task {
                            error = await add(name, rating)
                            busy = false
                            if error == nil { dismiss() }
                        }
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(busy || name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            .padding(Metrics.pick(24, tv: 60))
            .frame(maxWidth: Metrics.isTV ? 900 : 520)
            .frame(maxWidth: .infinity)
        }
        .background(Palette.night.ignoresSafeArea())
        #if os(iOS)
        .presentationDetents([.large])
        #endif
    }
}

/// Edit profile: its name, colour and icon. The first profile starts out named after the sign-in
/// name; changing it here never changes how the account signs in.
struct RenameProfileSheet: View {
    let profile: Profile
    /// Name, colour and icon: nil = unchanged ("" icon = the first letter). Returns an error message, or nil.
    let save: (String?, String?, String?) async -> String?
    @Environment(\.dismiss) private var dismiss
    @Environment(AppModel.self) private var app
    @State private var name: String
    @State private var color: String
    @State private var icon: String
    @State private var busy = false
    @State private var error: String?

    init(profile: Profile, save: @escaping (String?, String?, String?) async -> String?) {
        self.profile = profile
        self.save = save
        _name = State(initialValue: profile.name)
        _color = State(initialValue: profile.color ?? "")
        _icon = State(initialValue: profile.icon ?? "")
    }

    private var trimmed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var changed: Bool {
        !trimmed.isEmpty && (trimmed != profile.name || color != (profile.color ?? "") || icon != (profile.icon ?? ""))
    }

    private var preview: String { icon.isEmpty ? String(trimmed.prefix(1)).uppercased() : icon }
    private var swatchSize: CGFloat { Metrics.pick(40, tv: 72) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 32)) {
                Text("Edit profile").display(Metrics.pick(26, tv: 44), weight: 600)
                    .foregroundStyle(Palette.text)
                Text("Only the profile changes, not how you sign in.")
                    .bodyText(Metrics.pick(14, tv: 24), style: .subheadline).foregroundStyle(Palette.ink2)
                Text(preview)
                    .display(Metrics.pick(30, tv: 60), weight: 700)
                    .foregroundStyle(Palette.bg)
                    .frame(width: Metrics.pick(64, tv: 120), height: Metrics.pick(64, tv: 120))
                    .background(Color(hex: color.isEmpty ? app.accent.hex : color), in: Circle())
                    .accessibilityHidden(true)
                TextField("Name", text: $name)
                    .textContentType(.name)
                    .bodyText(Metrics.pick(17, tv: 28))
                    #if !os(tvOS)
                    .padding(.horizontal, 14).frame(minHeight: 48)
                    .background(Palette.fill, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    #endif
                Text("Colour").bodyText(Metrics.pick(15, tv: 26), weight: 600, style: .headline)
                    .foregroundStyle(Palette.text)
                WrapLayout(spacing: 10) {
                    ForEach(ProfileLook.colors, id: \.self) { c in
                        Button { color = c } label: {
                            Circle().fill(Color(hex: c))
                                .frame(width: swatchSize, height: swatchSize)
                                .overlay(Circle().strokeBorder(Palette.text, lineWidth: color == c ? 3 : 0))
                        }
                        .buttonStyle(FocusRingStyle(radius: swatchSize / 2))
                        .accessibilityLabel("Colour \(c)")
                        .accessibilityAddTraits(color == c ? .isSelected : [])
                    }
                }
                Text("Icon").bodyText(Metrics.pick(15, tv: 26), weight: 600, style: .headline)
                    .foregroundStyle(Palette.text)
                WrapLayout(spacing: 10) {
                    Button { icon = "" } label: {
                        Text(String(trimmed.prefix(1)).uppercased())
                            .bodyText(Metrics.pick(18, tv: 32), weight: 700)
                            .foregroundStyle(Palette.text)
                            .frame(width: swatchSize, height: swatchSize)
                            .background(Palette.fill, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(Palette.text, lineWidth: icon.isEmpty ? 2 : 0))
                    }
                    .buttonStyle(FocusRingStyle(radius: 10))
                    .accessibilityLabel("First letter of the name")
                    .accessibilityAddTraits(icon.isEmpty ? .isSelected : [])
                    ForEach(ProfileLook.icons, id: \.icon) { i in
                        Button { icon = i.icon } label: {
                            Text(i.icon)
                                .font(.system(size: Metrics.pick(22, tv: 38)))
                                .frame(width: swatchSize, height: swatchSize)
                                .background(Palette.fill, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(Palette.text, lineWidth: icon == i.icon ? 2 : 0))
                        }
                        .buttonStyle(FocusRingStyle(radius: 10))
                        .accessibilityLabel(i.label)
                        .accessibilityAddTraits(icon == i.icon ? .isSelected : [])
                    }
                }
                if let error {
                    Text(error).bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(.orange)
                }
                HStack(spacing: 12) {
                    Button("Cancel") { dismiss() }.buttonStyle(SecondaryButtonStyle())
                    Button(busy ? "Saving\u{2026}" : "Save") {
                        busy = true
                        Task {
                            error = await save(
                                trimmed != profile.name ? trimmed : nil,
                                color != (profile.color ?? "") ? color : nil,
                                icon != (profile.icon ?? "") ? icon : nil
                            )
                            busy = false
                            if error == nil { dismiss() }
                        }
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(busy || !changed)
                }
            }
            .padding(Metrics.pick(24, tv: 60))
            .frame(maxWidth: Metrics.isTV ? 900 : 520)
            .frame(maxWidth: .infinity)
        }
        .background(Palette.night.ignoresSafeArea())
        #if os(iOS)
        .presentationDetents([.large])
        #endif
    }
}
