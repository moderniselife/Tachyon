import Foundation
import Observation
import SwiftUI
import TachyonKit

/// The watch party this app is in (joined with a code, or started in the player).
@MainActor
enum ActiveParty {
    static var code: String?
    static var titleId: String?
    static var version: Int?
    /// A Live TV party (the Live TV player's; the film player leaves it alone).
    static var live = false
    static func set(_ code: String, titleId: String, version: Int?, live: Bool = false) {
        self.code = code
        self.titleId = titleId
        self.version = version
        self.live = live
    }
    static func clear() {
        code = nil
        titleId = nil
        version = nil
        live = false
    }
}

/// Keeps a PlaybackController in step with `ActiveParty`: a beat every two seconds says where we
/// are and follows where the party is; the viewer's own play / pause / seek go to the party. The
/// player's own start-up (resume seek, autoplay) isn't sent: nothing goes out until a beat has
/// put the new title in step.
@MainActor
@Observable
final class WatchParty {
    var party: Party?
    var note: String?

    @ObservationIgnored private weak var controller: PlaybackController?
    @ObservationIgnored private var client: TachyonClient?
    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var first = true
    @ObservationIgnored private var settled = false
    @ObservationIgnored private var busy = 0
    @ObservationIgnored private var lastPlaying = false
    @ObservationIgnored private var quietPlay = 0
    @ObservationIgnored private var quietPause = 0
    @ObservationIgnored private var quietSeek = 0
    @ObservationIgnored private var quietSince = Date()

    var isActive: Bool { ActiveParty.code != nil && !ActiveParty.live }

    /// A new title is starting in the controller.
    func attach(_ c: PlaybackController, client: TachyonClient) {
        controller = c
        self.client = client
        settled = false
        lastPlaying = false
        if ActiveParty.code != nil, !ActiveParty.live, loop == nil { startLoop() }
    }

    func start() async throws {
        guard let c = controller, let client, let title = c.partyTitleId else { return }
        let p = try await client.createParty(titleId: title, positionMs: Int(c.currentSeconds * 1000), playing: c.isPlaying)
        ActiveParty.set(p.code, titleId: p.titleId, version: p.version)
        first = false
        settled = true
        note = nil
        party = p
        startLoop()
    }

    func leave() {
        guard let code = ActiveParty.code, !ActiveParty.live else { return }
        ActiveParty.clear()
        loop?.cancel()
        loop = nil
        party = nil
        if let client { Task { try? await client.leaveParty(code: code) } }
    }

    /// The player's rate changed: 0 to moving is play, moving to 0 is pause (speed changes aren't).
    func localRate(_ rate: Float) {
        let playing = rate != 0
        guard playing != lastPlaying else { return }
        lastPlaying = playing
        guard ActiveParty.code != nil, settled else { return }
        if playing, quietPlay > 0 { quietPlay -= 1; return }
        if !playing, quietPause > 0 { quietPause -= 1; return }
        sendNow(playing: playing)
    }

    func localSeek() {
        guard ActiveParty.code != nil, settled else { return }
        if quietSeek > 0 { quietSeek -= 1; return }
        sendNow(playing: lastPlaying)
    }

    private func sendNow(playing: Bool) {
        guard let c = controller else { return }
        let ms = Int(c.currentSeconds * 1000)
        Task { await send(playing: playing, positionMs: ms, moveTo: nil) }
    }

    private func send(playing: Bool, positionMs: Int, moveTo: String?) async {
        guard let code = ActiveParty.code, let client else { return }
        busy += 1
        defer { busy -= 1 }
        do {
            keep(try await client.partyControl(code: code, playing: playing, positionMs: positionMs, titleId: moveTo))
        } catch {
            lost(error)
        }
    }

    private func keep(_ p: Party) {
        ActiveParty.set(p.code, titleId: p.titleId, version: p.version)
        party = p
    }

    private func lost(_ error: Error) {
        if let e = error as? ApiError, e.status == 404 {
            ActiveParty.clear()
            party = nil
            note = "The watch party has ended."
            loop?.cancel()
            loop = nil
        }
    }

    private func startLoop() {
        loop?.cancel()
        loop = Task { [weak self] in
            while !Task.isCancelled {
                guard let self, ActiveParty.code != nil, !ActiveParty.live else { return }
                await self.beat()
                if Date().timeIntervalSince(self.quietSince) > 8 {
                    self.quietPlay = 0
                    self.quietPause = 0
                    self.quietSeek = 0
                    self.quietSince = Date()
                }
                try? await Task.sleep(nanoseconds: 2_000_000_000)
            }
        }
    }

    private func beat() async {
        guard let code = ActiveParty.code, !ActiveParty.live, let client, let c = controller, c.partyReady, let title = c.partyTitleId else { return }
        let t0 = Date()
        let p: Party
        do {
            p = try await client.partyBeat(code: code, positionMs: Int(c.currentSeconds * 1000), buffering: c.isBuffering)
        } catch {
            lost(error)
            return
        }
        guard busy == 0, c.partyTitleId == title else { return }
        let half = Int(Date().timeIntervalSince(t0) * 500)
        let lv = first && p.titleId == title ? nil : ActiveParty.version
        first = false
        let paused = c.player.rate == 0
        let step = PartySync.step(p, titleId: title, positionMs: Int(c.currentSeconds * 1000), paused: paused,
                                  lastVersion: lv, partyTitleBefore: ActiveParty.titleId, halfTripMs: half)
        if let open = step.open {
            keep(p)
            first = true
            c.followParty(to: open)
            return
        }
        if step.announce {
            await send(playing: !paused, positionMs: Int(c.currentSeconds * 1000), moveTo: title)
            settled = true
            return
        }
        if let ms = step.seekMs {
            quietSeek += 1
            c.seek(toSeconds: Double(ms) / 1000)
        }
        if let play = step.play {
            if play { quietPlay += 1; c.player.play() } else { quietPause += 1; c.player.pause() }
        }
        keep(p)
        settled = true
    }
}

/// Type the code a friend sent or read out, see whose party it is, Join (opens the player).
struct JoinPartySheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var code: String
    @State private var found: Party?
    @State private var error: String?
    @State private var busy = false

    /// `code`: from a link, looked up straight away.
    init(code: String = "") {
        _code = State(initialValue: code)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
            Text("Join a watch party").font(.title2.weight(.semibold))
            if let p = found {
                let host = p.members.first { $0.host }?.name
                Text((host.map { "\($0)\u{2019}s watch party" } ?? "Watch party") + " \u{00B7} \(p.members.count) watching")
                    .foregroundStyle(Palette.ink2)
                Text(p.displayTitle).font(.title3.weight(.semibold))
                Text(p.isLive
                     ? "Live TV: everyone watches the same channel, and changing channel moves everyone. Leaving the player leaves the party."
                     : "Play, pause and skipping stay in step for everyone. Leaving the player leaves the party.")
                    .foregroundStyle(Palette.ink2)
                HStack(spacing: 12) {
                    Button("Join") {
                        dismiss()
                        if p.isLive, let ch = p.channelId {
                            ActiveParty.set(p.code, titleId: "", version: nil, live: true)
                            app.playLive(ch)
                        } else {
                            ActiveParty.set(p.code, titleId: p.titleId, version: nil)
                            app.play(p.titleId)
                        }
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    Button("Use another code") { found = nil; code = "" }
                        .buttonStyle(SecondaryButtonStyle())
                }
            } else {
                TextField("Party code", text: $code)
                    #if !os(tvOS)
                    .textFieldStyle(.roundedBorder)
                    #endif
                    .font(.system(size: Metrics.pick(28, tv: 44), weight: .semibold, design: .monospaced))
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .textInputAutocapitalization(.characters)
                    #endif
                    .onChange(of: code) { _, v in
                        let n = String(PartySync.normalise(v).prefix(6))
                        if n != v { code = n }
                    }
                    .onSubmit { Task { await look() } }
                if let error { Text(error).foregroundStyle(Palette.wait) }
                HStack(spacing: 12) {
                    Button(busy ? "Looking\u{2026}" : "Find party") { Task { await look() } }
                        .buttonStyle(PrimaryButtonStyle())
                        .disabled(busy || code.count < 6)
                    Button("Cancel") { dismiss() }
                        .buttonStyle(SecondaryButtonStyle())
                }
            }
        }
        .padding(Metrics.pick(24, tv: 60))
        .frame(maxWidth: Metrics.pick(520, tv: 900), alignment: .leading)
        .presentationDetents([.medium])
        .task { if code.count == 6, found == nil { await look() } }
    }

    private func look() async {
        guard let client = app.client, code.count == 6 else { return }
        busy = true
        defer { busy = false }
        do {
            found = try await client.party(code: code)
            error = nil
        } catch {
            self.error = "No watch party with that code. Check it with whoever sent it, or it may have ended."
        }
    }
}
