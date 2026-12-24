import XCTest
@testable import TachyonKit

final class DubbingTests: XCTestCase {
    private func dec<T: Decodable>(_ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    func testReadsTheLanguagesTheServerOffers() throws {
        let l: DubLanguages = try dec("""
        {"enabled":true,"languages":[{"code":"ar-EG","name":"Arabic (Egyptian)","voice":"v1"},{"code":"es","name":"Spanish"}],
         "preferred":{"language":"ar-EG","mix":"voice"},"mixes":[{"id":"duck","name":"With the original sound underneath"},{"id":"voice","name":"Voices only"}]}
        """)
        XCTAssertTrue(l.offered)
        XCTAssertEqual(l.languages.map(\.code), ["ar-EG", "es"])
        XCTAssertEqual(l.preferredLanguage, "ar-EG")
        XCTAssertEqual(l.preferredMix, "voice")
        XCTAssertEqual(l.mixes.count, 2)
    }

    func testHiddenWhenOffOrForAChildrensProfileOrWithoutLanguages() throws {
        let off: DubLanguages = try dec(#"{"enabled":false,"languages":[]}"#)
        XCTAssertFalse(off.offered)
        let kids: DubLanguages = try dec(#"{"enabled":false,"languages":[],"kidsBlocked":true}"#)
        XCTAssertFalse(kids.offered)
        XCTAssertFalse(DubLanguages(enabled: true, languages: []).offered)
        let bare: DubLanguages = try dec("{}")
        XCTAssertFalse(bare.offered)
        XCTAssertEqual(bare.mixes.map(\.id), ["duck", "voice"])
    }

    func testTrackFieldsAreOptionalForOlderServers() throws {
        let t: [PlayTrack] = try dec("""
        [{"index":1,"type":"audio","codec":"aac","language":"eng","title":null,"default":true},
         {"index":9000,"type":"audio","codec":"aac","language":"ar-EG","title":"Arabic (Egyptian) (dub)","default":false,"generated":"ai-dub","state":"pending"}]
        """)
        XCTAssertNil(t[0].generated)
        XCTAssertEqual(DubLogic.dubTracks(t).count, 1)
        XCTAssertEqual(DubLogic.sessionDubLanguage(t), "ar-EG")
        XCTAssertFalse(DubLogic.fileSpeaks("ar-EG", tracks: t))
        XCTAssertTrue(DubLogic.fileSpeaks("en-GB", tracks: t.filter { $0.generated == nil }))
    }

    func testPicksTheRightAudioOption() {
        let names = ["Original", "Arabic (Egyptian) (dub)", "Arabic (Egyptian) (dub, voice only)"]
        XCTAssertEqual(DubLogic.pickOption(names: names, mix: nil), 0)
        XCTAssertEqual(DubLogic.pickOption(names: names, mix: "duck"), 1)
        XCTAssertEqual(DubLogic.pickOption(names: names, mix: "voice"), 2)
        XCTAssertNil(DubLogic.pickOption(names: ["Original"], mix: "duck"))
        XCTAssertEqual(DubLogic.mix(ofOption: names[2]), "voice")
        XCTAssertFalse(DubLogic.isDubOption("English"))
    }

    func testSaysWhatIsHappeningInPlainWords() {
        XCTAssertEqual(DubLogic.stateLine(DubStatus(state: "preparing", etaSecs: 19.6)), "Dub starting, about 20 s")
        XCTAssertEqual(DubLogic.stateLine(DubStatus(state: "preparing")), "Dub starting")
        XCTAssertEqual(DubLogic.stateLine(DubStatus(state: "preparing"), wasReady: true), "Catching up")
        XCTAssertNil(DubLogic.stateLine(DubStatus(state: "ready")))
        XCTAssertNil(DubLogic.stateLine(nil))
        XCTAssertEqual(DubLogic.stateLine(DubStatus(state: "stopped")), "Monthly AI limit reached. You're hearing the original sound.")
        XCTAssertEqual(DubLogic.stateLine(DubStatus(state: "failed", error: "The voice service didn't answer.")), "The voice service didn't answer.")
        XCTAssertTrue(DubLogic.stateLine(DubStatus(state: "failed"))?.contains("original sound") == true)
    }

    func testReadsTheStatusWithFieldsLeftOut() throws {
        let s: DubStatus = try dec(#"{"state":"preparing","leadSecs":0,"etaSecs":20.0,"error":null,"language":"es","mix":"duck"}"#)
        XCTAssertEqual(s.etaSecs, 20)
        let bare: DubStatus = try dec("{}")
        XCTAssertEqual(bare.state, "idle")
    }
}
