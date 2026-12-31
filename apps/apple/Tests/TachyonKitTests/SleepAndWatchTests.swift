import XCTest
@testable import TachyonKit

final class SleepAndWatchTests: XCTestCase {
    private let t0 = Date(timeIntervalSince1970: 1_000_000)

    func testTimerOffNeverFires() {
        let s = SleepTimer()
        let later = t0.addingTimeInterval(10 * 3600)
        XCTAssertFalse(s.isDue(now: later))
        XCTAssertFalse(s.stopsAtEnd(now: later))
        XCTAssertNil(s.label(now: later))
    }

    func testATimedChoiceFiresAfterItsMinutes() {
        var s = SleepTimer()
        s.set(.min15, now: t0)
        XCTAssertFalse(s.isDue(now: t0.addingTimeInterval(14 * 60)))
        XCTAssertEqual(s.minutesLeft(now: t0.addingTimeInterval(14 * 60)), 1)
        XCTAssertTrue(s.isDue(now: t0.addingTimeInterval(15 * 60)))
        XCTAssertTrue(s.stopsAtEnd(now: t0.addingTimeInterval(15 * 60)))
    }

    func testAfterThisEpisodeOnlyStopsAtTheEnd() {
        var s = SleepTimer()
        s.set(.endOfItem, now: t0)
        let later = t0.addingTimeInterval(5 * 3600)
        XCTAssertFalse(s.isDue(now: later))
        XCTAssertTrue(s.stopsAtEnd(now: later))
        s.clear()
        XCTAssertFalse(s.stopsAtEnd(now: later))
    }

    func testPickingAgainRestartsTheClock() {
        var s = SleepTimer()
        s.set(.min30, now: t0)
        s.set(.min30, now: t0.addingTimeInterval(29 * 60))
        XCTAssertFalse(s.isDue(now: t0.addingTimeInterval(31 * 60)))
    }

    func testLabelsAreTheSameInEveryApp() {
        XCTAssertEqual(SleepChoice.endOfItem.label(film: true), "When it ends")
        XCTAssertEqual(SleepChoice.endOfItem.label(), "After this episode")
        XCTAssertEqual(SleepChoice.min45.label(), "45 minutes")
        XCTAssertEqual(SleepWords.ended, "Sleep timer ended. Playback paused.")
    }

    func testAsksAfterTheChosenNumberOfAutoplays() {
        var w = StillWatching(enabled: true, limit: 3)
        for _ in 0..<3 { XCTAssertFalse(w.shouldAsk); w.autoplayStarted() }
        XCTAssertTrue(w.shouldAsk)
    }

    func testAnInteractionStartsTheCountAgain() {
        var w = StillWatching(enabled: true, limit: 2)
        w.autoplayStarted(); w.autoplayStarted()
        XCTAssertTrue(w.shouldAsk)
        w.interact()
        XCTAssertFalse(w.shouldAsk)
        XCTAssertEqual(w.autoplayed, 0)
    }

    func testOffNeverAsks() {
        var w = StillWatching(enabled: false, limit: 2)
        for _ in 0..<20 { w.autoplayStarted() }
        XCTAssertFalse(w.shouldAsk)
    }

    func testTheNumberIsOneOfTheChoices() {
        XCTAssertEqual(StillWatching.choices, [2, 3, 4, 5, 6, 8, 10, 12])
        XCTAssertEqual(StillWatching.valid(7), 3)
        XCTAssertEqual(StillWatching.valid(8), 8)
    }

    func testTheSettingsDefaultToOnAndThree() {
        let d = UserDefaults(suiteName: "SleepAndWatchTests-\(UUID().uuidString)")!
        XCTAssertEqual(StillWatching.load(d), StillWatching(enabled: true, limit: 3))
        d.set(false, forKey: StillWatching.askKey)
        d.set(10, forKey: StillWatching.limitKey)
        XCTAssertEqual(StillWatching.load(d), StillWatching(enabled: false, limit: 10))
        d.set(7, forKey: StillWatching.limitKey)
        XCTAssertEqual(StillWatching.load(d).limit, 3)
    }

    func testTheRemoteIsGuessedFromPauseAndSeeks() {
        var g = PlayerActivityGuess()
        XCTAssertFalse(g.observe(seconds: 0, playing: true, at: t0))
        XCTAssertFalse(g.observe(seconds: 10, playing: true, at: t0.addingTimeInterval(10)))
        XCTAssertTrue(g.observe(seconds: 11, playing: false, at: t0.addingTimeInterval(11)))
        XCTAssertTrue(g.observe(seconds: 11, playing: true, at: t0.addingTimeInterval(20)))
        XCTAssertTrue(g.observe(seconds: 300, playing: true, at: t0.addingTimeInterval(30)))
        g.reset()
        XCTAssertFalse(g.observe(seconds: 500, playing: true, at: t0.addingTimeInterval(40)))
    }
}
