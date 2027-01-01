package dev.tachyon.android

import dev.tachyon.android.util.ResumeWatch
import dev.tachyon.android.util.ResumeWatch.Action
import org.junit.Assert.assertEquals
import org.junit.Test

class ResumeWatchTest {
    @Test fun aPlayerThatMovesIsLeftAlone() = assertEquals(Action.WAIT, ResumeWatch.next(30, moved = true, nudged = false))

    @Test fun fiveSecondsWithoutMovingNudgesOnce() {
        assertEquals(Action.WAIT, ResumeWatch.next(4, moved = false, nudged = false))
        assertEquals(Action.NUDGE, ResumeWatch.next(5, moved = false, nudged = false))
        assertEquals(Action.WAIT, ResumeWatch.next(6, moved = false, nudged = true))
    }

    @Test fun twelveSecondsWithoutMovingOpensTheStreamAgain() {
        assertEquals(Action.REOPEN, ResumeWatch.next(12, moved = false, nudged = true))
        assertEquals(Action.REOPEN, ResumeWatch.next(12, moved = false, nudged = false))
    }

    @Test fun theFirstLoadIsNotAStall() {
        assertEquals(false, ResumeWatch.arms(started = false, positionMs = 600_000))
        assertEquals(false, ResumeWatch.arms(started = true, positionMs = 0))
        assertEquals(true, ResumeWatch.arms(started = true, positionMs = 600_000))
    }
}
