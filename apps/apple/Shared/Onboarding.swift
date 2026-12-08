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
            Text("TACHYON")
                .display(Metrics.pick(22, tv: 34), weight: 600)
                .tracking(Metrics.pick(5, tv: 8))
                .foregroundStyle(Palette.text)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Tachyon")
    }
}

private struct Field: View {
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
        .padding(.horizontal, Metrics.pick(14, tv: 24))
        .padding(.vertical, Metrics.pick(13, tv: 18))
        .background(Palette.surface2, in: RoundedRectangle(cornerRadius: Metrics.pick(12, tv: 18)))
        .accessibilityLabel(title)
    }
}

private struct OnboardingFrame<Content: View>: View {
    let heading: String
    let subheading: String
    @ViewBuilder var content: Content

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(18, tv: 30)) {
                Wordmark().padding(.bottom, 12)
                Text(heading)
                    .display(Metrics.pick(30, tv: 64), weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                    .accessibilityAddTraits(.isHeader)
                Text(subheading)
                    .bodyText(Metrics.pick(15, tv: 24))
                    .foregroundStyle(Palette.soft)
                content
            }
            .frame(maxWidth: Metrics.isTV ? 900 : 520, alignment: .leading)
            .padding(Metrics.pick(24, tv: 60))
            .frame(maxWidth: .infinity)
        }
        .background(Palette.bg)
    }
}

struct ServerEntryView: View {
    @Environment(AppModel.self) private var app
    @State private var text = ""

    var body: some View {
        OnboardingFrame(heading: "Connect to your server", subheading: "Enter the address of your Tachyon server, for example nas.local:8080.") {
            Field(title: "Server address", text: $text, url: true)
                .onAppear { if text.isEmpty { text = app.serverText } }
            if let e = app.errorMessage {
                Text(e).bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Color(hex: "#F87171"))
                    .accessibilityLabel("Error: \(e)")
            }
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
        }
    }
}

struct LoginView: View {
    @Environment(AppModel.self) private var app
    @State private var username = ""
    @State private var password = ""

    var body: some View {
        OnboardingFrame(
            heading: app.setupNeeded ? "Create your account" : "Sign in",
            subheading: app.setupNeeded
                ? "This server is new. Choose an admin username and a password of at least 8 characters."
                : "Sign in to \(app.serverDisplay)."
        ) {
            Field(title: "Username", text: $username)
            Field(title: "Password", text: $password, secure: true)
            if let e = app.errorMessage {
                Text(e).bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Color(hex: "#F87171"))
                    .accessibilityLabel("Error: \(e)")
            }
            Button {
                Task {
                    if app.setupNeeded {
                        await app.createAdmin(username: username, password: password)
                    } else {
                        await app.signIn(username: username, password: password)
                    }
                }
            } label: {
                HStack {
                    if app.busy { ProgressView().tint(Palette.bg) }
                    Text(app.setupNeeded ? "Create account" : "Sign in")
                }
            }
            .buttonStyle(PrimaryButtonStyle())
            .disabled(app.busy || username.isEmpty || password.isEmpty)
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

    private let keys: [[String]] = [["1", "2", "3"], ["4", "5", "6"], ["7", "8", "9"]]

    private var keySize: CGFloat { Metrics.pick(64, pad: 72, tv: 100) }

    var body: some View {
        VStack(spacing: Metrics.pick(18, tv: 28)) {
            Text(String(profile.name.prefix(1)).uppercased())
                .display(Metrics.pick(34, tv: 64), weight: 700)
                .foregroundStyle(Palette.bg)
                .frame(width: Metrics.pick(72, tv: 130), height: Metrics.pick(72, tv: 130))
                .background(Color(hex: profile.color ?? app.accent.hex), in: Circle())
                .accessibilityHidden(true)
            Text("Enter PIN for \(profile.name)")
                .display(Metrics.pick(22, tv: 40), weight: 700, scaled: true)
                .foregroundStyle(Palette.text)
                .accessibilityAddTraits(.isHeader)
            dots
            Text(error ?? " ")
                .bodyText(Metrics.pick(14, tv: 22))
                .foregroundStyle(Color(hex: "#F87171"))
                .accessibilityHidden(error == nil)
            VStack(spacing: Metrics.pick(12, tv: 18)) {
                ForEach(keys, id: \.self) { row in
                    HStack(spacing: Metrics.pick(12, tv: 18)) {
                        ForEach(row, id: \.self) { key in digit(key) }
                    }
                }
                HStack(spacing: Metrics.pick(12, tv: 18)) {
                    Button { pin.deleteLast(); error = nil } label: {
                        Image(systemName: "delete.left").frame(width: keySize, height: keySize)
                    }
                    .buttonStyle(KeyStyle())
                    .accessibilityLabel("Delete")
                    digit("0")
                    Button { Task { await submit() } } label: {
                        Image(systemName: "checkmark").frame(width: keySize, height: keySize)
                    }
                    .buttonStyle(KeyStyle())
                    .disabled(!pin.canSubmit || busy)
                    .accessibilityLabel("Unlock")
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
            ForEach(0..<max(PinEntry.minLength, pin.count), id: \.self) { i in
                Circle()
                    .fill(i < pin.count ? Palette.text : Color.clear)
                    .overlay(Circle().strokeBorder(Palette.muted, lineWidth: 1.5))
                    .frame(width: Metrics.pick(14, tv: 22), height: Metrics.pick(14, tv: 22))
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(pin.count) digits entered")
    }

    private func digit(_ key: String) -> some View {
        Button {
            if let ch = key.first { pin.append(ch) }
            error = nil
        } label: {
            Text(key).display(Metrics.pick(26, tv: 40), weight: 600).frame(width: keySize, height: keySize)
        }
        .buttonStyle(KeyStyle())
        .accessibilityLabel(key)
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
                            if p.needsPin { pending = p } else { app.select(p) }
                        } label: {
                            VStack(spacing: 12) {
                                Text(String(p.name.prefix(1)).uppercased())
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
                            }
                            .padding(Metrics.pick(6, tv: 14))
                        }
                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(16, tv: 30)))
                        .accessibilityLabel(p.needsPin ? "Profile \(p.name), PIN protected" : "Profile \(p.name)")
                    }
                }
                .frame(maxWidth: Metrics.isTV ? 1200 : 520)
                Button("Sign out") { app.signOut() }
                    .buttonStyle(SecondaryButtonStyle())
            }
            .frame(maxWidth: .infinity)
            .padding(Metrics.pick(24, tv: 60))
        }
        .background(Palette.bg)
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
