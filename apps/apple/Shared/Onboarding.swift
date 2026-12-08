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

struct ProfilePickerView: View {
    @Environment(AppModel.self) private var app

    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: Metrics.pick(110, tv: 220)), spacing: Metrics.pick(20, tv: 48))]
    }

    var body: some View {
        ScrollView {
            VStack(spacing: Metrics.pick(28, tv: 56)) {
                Wordmark()
                Text("Who's watching?")
                    .display(Metrics.pick(30, tv: 64), weight: 700, scaled: true)
                    .foregroundStyle(Palette.text)
                    .accessibilityAddTraits(.isHeader)
                LazyVGrid(columns: columns, spacing: Metrics.pick(24, tv: 56)) {
                    ForEach(app.profiles) { p in
                        Button { app.select(p) } label: {
                            VStack(spacing: 12) {
                                Text(String(p.name.prefix(1)).uppercased())
                                    .display(Metrics.pick(40, tv: 84), weight: 700)
                                    .foregroundStyle(Palette.bg)
                                    .frame(width: Metrics.pick(92, tv: 180), height: Metrics.pick(92, tv: 180))
                                    .background(Color(hex: p.color ?? app.accent.hex), in: Circle())
                                Text(p.name)
                                    .bodyText(Metrics.pick(16, tv: 26), weight: 500, style: .headline)
                                    .foregroundStyle(Palette.text)
                                    .lineLimit(1)
                            }
                            .padding(Metrics.pick(6, tv: 14))
                        }
                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(16, tv: 30)))
                        .accessibilityLabel("Profile \(p.name)")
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
