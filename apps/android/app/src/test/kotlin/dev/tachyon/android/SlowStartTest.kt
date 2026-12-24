package dev.tachyon.android

import dev.tachyon.android.util.SlowStart
import org.junit.Assert.*
import org.junit.Test






class SlowStartTest {
    @Test fun nothingBeforeFiveSeconds() {
        assertNull(SlowStart.notice(0)); assertNull(SlowStart.notice(4_999)); assertNull(SlowStart.notice(4_999, heavy = true))
    }
    @Test fun firstNoticeAtFiveSeconds() {
        assertEquals(SlowStart.FIRST, SlowStart.notice(5_000)); assertEquals(SlowStart.FIRST, SlowStart.notice(19_999))
    }
    @Test fun heavyFileSaysSoUpFront() {
        assertEquals(SlowStart.FIRST_HEAVY, SlowStart.notice(5_000, heavy = true))
        assertTrue(SlowStart.FIRST_HEAVY.startsWith("This is a 4K HDR file"))
    }
    @Test fun strongerNoticeAtTwentySeconds() {
        assertEquals(SlowStart.SECOND, SlowStart.notice(20_000)); assertEquals(SlowStart.SECOND, SlowStart.notice(90_000, heavy = true))
    }
    @Test fun heavyDetection() {
        assertTrue(SlowStart.isHeavy(2160, null)); assertTrue(SlowStart.isHeavy(1080, "hdr10")); assertTrue(SlowStart.isHeavy(null, "dv"))
        assertTrue(SlowStart.isHeavy(null, null, width = 3840, height = 1600))
        assertFalse(SlowStart.isHeavy(1080, null)); assertFalse(SlowStart.isHeavy(null, null)); assertFalse(SlowStart.isHeavy(1080, "sdr"))
    }
}

class SlowStartClockTest {
    @Test fun keepsCountingAcrossPhasesAndResetsPerAttempt() {
        var t = 1_000L
        val c = dev.tachyon.android.util.SlowStartClock { t }
        assertEquals(0L, c.elapsed())
        c.begin()                       // pressed Play: server preparing
        t += 4_000
        c.begin()                       // screen moves to buffering: must not restart
        t += 2_000
        assertEquals(6_000L, c.elapsed())
        assertEquals(SlowStart.FIRST, SlowStart.notice(c.elapsed()))
        c.stop()                        // playback started
        assertEquals(0L, c.elapsed())
        c.begin(); t += 1_000           // next episode / Try again: fresh clock
        assertEquals(1_000L, c.elapsed())
        assertNull(SlowStart.notice(c.elapsed()))
    }
}
