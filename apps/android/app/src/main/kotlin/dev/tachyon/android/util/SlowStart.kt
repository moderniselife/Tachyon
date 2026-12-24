package dev.tachyon.android.util

import dev.tachyon.android.data.PlaySession

/**
 * Which "still starting" notice to show, and when. Pure, so the screens only ask [notice] with how long
 * playback has been starting and show what comes back (null = nothing yet). Nothing here ever stops playback.
 */
object SlowStart {
    const val FIRST_AFTER_MS = 5_000L
    const val SECOND_AFTER_MS = 20_000L

    const val FIRST = "Still starting. This can take up to a minute on a slow connection."
    const val FIRST_HEAVY = "This is a 4K HDR file, so it can take longer to start. It can take up to a minute on a slow connection."
    const val SECOND = "Still working. Large 4K or HDR files take longer, and a slow connection makes it worse. You can keep waiting or go back."

    /** The notice for [elapsedMs] of waiting; [heavy] = the file is 4K or HDR (said up front in the first notice). */
    fun notice(elapsedMs: Long, heavy: Boolean = false): String? = when {
        elapsedMs >= SECOND_AFTER_MS -> SECOND
        elapsedMs >= FIRST_AFTER_MS -> if (heavy) FIRST_HEAVY else FIRST
        else -> null
    }

    /** True for a 4K (2160 lines, or 3800+ wide) or HDR / Dolby Vision file. */
    fun isHeavy(resolution: Int?, hdr: String?, width: Int? = null, height: Int? = null): Boolean =
        (resolution ?: height ?: 0) >= 2000 || (width ?: 0) >= 3800 ||
            (!hdr.isNullOrBlank() && !hdr.equals("sdr", true) && !hdr.equals("none", true))

    fun isHeavy(s: PlaySession): Boolean {
        val v = s.versions.firstOrNull { it.fileId == s.fileId } ?: s.versions.firstOrNull { it.preferred } ?: s.versions.firstOrNull()
        return isHeavy(v?.resolution, v?.hdr, s.video?.width, s.video?.height)
    }
}

/**
 * One clock per play attempt: [begin] starts it (and does nothing if it already runs, so moving from "server
 * preparing" to "buffering" keeps counting), [stop] ends the attempt (playback started, an error, or a new attempt follows).
 */
class SlowStartClock(private val now: () -> Long = { android.os.SystemClock.elapsedRealtime() }) {
    private var since: Long? = null
    fun begin() { if (since == null) since = now() }
    fun stop() { since = null }
    fun elapsed(): Long = since?.let { now() - it } ?: 0L
}
