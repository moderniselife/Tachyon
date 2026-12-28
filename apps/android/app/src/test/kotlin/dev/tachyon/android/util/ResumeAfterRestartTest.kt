package dev.tachyon.android.util

import dev.tachyon.android.util.ResumeAfterRestart.Decision
import org.junit.Assert.assertEquals
import org.junit.Test

class ResumeAfterRestartTest {
    @Test fun waitsWhileNothingIsWrong() {
        assertEquals(Decision.Wait, ResumeAfterRestart.decide(false, false, 0, 0, 754_000))
        assertEquals(Decision.Wait, ResumeAfterRestart.decide(false, false, 60_000, 0, 754_000)) // slow, but no restart warning
        assertEquals(Decision.Wait, ResumeAfterRestart.decide(false, true, 9_999, 0, 754_000))
    }

    @Test fun newSessionAtThePositionWhenTheServerSaysItEnded() {
        assertEquals(Decision.Restart(754_322, 0), ResumeAfterRestart.decide(true, false, 0, 0, 754_322))
    }

    @Test fun newSessionAfterTenSecondsOfSilenceOnceARestartWasAnnounced() {
        assertEquals(Decision.Restart(754_322, 0), ResumeAfterRestart.decide(false, true, 10_000, 0, 754_322))
    }

    @Test fun backsOffThenGivesUp() {
        val delays = (0..3).map { (ResumeAfterRestart.decide(true, false, 0, it, 1_000) as Decision.Restart).delayMs }
        assertEquals(listOf(0L, 2_000L, 5_000L, 10_000L), delays)
        assertEquals(Decision.GiveUp, ResumeAfterRestart.decide(true, false, 0, ResumeAfterRestart.MAX_TRIES, 1_000))
    }

    @Test fun neverStartsBeforeTheBeginning() {
        assertEquals(Decision.Restart(0, 0), ResumeAfterRestart.decide(true, false, 0, 0, -5))
    }

    @Test fun sessionEndedBodyIsRecognised() {
        val body = """{"error":{"code":"session_ended","message":"x"}}""".toByteArray()
        assertEquals(true, PlaybackErrors.sessionEndedFromResponse(410, body))
        assertEquals(false, PlaybackErrors.sessionEndedFromResponse(410, """{"error":{"code":"stream_stopped","message":"x"}}""".toByteArray()))
        assertEquals(false, PlaybackErrors.sessionEndedFromResponse(502, body))
        assertEquals(false, PlaybackErrors.sessionEndedFromResponse(410, null))
    }
}
