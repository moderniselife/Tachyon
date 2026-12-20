import SwiftUI
import TachyonKit

/// Settings -> Profiles: set, change or remove each profile's PIN and set its rating limit.
/// The server decides who may: a limited profile gets 403 and its message is shown as is.
struct ProfilesAdminView: View {
    @Environment(AppModel.self) private var app
    @State private var pad: PinSession?
    @State private var ratingFor: Profile?
    @State private var message: String?
    @State private var error: String?
    @State private var busy = false

    /// One open keypad: the profile and where it is in the steps.
    struct PinSession: Identifiable {
        let id = UUID()
        let profile: Profile
        var flow: PinChange
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 22)) {
            if let message { Text(message).bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(app.accentColor) }
            if let error { Text(error).bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Color(hex: "#F87171")) }
            ForEach(app.profiles) { p in
                VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
                    Text(p.name)
                        .bodyText(Metrics.pick(16, tv: 26), weight: 600, style: .headline)
                        .foregroundStyle(Palette.text)
                    Text("PIN \(p.needsPin ? "on" : "off") \u{00B7} Rating limit \(p.maxRating ?? "none")")
                        .bodyText(Metrics.pick(13, tv: 20), style: .subheadline)
                        .foregroundStyle(Palette.muted)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: Metrics.pick(10, tv: 18)) {
                            if p.needsPin {
                                Button("Change PIN") { startPin(p, .change) }
                                    .buttonStyle(SecondaryButtonStyle())
                                Button("Remove PIN") { startPin(p, .remove) }
                                    .buttonStyle(SecondaryButtonStyle())
                            } else {
                                Button("Set PIN") { startPin(p, .set) }
                                    .buttonStyle(SecondaryButtonStyle())
                            }
                            Button("Rating limit") { ratingFor = p }
                                .buttonStyle(SecondaryButtonStyle())
                        }
                        .padding(.vertical, 6)
                        .padding(.horizontal, 6)
                    }
                    .scrollClipDisabled()
                    .disabled(busy)
                }
            }
        }
        .coverScreen(item: $pad) { session in
            PinChangePad(profile: session.profile, flow: session.flow) { result in
                pad = nil
                if let result { message = result; error = nil }
            }
        }
        .confirmationDialog(
            ratingFor.map { "Rating limit for \($0.name)" } ?? "Rating limit",
            isPresented: Binding(get: { ratingFor != nil }, set: { if !$0 { ratingFor = nil } }),
            titleVisibility: .visible,
            presenting: ratingFor
        ) { p in
            Button(ProfileAdmin.ratingText(nil)) { Task { await setRating(p, nil) } }
            ForEach(ProfileAdmin.ratings, id: \.self) { r in
                Button(r) { Task { await setRating(p, r) } }
            }
            Button("Cancel", role: .cancel) {}
        }
    }

    private func startPin(_ p: Profile, _ action: PinChange.Action) {
        message = nil
        error = nil
        let flow = PinChange(action: action, hasPin: p.needsPin, skipCurrent: app.canSkipCurrentPin)
        if let request = flow.immediateRequest {
            Task { await sendWithoutKeypad(p, flow, request) }
        } else {
            pad = PinSession(profile: p, flow: flow)
        }
    }

    /// Removing a PIN needs no keypad for an unrestricted admin; if the server wants the current PIN
    /// after all, the keypad opens on that step.
    private func sendWithoutKeypad(_ p: Profile, _ flow: PinChange, _ request: PinChange.Request) async {
        guard let client = app.client else { return }
        busy = true
        defer { busy = false }
        do {
            try await client.setPin(profileId: p.id, pin: request.pin, currentPin: request.currentPin)
            await app.refreshAccount()
            message = flow.success(profile: p.name)
        } catch {
            var failed = flow
            failed.fail(error)
            if let e = error as? ApiError, e.status == 403, failed.step == .current {
                pad = PinSession(profile: p, flow: failed)
            } else {
                self.error = ProfileAdmin.message(for: error)
            }
        }
    }

    private func setRating(_ p: Profile, _ rating: String?) async {
        guard let client = app.client else { return }
        busy = true
        error = nil
        message = nil
        defer { busy = false }
        do {
            try await client.setRating(profileId: p.id, maxRating: rating)
            await app.refreshAccount()
            message = ProfileAdmin.ratingSuccess(profile: p.name, rating: rating)
        } catch {
            self.error = ProfileAdmin.message(for: error)
        }
    }
}

/// The PIN keypad for one set, change or remove, built on the same keypad as profile unlock.
struct PinChangePad: View {
    @Environment(AppModel.self) private var app
    let profile: Profile
    @State var flow: PinChange
    /// Called with the success message, or nil when cancelled.
    let onFinish: (String?) -> Void
    @State private var busy = false

    init(profile: Profile, flow: PinChange, onFinish: @escaping (String?) -> Void) {
        self.profile = profile
        _flow = State(initialValue: flow)
        self.onFinish = onFinish
    }

    var body: some View {
        PinKeypad(
            title: "\(flow.prompt) for \(profile.name)",
            avatarName: profile.name,
            avatarColor: profile.color,
            avatarIcon: profile.icon,
            count: flow.entry.count,
            error: flow.error,
            canSubmit: flow.entry.canSubmit && !busy,
            confirmLabel: flow.confirmLabel,
            onDigit: { flow.append($0) },
            onDelete: { flow.deleteLast() },
            onSubmit: { submit() },
            onCancel: { onFinish(nil) }
        )
    }

    private func submit() {
        guard let request = flow.submit() else { return }
        Task { await send(request) }
    }

    private func send(_ request: PinChange.Request) async {
        guard let client = app.client else { return }
        busy = true
        defer { busy = false }
        do {
            try await client.setPin(profileId: profile.id, pin: request.pin, currentPin: request.currentPin)
            await app.refreshAccount()
            onFinish(flow.success(profile: profile.name))
        } catch {
            flow.fail(error)
        }
    }
}
