import SwiftUI
import TachyonKit

/// "Email me a sign-in link" on the sign-in screen, when the server offers it. The link opens a page that signs the browser in,
/// or the app (its "Open the Tachyon app instead" button). On a TV, `pairCode` is the code on screen: opening the link on a phone
/// then signs this TV in, with no password to type on the remote.
struct EmailLinkSection: View {
    @Environment(AppModel.self) private var app
    var pairCode: String?
    @State private var enabled = false
    @State private var open = false
    @State private var email = ""
    @State private var busy = false
    @State private var note: String?

    var body: some View {
        Group {
            if enabled {
                VStack(spacing: Metrics.pick(10, tv: 18)) {
                    if !open {
                        Button("Email me a sign-in link") { open = true }.buttonStyle(SecondaryButtonStyle())
                    } else {
                        Text("We email you a link that works once, for 15 minutes.")
                            .bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                            .multilineTextAlignment(.center)
                        TextField("Email", text: $email)
                            #if os(iOS)
                            .textInputAutocapitalization(.never)
                            .keyboardType(.emailAddress)
                            .textContentType(.emailAddress)
                            #endif
                            .autocorrectionDisabled()
                            .onSubmit(send)
                        if let note {
                            Text(note).bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                                .multilineTextAlignment(.center)
                        }
                        Button(busy ? "Please wait..." : "Send the link", action: send)
                            .buttonStyle(PrimaryButtonStyle())
                            .disabled(busy || !email.contains("@"))
                        Button("Cancel") { open = false; note = nil }.buttonStyle(SecondaryButtonStyle())
                    }
                }
            }
        }
        .task { enabled = await app.client?.emailEnabled() ?? false }
    }

    private func send() {
        guard !busy, email.contains("@"), let client = app.client else { return }
        busy = true; note = nil
        Task {
            defer { busy = false }
            do {
                try await client.emailLink(email: email, pairCode: pairCode)
                note = pairCode != nil
                    ? "If that email has an account, a link is on its way. Open it on your phone and this TV signs in."
                    : "If that email has an account, a link is on its way. Open it on this device."
            } catch let e as ApiError where e.status == 429 {
                note = "Too many tries. Wait a few minutes and try again."
            } catch let e as ApiError {
                note = e.message
            } catch {
                note = "Couldn't reach the server. Check the connection and try again."
            }
        }
    }
}

/// A sign-in link opened in the app (`tachyon://signin?...`): uses it on its server and signs in; asks for the authenticator code when the account needs one.
struct EmailSignInSheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let link: EmailSignInLink
    @State private var code = ""
    @State private var needsCode = false
    @State private var error: String?
    @State private var busy = false

    var body: some View {
        VStack(spacing: 16) {
            Text("Sign in").font(.title2.weight(.semibold))
            if needsCode {
                Text("Enter the code from your authenticator app.").foregroundStyle(Palette.muted)
                TextField("Code", text: $code).autocorrectionDisabled().onSubmit { Task { await go() } }
                Button(busy ? "Please wait..." : "Sign in") { Task { await go() } }
                    .buttonStyle(PrimaryButtonStyle()).disabled(busy || code.isEmpty)
            } else if error == nil {
                ProgressView()
            }
            if let error { Text(error).foregroundStyle(Palette.wait) }
            if error != nil || needsCode { Button("Close") { dismiss() }.buttonStyle(SecondaryButtonStyle()) }
        }
        .padding(24)
        .task { await go() }
    }

    private func go() async {
        busy = true; error = nil
        defer { busy = false }
        if let message = await app.signIn(byEmailLink: link, code: needsCode ? code : nil) {
            if message == AppModel.emailNeedsCode {
                if needsCode && !code.isEmpty { error = "That code is not right. Codes change every 30 seconds." }
                needsCode = true
            } else {
                error = message
            }
        } else {
            dismiss()
        }
    }
}

/// Settings > Email: add, confirm or remove the address used to sign in with a link. It counts once its link is opened.
struct EmailSettingsRows: View {
    @Environment(AppModel.self) private var app
    @State private var mine: MyEmail?
    @State private var text = ""
    @State private var editing = false
    @State private var busy = false
    @State private var note: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(10, tv: 16)) {
            if let m = mine {
                if let email = m.email {
                    Text("Sign-in links go to \(email)" + (m.signInEnabled ? "." : ", once the person who runs this server turns that on."))
                        .bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                } else {
                    Text("Add an email to sign in on a new device without typing a password: we send a link that works once, for 15 minutes.")
                        .bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                }
                if let pending = m.pending, !m.confirmed {
                    Text("Waiting for you to open the link sent to \(pending).")
                        .bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                }
                if editing || m.email == nil {
                    TextField("Email", text: $text)
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.emailAddress)
                        .textContentType(.emailAddress)
                        #endif
                        .autocorrectionDisabled()
                        .onSubmit(save)
                    Button(busy ? "Please wait..." : "Send the link", action: save)
                        .buttonStyle(PrimaryButtonStyle())
                        .disabled(busy || !text.contains("@"))
                    if m.email != nil { Button("Cancel") { editing = false }.buttonStyle(SecondaryButtonStyle()) }
                } else {
                    Button("Change") { editing = true }.buttonStyle(SecondaryButtonStyle())
                    Button("Remove") { remove() }.buttonStyle(SecondaryButtonStyle()).disabled(busy)
                }
            }
            if let note { Text(note).bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted) }
        }
        .task { await load() }
    }

    private func load() async { mine = try? await app.client?.myEmail() }

    private func save() {
        guard !busy, text.contains("@"), let client = app.client else { return }
        busy = true; note = nil
        Task {
            defer { busy = false }
            do {
                let r = try await client.setMyEmail(text)
                mine = r; editing = false; text = ""
                note = "We sent a link to \(r.pending ?? "that address"). Open it to confirm; until then it is not used."
            } catch let e as ApiError {
                note = e.message
            } catch {
                note = "Couldn't reach the server. Check the connection and try again."
            }
        }
    }

    private func remove() {
        guard !busy, let client = app.client else { return }
        busy = true; note = nil
        Task {
            defer { busy = false }
            do { try await client.clearMyEmail(); await load() }
            catch let e as ApiError { note = e.message }
            catch { note = "Couldn't reach the server. Check the connection and try again." }
        }
    }
}
