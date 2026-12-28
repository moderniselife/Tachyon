package dev.tachyon.android.util

/**
 * The plain words for playback errors. They match "Playback errors" in docs/api.md exactly: the server
 * sends them as `error.message`, and these are the apps' own text when no message arrived.
 */
object PlaybackErrors {
    const val CHANNEL_UNAVAILABLE = "This channel isn't available right now"
    const val TITLE_MISSING = "This title isn't in the library any more"
    const val STREAM_STOPPED = "This stream was stopped by the server"

    /** The words for [code] when the server sent none; null for a code with no wording of its own. */
    fun defaultFor(code: String): String? = when (code) {
        "channel_unavailable" -> CHANNEL_UNAVAILABLE
        "title_missing" -> TITLE_MISSING
        "stream_stopped" -> STREAM_STOPPED
        else -> null
    }

    /** What a viewer is told for a stopped stream: the admin's message, or the default when it is blank. */
    fun stopped(message: String?): String = message?.trim()?.takeIf { it.isNotEmpty() } ?: STREAM_STOPPED

    /** A title that is gone, or a channel that is down, can't be fixed by asking again. */
    fun retryable(code: String?) = code != "title_missing" && code != "channel_unavailable" && code != "stream_stopped"

    /**
     * The words from a stream address the server refused with 410 `stream_stopped` (what the player's
     * HTTP layer saw), or null when [status] and [body] are something else.
     */
    fun stoppedFromResponse(status: Int, body: ByteArray?): String? {
        if (status != 410) return null
        val text = body?.toString(Charsets.UTF_8).orEmpty()
        val err = runCatching {
            dev.tachyon.android.data.TachyonJson.decodeFromString(dev.tachyon.android.data.ApiErrorEnvelope.serializer(), text).error
        }.getOrNull()
        return if (err == null || err.code == "stream_stopped") stopped(err?.message) else null
    }

    /** The server says this playback session no longer exists (410 `session_ended`): it restarted, or its files are gone. */
    fun sessionEndedFromResponse(status: Int, body: ByteArray?): Boolean {
        if (status != 410) return false
        val text = body?.toString(Charsets.UTF_8).orEmpty()
        val err = runCatching {
            dev.tachyon.android.data.TachyonJson.decodeFromString(dev.tachyon.android.data.ApiErrorEnvelope.serializer(), text).error
        }.getOrNull()
        return err?.code == "session_ended"
    }

    /** Times a dropped connection is tried again by itself before the viewer is shown an error. */
    const val AUTO_RETRIES = 3

    /** Waits before automatic try [attempt] (1, 2, 3): 2, 4, 8 seconds. */
    fun retryDelayMs(attempt: Int): Long = 2_000L shl (attempt - 1).coerceIn(0, 4)

    /**
     * A network hiccup (connection failed or timed out, a 5xx or 408/429 answer) is worth another try;
     * a missing file, a refused stream or a codec problem is not. ExoPlayer's own retries run inside one
     * load; this is the second line, once it has given up. [httpStatus] is 0 when there was no answer.
     */
    fun worthRetrying(errorCode: Int, httpStatus: Int): Boolean = when (errorCode) {
        androidx.media3.common.PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
        androidx.media3.common.PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT,
        androidx.media3.common.PlaybackException.ERROR_CODE_TIMEOUT -> true
        androidx.media3.common.PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS -> httpStatus >= 500 || httpStatus == 408 || httpStatus == 429
        androidx.media3.common.PlaybackException.ERROR_CODE_IO_UNSPECIFIED -> httpStatus == 0
        else -> false
    }
}

/**
 * ExoPlayer's usual retries, except for a session the server says is over (410 `session_ended`): asking again can
 * never work, so the error goes straight to the player, which opens a new session at the same place
 * ([ResumeAfterRestart]) instead of waiting a minute first.
 */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class SessionAwareLoadErrorPolicy(minRetries: Int) : androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy(minRetries) {
    override fun getRetryDelayMsFor(info: androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy.LoadErrorInfo): Long {
        val http = info.exception as? androidx.media3.datasource.HttpDataSource.InvalidResponseCodeException
        if (http != null && PlaybackErrors.sessionEndedFromResponse(http.responseCode, http.responseBody)) return androidx.media3.common.C.TIME_UNSET
        return super.getRetryDelayMsFor(info)
    }
}
