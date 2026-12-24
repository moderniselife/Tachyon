import Foundation
import AVFoundation
import SwiftUI
import TachyonKit

/// AI dubbing in the player. The server offers the dub as extra audio in the stream, so choosing
/// it only switches the audio of the open stream (no reload). Choosing a language the stream was
/// not opened with saves it as the profile's dub language and reopens the stream at the same
/// place, because the server decides what a stream offers when it opens it.
extension PlaybackController {
    /// The picker is shown only when the server has dubbing on, the profile may use it and there is
    /// a language to pick.
    var dubAvailable: Bool { dubOffer?.offered == true }
    var dubLanguageChoices: [DubLanguage] { dubOffer?.languages ?? [] }
    var dubMixChoices: [DubMixChoice] { dubOffer?.mixes ?? DubMixChoice.standard }
    /// The line under the picker: how the dub is doing, or what went wrong.
    var dubStateLine: String? { dubProblem ?? DubLogic.stateLine(dubStatus, wasReady: dubWasReady) }
    /// What the picker's row says is playing.
    var dubSummary: String {
        guard let l = dubLanguage else { return "Original sound" }
        return DubLogic.name(of: l, in: dubLanguageChoices)
    }

    // MARK: Asking the server

    func loadDubSupport(client: TachyonClient) {
        guard !dubSupportLoaded else { return }
        dubSupportLoaded = true
        Task { [weak self] in
            guard await client.dubbingOn(), let offer = try? await client.dubLanguages(), offer.offered else { return }
            guard let self else { return }
            self.dubOffer = offer
            self.dubDefault = offer.preferredLanguage
            self.dubMix = offer.preferredMix ?? "duck"
            if let item = self.player.currentItem { self.dubMediaOptionsLoaded(item: item) }
        }
    }

    // MARK: Choosing

    /// `nil`: the original sound (for this play; the saved language stays).
    func chooseDub(language: String?) {
        dubProblem = nil
        guard let language else {
            selectAudioOption(mix: nil)
            return
        }
        if let s = session, let have = DubLogic.sessionDubLanguage(s.tracks), DubLogic.sameLanguage(have, language) {
            selectAudioOption(mix: dubMix)
            return
        }
        // the stream was not opened with this dub: save it, then reopen here
        guard let client, let app, let id = currentTitleId else { return }
        let at = positionMs
        let q = queue
        let file = currentFileId
        let mix = dubMix
        Task { [weak self] in
            do {
                try await client.setDubPreferences(language: language, mix: mix)
            } catch {
                self?.dubProblem = "Couldn't turn the dub on. Try again."
                return
            }
            guard let self else { return }
            self.dubDefault = language
            self.dubExpecting = true
            self.stop()
            await self.start(titleId: id, app: app, queue: q, fileId: file, startMs: at)
        }
    }

    func chooseDubMix(_ mix: String) {
        dubMix = mix
        dubProblem = nil
        if let client { Task { try? await client.setDubPreferences(mix: mix) } }
        if dubLanguage != nil { selectAudioOption(mix: mix) }
    }

    /// Switch the audio of the open stream to the dub in `mix`, or to the original sound (nil).
    private func selectAudioOption(mix: String?) {
        guard let i = DubLogic.pickOption(names: audioOptions.map(\.name), mix: mix) else {
            if mix != nil { dubProblem = "This title can't be dubbed right now." }
            return
        }
        selectAudio(i)
        audioSelectionChanged()
    }

    // MARK: Following the audio the player is on

    /// The stream's audio is known: switch to the profile's dub when it plays by itself, and watch
    /// for changes (the tvOS audio menu changes it without asking us).
    func dubMediaOptionsLoaded(item: AVPlayerItem) {
        if dubSelectionObserver == nil {
            dubSelectionObserver = NotificationCenter.default.addObserver(
                forName: AVPlayerItem.mediaSelectionDidChangeNotification, object: item, queue: .main
            ) { [weak self] _ in
                Task { @MainActor in self?.audioSelectionChanged() }
            }
        }
        guard !dubAutoDone, dubOffer != nil, let s = session, audioGroup != nil else { return }
        dubAutoDone = true
        let have = DubLogic.sessionDubLanguage(s.tracks)
        if dubExpecting {
            dubExpecting = false
            if have == nil { dubProblem = "This title can't be dubbed right now."; return }
            selectAudioOption(mix: dubMix)
        } else if let have, let want = dubDefault, DubLogic.sameLanguage(have, want),
                  !DubLogic.fileSpeaks(want, tracks: s.tracks) {
            selectAudioOption(mix: dubMix)
        }
    }

    func audioSelectionChanged() {
        guard let g = audioGroup, let item = player.currentItem else { return }
        let i = selectedIndex(in: g, item: item)
        selectedAudio = i
        guard let s = session, let i, audioOptions.indices.contains(i) else { return }
        let name = audioOptions[i].name
        guard DubLogic.isDubOption(name), let lang = DubLogic.sessionDubLanguage(s.tracks) else {
            if dubLanguage != nil { dubLanguage = nil; dubStatus = nil; dubWasReady = false; dubPoll?.cancel(); dubRunning = nil }
            return
        }
        let mix = DubLogic.mix(ofOption: name)
        dubLanguage = lang
        dubMix = mix
        if let r = dubRunning, r.session == s.id, r.language == lang, r.mix == mix { return }
        dubRunning = (s.id, lang, mix)
        startDubOnServer(session: s.id, language: lang, mix: mix)
    }

    private func startDubOnServer(session id: String, language: String, mix: String) {
        guard let client else { return }
        dubPoll?.cancel()
        dubStatus = DubStatus(state: "preparing")
        dubWasReady = false
        let at = positionMs
        dubPoll = Task { [weak self] in
            do {
                let st = try await client.startDub(session: id, language: language, mix: mix, positionMs: at)
                self?.dubGot(st)
            } catch {
                self?.dubStatus = nil
                self?.dubProblem = (error as? ApiError)?.message ?? "Couldn't start the dub. You're hearing the original sound."
                return
            }
            // keep the line honest while it plays: catching up after a jump, the limit, an error
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 4_000_000_000)
                guard let self, !Task.isCancelled, self.dubLanguage != nil, self.session?.id == id else { return }
                if let st = try? await client.dubStatus(session: id) { self.dubGot(st) }
            }
        }
    }

    private func dubGot(_ st: DubStatus) {
        if st.state == "ready" { dubWasReady = true }
        dubStatus = st
    }

    func resetDub() {
        cancelDubWork()
        dubLanguage = nil
        dubStatus = nil
        dubWasReady = false
        dubProblem = nil
        dubAutoDone = false
        dubRunning = nil
    }

    func cancelDubWork() {
        dubPoll?.cancel()
        dubPoll = nil
        if let o = dubSelectionObserver { NotificationCenter.default.removeObserver(o) }
        dubSelectionObserver = nil
    }
}

/// The dub's rows inside the player's audio menu (iPhone and iPad): the language to hear, and how it is mixed.
struct DubMenuSection: View {
    let controller: PlaybackController

    var body: some View {
        if controller.dubAvailable {
            Section("Dub into\u{2026}") {
                Button {
                    controller.chooseDub(language: nil)
                } label: {
                    Label("Original sound", systemImage: controller.dubLanguage == nil ? "checkmark" : "")
                }
                ForEach(controller.dubLanguageChoices) { l in
                    Button {
                        controller.chooseDub(language: l.code)
                    } label: {
                        Label(l.name, systemImage: controller.dubLanguage.map { DubLogic.sameLanguage($0, l.code) } == true ? "checkmark" : "")
                    }
                }
            }
            Section("Dub sound") {
                ForEach(controller.dubMixChoices) { m in
                    Button {
                        controller.chooseDubMix(m.id)
                    } label: {
                        Label(m.name, systemImage: controller.dubMix == m.id ? "checkmark" : "")
                    }
                }
            }
            if let line = controller.dubStateLine {
                Section { Button(line) {}.disabled(true) }
            }
        }
    }
}

/// How the dub is doing, over the picture (same words on iPhone, iPad and Apple TV). Not shown
/// in a window too small to read it (the iPhone's minimised player).
struct DubNoteBanner: View {
    let controller: PlaybackController

    var body: some View {
        GeometryReader { geo in
            if geo.size.height >= 240, geo.size.width >= 360,
               controller.dubAvailable, let line = controller.dubStateLine,
               controller.dubLanguage != nil || controller.dubProblem != nil {
                Text(line)
                    .bodyText(Metrics.pick(14, tv: 24))
                    .foregroundStyle(Palette.text)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, Metrics.pick(16, tv: 28))
                    .padding(.vertical, Metrics.pick(10, tv: 16))
                    .background(Color.black.opacity(0.78), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .frame(maxWidth: Metrics.isTV ? 900 : 560)
                    .padding(.top, Metrics.pick(110, tv: 170))
                    .frame(maxWidth: .infinity, alignment: .top)
                    .transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.25), value: controller.dubStateLine)
        .allowsHitTesting(false)
    }
}
