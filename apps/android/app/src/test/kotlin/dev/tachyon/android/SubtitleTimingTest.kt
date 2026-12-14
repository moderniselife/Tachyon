package dev.tachyon.android

import dev.tachyon.android.util.SubtitleTiming
import org.junit.Assert.assertEquals
import org.junit.Test

class SubtitleTimingTest {
    @Test fun reads() {
        assertEquals("in sync", SubtitleTiming.label(0))
        assertEquals("0.25 s later", SubtitleTiming.label(250))
        assertEquals("1 s earlier", SubtitleTiming.label(-1000))
    }

    @Test fun nudges() {
        assertEquals(250, SubtitleTiming.nudge(0, 250))
        assertEquals(0, SubtitleTiming.nudge(750, 0))
        assertEquals(60_000, SubtitleTiming.nudge(59_900, 250))
    }
}
