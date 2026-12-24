package dev.tachyon.android.util

/**
 * The plain words for playback errors. They match "Playback errors" in docs/api.md exactly: the server
 * sends them as `error.message`, and these are the apps' own text when no message arrived.
 */
object PlaybackErrors {
    const val CHANNEL_UNAVAILABLE = "This channel isn't available right now"
    const val TITLE_MISSING = "This title isn't in the library any more"
    const val STREAM_STOPPED = "This stream was stopped by the server"
    const val SLOW_SOURCE = "The source is slow, still trying…"

    /** A title or channel that has not started playing after this long gets [SLOW_SOURCE]. */
    const val SLOW_AFTER_MS = 10_000L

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
}
