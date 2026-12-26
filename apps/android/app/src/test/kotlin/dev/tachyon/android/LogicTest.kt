package dev.tachyon.android

import dev.tachyon.android.data.*
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class LogicTest {
    @Test fun pagerFollowsCursorsAndStops() = runBlocking {
        val calls = mutableListOf<String?>()
        val pages = mapOf<String?, Page<Int>>(null to Page(listOf(1, 2), "a"), "a" to Page(listOf(3), "b"), "b" to Page(listOf(4), null))
        val pager = Pager { c -> calls += c; pages.getValue(c) }
        assertTrue(pager.loadMore()); assertTrue(pager.loadMore()); assertTrue(pager.loadMore())
        assertFalse(pager.loadMore())
        assertEquals(listOf(1, 2, 3, 4), pager.items)
        assertEquals(listOf<String?>(null, "a", "b"), calls)
        assertTrue(pager.done)
        pager.reset()
        assertTrue(pager.items.isEmpty()); assertFalse(pager.done)
    }

    @Test fun pagerRecoversAfterError() = runBlocking {
        var fail = true
        val pager = Pager<Int> { if (fail) throw java.io.IOException("x") else Page(listOf(1), null) }
        try { pager.loadMore(); fail("expected") } catch (_: java.io.IOException) {}
        assertFalse(pager.loading)
        fail = false
        assertTrue(pager.loadMore())
        assertEquals(listOf(1), pager.items)
    }

    @Test fun loadingMapsErrors() = runBlocking {
        assertEquals(Load.Ok(3), loading { 3 })
        val e = loading<Int> { throw ApiException(404, "not_found", "no such title") }
        assertEquals(Load.Err("no such title", "not_found"), e)
    }

    @Test fun aHeldKeyTogglesOnlyOnce() {
        assertTrue(PlaybackLogic.isFreshPress(0))
        assertFalse(PlaybackLogic.isFreshPress(1))
        assertFalse(PlaybackLogic.isFreshPress(7))
    }

    @Test fun keepSeekingWhileWinding() {
        assertTrue(PlaybackLogic.keepSeeking(false, 0, 10_000))
        assertTrue(PlaybackLogic.keepSeeking(true, 9_000, 10_000))
        assertFalse(PlaybackLogic.keepSeeking(true, 0, 10_000))
        assertFalse(PlaybackLogic.keepSeeking(true, 6_000, 10_000))
    }

    @Test fun nextEpisodePrompt() {
        assertTrue(PlaybackLogic.shouldPromptNext(1_490_000, 1_500_000, true))
        assertFalse(PlaybackLogic.shouldPromptNext(1_000_000, 1_500_000, true))
        assertFalse(PlaybackLogic.shouldPromptNext(1_490_000, 1_500_000, false))
        assertFalse(PlaybackLogic.shouldPromptNext(0, 0, true))
    }

    @Test fun toggleDuringBufferingPauses() {
        assertTrue(PlaybackLogic.pauseOnToggle(playWhenReady = true, isPlaying = true, ended = false))
        // buffering after a seek or a stall: it will play on, so Select must pause straight away
        assertTrue(PlaybackLogic.pauseOnToggle(playWhenReady = true, isPlaying = false, ended = false))
        assertFalse(PlaybackLogic.pauseOnToggle(playWhenReady = false, isPlaying = false, ended = false))
        assertFalse(PlaybackLogic.pauseOnToggle(playWhenReady = true, isPlaying = false, ended = true))
    }

    @Test fun seekAndResume() {
        assertEquals(0L, PlaybackLogic.seek(5_000, -10_000, 100_000))
        assertEquals(100_000L, PlaybackLogic.seek(95_000, 10_000, 100_000))
        assertEquals(15_000L, PlaybackLogic.seek(5_000, 10_000, 0))
        assertEquals(0L, PlaybackLogic.resumeAt(2_000, 1_500_000))
        assertEquals(360_000L, PlaybackLogic.resumeAt(360_000, 1_440_000))
        assertEquals(0L, PlaybackLogic.resumeAt(1_435_000, 1_440_000))
        assertEquals(0.25f, PlaybackLogic.fraction(25, 100), 0.001f)
        assertEquals(0f, PlaybackLogic.fraction(5, 0), 0f)
    }

    @Test fun heroLabel() {
        assertEquals("Resume E1092", TitleLogic.heroLabel(TitleCard(id = "e", title = "t", code = "E1092", positionMs = 5000), "Play"))
        assertEquals("Play S01 E01", TitleLogic.heroLabel(TitleCard(id = "e", title = "t", code = "S01 E01"), "Play"))
        assertEquals("Play", TitleLogic.heroLabel(null, "Play"))
    }
}
