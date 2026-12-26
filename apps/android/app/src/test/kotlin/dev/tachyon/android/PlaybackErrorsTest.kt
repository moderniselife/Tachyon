package dev.tachyon.android

import dev.tachyon.android.util.PlaybackErrors
import org.junit.Assert.*
import org.junit.Test

class PlaybackErrorsTest {
    @Test fun wordsMatchTheApiDocs() {
        assertEquals("This channel isn't available right now", PlaybackErrors.CHANNEL_UNAVAILABLE)
        assertEquals("This title isn't in the library any more", PlaybackErrors.TITLE_MISSING)
        assertEquals("This stream was stopped by the server", PlaybackErrors.STREAM_STOPPED)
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

class AutoRetryTest {
    @org.junit.Test fun networkDropsAreRetried() {
        org.junit.Assert.assertTrue(PlaybackErrors.worthRetrying(androidx.media3.common.PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED, 0))
        org.junit.Assert.assertTrue(PlaybackErrors.worthRetrying(androidx.media3.common.PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT, 0))
        org.junit.Assert.assertTrue(PlaybackErrors.worthRetrying(androidx.media3.common.PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS, 503))
        org.junit.Assert.assertTrue(PlaybackErrors.worthRetrying(androidx.media3.common.PlaybackException.ERROR_CODE_IO_UNSPECIFIED, 0))
    }

    @org.junit.Test fun brokenFilesAreNot() {
        org.junit.Assert.assertFalse(PlaybackErrors.worthRetrying(androidx.media3.common.PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS, 404))
        org.junit.Assert.assertFalse(PlaybackErrors.worthRetrying(androidx.media3.common.PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS, 410))
        org.junit.Assert.assertFalse(PlaybackErrors.worthRetrying(androidx.media3.common.PlaybackException.ERROR_CODE_DECODING_FAILED, 0))
        org.junit.Assert.assertFalse(PlaybackErrors.worthRetrying(androidx.media3.common.PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND, 0))
    }

    @org.junit.Test fun backoffDoubles() {
        org.junit.Assert.assertEquals(listOf(2000L, 4000L, 8000L), (1..3).map { PlaybackErrors.retryDelayMs(it) })
    }
}
