package dev.tachyon.android.util

/** Subtitle timing: how far Earlier/Later move them, and how an offset reads. */
object SubtitleTiming {
    const val STEP = 250
    private const val MAX = 60_000

    /** 0 resets; otherwise moves by [by] ms, within a minute either way. */
    fun nudge(current: Int, by: Int): Int = if (by == 0) 0 else (current + by).coerceIn(-MAX, MAX)

    /** "in sync", "0.25 s later", "1 s earlier". */
    fun label(ms: Int): String {
        if (ms == 0) return "in sync"
        val n = java.math.BigDecimal(kotlin.math.abs(ms)).divide(java.math.BigDecimal(1000)).stripTrailingZeros().toPlainString()
        return if (ms > 0) "$n s later" else "$n s earlier"
    }
}
