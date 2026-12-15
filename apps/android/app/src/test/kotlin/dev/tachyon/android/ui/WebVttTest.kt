package dev.tachyon.android.ui

import dev.tachyon.android.util.WebVtt
import org.junit.Assert.assertEquals
import org.junit.Test

class WebVttTest {
    private val vtt = """WEBVTT

1
00:00:01.000 --> 00:00:03.500
<i>Hello</i> there

00:01:02.250 --> 00:01:04.000 line:90%
Two
lines &amp; more
"""

    @Test fun parsesCuesWithHoursOptionalAndTagsGone() {
        val c = WebVtt.parse(vtt)
        assertEquals(2, c.size)
        assertEquals(WebVtt.Cue(1000, 3500, "Hello there"), c[0])
        assertEquals(WebVtt.Cue(62_250, 64_000, "Two\nlines & more"), c[1])
        assertEquals(3_723_004L, WebVtt.time("1:02:03.004"))
    }

    @Test fun findsWhatIsShowing() {
        val c = WebVtt.parse(vtt)
        assertEquals(listOf(c[0]), WebVtt.at(c, 2000))
        assertEquals(emptyList<WebVtt.Cue>(), WebVtt.at(c, 3500))
    }
}
