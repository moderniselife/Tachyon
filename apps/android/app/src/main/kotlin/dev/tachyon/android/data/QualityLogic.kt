package dev.tachyon.android.data

/** Picture quality: the viewer's choice and the stalls the server needs to judge the whole path (same rules as web/src/lib/quality.ts). */
object QualityLogic {
    val SETTINGS = listOf("auto", "original", "high", "medium", "low")

    /** Anything unknown is Auto, the default. */
    fun parse(v: String?): String = if (v != null && v in SETTINGS) v else "auto"

    /** What is chosen for a session: Auto when the server lowered it by itself, else what was asked for. */
    fun chosen(q: PlayQuality?): String = if (q == null || q.automatic) "auto" else parse(q.setting)

    /** A freeze shorter than this is a hiccup, not a stall. */
    const val STALL_MIN_MS = 1500L

    /** A stall still going on this long is reported before it ends. */
    const val SLOW_REPORT_MS = 10_000L

    /** Whether the server may advise on this session: Auto, or one it already lowered. */
    fun advisable(q: PlayQuality?): Boolean = q != null && (q.setting == "auto" || q.automatic)

    /** Running totals of the stalls in one play session (the server wants totals, not events). */
    class StallMeter {
        var stalls = 0; private set
        var bufferingMs = 0L; private set
        private var since: Long? = null

        fun begin(now: Long) { if (since == null) since = now }

        /** Playback paused, a seek, or a restart: a freeze in progress is not a stall. */
        fun cancel() { since = null }

        /** The picture moves again. True when that was a stall (long enough to count). */
        fun end(now: Long): Boolean {
            val s = since ?: return false
            since = null
            val ms = now - s
            if (ms < STALL_MIN_MS) return false
            stalls += 1; bufferingMs += ms
            return true
        }

        /** Totals including a stall that is still going on, once it is long enough. */
        fun totals(now: Long): Pair<Int, Long> {
            val s = since ?: return stalls to bufferingMs
            val ms = now - s
            return if (ms >= STALL_MIN_MS) (stalls + 1) to (bufferingMs + ms) else stalls to bufferingMs
        }
    }
}
