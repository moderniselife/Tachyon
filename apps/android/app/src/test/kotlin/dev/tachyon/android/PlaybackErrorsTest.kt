package dev.tachyon.android

import dev.tachyon.android.util.PlaybackErrors
import org.junit.Assert.*
import org.junit.Test

class PlaybackErrorsTest {
    @Test fun wordsMatchTheApiDocs() {
        assertEquals("This channel isn't available right now", PlaybackErrors.CHANNEL_UNAVAILABLE)
        assertEquals("This title isn't in the library any more", PlaybackErrors.TITLE_MISSING)
        assertEquals("This stream was stopped by the server", PlaybackErrors.STREAM_STOPPED)
        assertEquals("The source is slow, still trying…", PlaybackErrors.SLOW_SOURCE)
        assertEquals(10_000L, PlaybackErrors.SLOW_AFTER_MS)
        assertNull(PlaybackErrors.defaultFor("internal"))
    }

    @Test fun aBlankStopMessageGetsTheDefault() {
        assertEquals("Back in 10 minutes", PlaybackErrors.stopped("  Back in 10 minutes "))
        assertEquals(PlaybackErrors.STREAM_STOPPED, PlaybackErrors.stopped(""))
        assertEquals(PlaybackErrors.STREAM_STOPPED, PlaybackErrors.stopped(null))
    }

    @Test fun onlyA410FromTheStreamCountsAsStopped() {
        val body = """{"error":{"code":"stream_stopped","message":"Maintenance"}}""".toByteArray()
        assertEquals("Maintenance", PlaybackErrors.stoppedFromResponse(410, body))
        assertEquals(PlaybackErrors.STREAM_STOPPED, PlaybackErrors.stoppedFromResponse(410, """{"error":{"code":"stream_stopped","message":""}}""".toByteArray()))
        assertNull(PlaybackErrors.stoppedFromResponse(404, body))
        assertNull(PlaybackErrors.stoppedFromResponse(410, """{"error":{"code":"other","message":"x"}}""".toByteArray()))
    }

    @Test fun retryOnlyWhereAskingAgainCanHelp() {
        assertFalse(PlaybackErrors.retryable("title_missing"))
        assertFalse(PlaybackErrors.retryable("channel_unavailable"))
        assertTrue(PlaybackErrors.retryable(null))
        assertTrue(PlaybackErrors.retryable("internal"))
    }
}
