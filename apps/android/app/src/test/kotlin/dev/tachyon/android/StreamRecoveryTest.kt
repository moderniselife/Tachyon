package dev.tachyon.android

import dev.tachyon.android.data.Version
import dev.tachyon.android.util.StreamRecovery
import org.junit.Assert.*
import org.junit.Test

class StreamRecoveryTest {
    private fun v(id: String, kbps: Int? = null, size: Long = 0) = Version(fileId = id, bitrateKbps = kbps, size = size)

    @Test fun picksTheHeaviestLighterVersionNotTheFailedOne() {
        val vs = listOf(v("remux", 24000), v("web", 9000), v("small", 3000))
        val r = StreamRecovery()
        r.recordFailure("remux")
        assertEquals("web", r.next(vs, "remux")?.fileId)
        r.recordFailure("web")
        assertEquals("small", r.next(vs, "web")?.fileId)
        r.recordFailure("small")
        assertNull(r.next(vs, "small"))
    }

    @Test fun aTruncatedSmallestFileFallsBackToTheLightestOther() {
        val vs = listOf(v("cut", size = 110), v("hevc", size = 289), v("big", size = 900))
        val r = StreamRecovery()
        r.recordFailure("cut")
        assertEquals("hevc", r.next(vs, "cut")?.fileId)
    }

    @Test fun oneVersionHasNothingToTry() {
        assertNull(StreamRecovery().next(listOf(v("only")), "only"))
    }

    @Test fun onlyOneAutomaticSwitch() {
        val r = StreamRecovery()
        assertTrue(r.canRetryAutomatically)
        r.noteAutomatic()
        assertFalse(r.canRetryAutomatically)
    }
}
