package dev.tachyon.android

import dev.tachyon.android.util.SleepChoice
import dev.tachyon.android.util.SleepTimer
import dev.tachyon.android.util.StillWatching
import org.junit.Assert.*
import org.junit.Test

class SleepAndWatchTest {
    @Test fun timerOffNeverFires() {
        var t = 0L
        val s = SleepTimer { t }
        t += 10 * 3_600_000L
        assertFalse(s.due()); assertFalse(s.stopsAtEnd()); assertNull(s.label())
    }

    @Test fun timedChoiceFiresAfterItsMinutes() {
        var t = 1000L
        val s = SleepTimer { t }
        s.set(SleepChoice.Min15)
        t += 14 * 60_000L
        assertFalse(s.due())
        assertEquals(1, s.minutesLeft())
        t += 60_000L
        assertTrue(s.due()); assertTrue(s.stopsAtEnd())
        assertEquals("Sleep: 0 min", s.label())
    }

    @Test fun endOfItemOnlyStopsAtTheEnd() {
        var t = 0L
        val s = SleepTimer { t }
        s.set(SleepChoice.EndOfItem)
        t += 5 * 3_600_000L
        assertFalse(s.due()); assertTrue(s.stopsAtEnd())
        s.clear(); assertFalse(s.stopsAtEnd())
    }

    @Test fun pickingAgainRestartsTheClock() {
        var t = 0L
        val s = SleepTimer { t }
        s.set(SleepChoice.Min30); t += 29 * 60_000L
        s.set(SleepChoice.Min30); t += 2 * 60_000L
        assertFalse(s.due())
    }

    @Test fun asksAfterTheChosenNumberOfAutoplays() {
        val w = StillWatching(true, 3)
        repeat(3) { assertFalse(w.shouldAsk()); w.autoplayStarted() }
        assertTrue(w.shouldAsk())
    }

    @Test fun interactionStartsTheCountAgain() {
        val w = StillWatching(true, 2)
        w.autoplayStarted(); w.autoplayStarted()
        assertTrue(w.shouldAsk())
        w.interact()
        assertFalse(w.shouldAsk()); assertEquals(0, w.autoplayed)
    }

    @Test fun offNeverAsks() {
        val w = StillWatching(false, 2)
        repeat(20) { w.autoplayStarted() }
        assertFalse(w.shouldAsk())
    }

    @Test fun theNumberIsOneOfTheChoices() {
        assertEquals(listOf(2, 3, 4, 5, 6, 8, 10, 12), StillWatching.CHOICES)
        assertEquals(3, StillWatching.valid(7)); assertEquals(8, StillWatching.valid(8))
    }
}
