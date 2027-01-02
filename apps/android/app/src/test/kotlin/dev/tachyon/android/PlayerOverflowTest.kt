package dev.tachyon.android

import dev.tachyon.android.ui.PlayerOverflow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PlayerOverflowTest {
    private val labels = listOf("Audio", "Subtitles", "Chapters", "Version", "Watch together", "Connection", "Stats", "Cast")
    private val widths = labels.map { PlayerOverflow.chipWidth(it) }

    @Test fun `a wide screen shows every chip`() {
        assertEquals(labels.size, PlayerOverflow.visibleCount(widths, 900f))
    }

    @Test fun `a phone in portrait keeps some chips and puts the rest behind More`() {
        // 360dp wide with a 16dp gutter either side leaves 328dp
        val n = PlayerOverflow.visibleCount(widths, 328f)
        assertTrue("visible $n", n in 1 until labels.size)
        val used = widths.take(n).sum() + PlayerOverflow.CHIP_GAP_DP * n + PlayerOverflow.moreWidth + PlayerOverflow.CAPSULE_PAD_DP
        assertTrue("used $used", used <= 328f)
    }

    @Test fun `a phone on its side no longer runs the chips into the title`() {
        // 914dp wide, 16dp gutters, 340dp kept for the title: all eight chips (about 590dp) do not fit
        val n = PlayerOverflow.visibleCount(widths, 914f - 32f - PlayerOverflow.TITLE_RESERVE_DP)
        assertTrue("visible $n", n in 1 until labels.size)
    }

    @Test fun `a tiny width still leaves More reachable`() {
        assertEquals(0, PlayerOverflow.visibleCount(widths, 100f))
    }

    @Test fun `the stats panel is shorter than a landscape phone`() {
        // 360dp tall landscape, 24dp margin each side
        assertEquals(312f, PlayerOverflow.statsMaxHeight(360f), 0.01f)
        assertEquals(160f, PlayerOverflow.statsMaxHeight(100f), 0.01f)
    }

    @Test fun `chips never run into the title card, and a longer title leaves fewer chips`() {
        // a TV, 960dp wide, 40dp gutters
        val short = PlayerOverflow.visibleCount(widths, PlayerOverflow.chipsRoom(960f, 40f, false, 200f))
        val long = PlayerOverflow.visibleCount(widths, PlayerOverflow.chipsRoom(960f, 40f, false, 620f))
        assertTrue("short $short long $long", long < short)
        assertTrue("long $long", long in 1 until labels.size)
        val room = PlayerOverflow.chipsRoom(960f, 40f, false, 620f)
        val used = widths.take(long).sum() + PlayerOverflow.CHIP_GAP_DP * long + PlayerOverflow.moreWidth + PlayerOverflow.CAPSULE_PAD_DP
        assertTrue("used $used room $room", used <= room)
    }

    @Test fun `everything fits on a very wide screen with a short title`() {
        assertEquals(labels.size, PlayerOverflow.visibleCount(widths, PlayerOverflow.chipsRoom(1920f, 40f, false, 300f)))
    }

    @Test fun `a narrow screen puts the chips on their own line`() {
        assertEquals(328f, PlayerOverflow.chipsRoom(360f, 16f, true, 250f), 0.01f)
    }
}
