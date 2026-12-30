package dev.tachyon.android.data

import kotlinx.serialization.Serializable

/** What the connection test's numbers mean, in the server's words (the same in every app). */
@Serializable
data class ConnectionVerdict(val code: String = "", val text: String = "", val needMbps: Double? = null)

@Serializable
data class DeviceVerdictReply(val verdict: ConnectionVerdict = ConnectionVerdict())

/** The title this profile played last, for a test started from Settings (both null when none). */
@Serializable
data class SampleTitle(val titleId: String? = null, val name: String? = null)

/** `GET /titles/{id}/connection-test`: the server read a short sample from where the file lives. */
@Serializable
data class TitleConnectionTest(
    val titleId: String = "",
    val fileId: String = "",
    /** `local`, `remote` or `friend`. */
    val sourceKind: String = "",
    /** Where the file lives, in words. */
    val sourceLabel: String = "",
    val bitrateMbps: Double? = null,
    val sourceMbps: Double? = null,
    val firstByteMs: Long? = null,
    val sampleBytes: Long? = null,
    val sourceTested: Boolean = false,
    val clientMbps: Double? = null,
    val pingMs: Double? = null,
    val verdict: ConnectionVerdict = ConnectionVerdict(),
)

data class ConnectionResult(
    val deviceMbps: Double,
    val pingMs: Double,
    val device: ConnectionVerdict,
    val title: TitleConnectionTest?,
    /** The title the test used when Settings picked the last played one. */
    val titleName: String?,
) {
    /** The sentence to show: the title's verdict when one was made, else the device's. */
    val verdict: ConnectionVerdict get() = title?.verdict ?: device
}

/** The arithmetic and wording of the connection test, away from Android so it is tested. */
object ConnectionLogic {
    /**
     * How long each step may take. A slow link must not make the test slow: it stops reading at the
     * budget and works with what arrived (the same numbers in every app).
     */
    const val PINGS = 3
    const val PING_BUDGET_MS = 2_000L
    const val DOWNLOAD_BUDGET_MS = 3_000L
    const val MAX_READS = 3
    /** A device this fast needs no more reading: nothing plays faster than this. */
    const val ENOUGH_MBPS = 60.0
    /** The server reads from the source for at most 6 seconds. */
    const val TITLE_TEST_MS = 12_000L

    /** Whether to take another download after [reads] of them in [elapsedMs], the last at [mbps]. */
    fun moreReads(reads: Int, elapsedMs: Long, mbps: Double): Boolean =
        reads < MAX_READS && elapsedMs < DOWNLOAD_BUDGET_MS && mbps < ENOUGH_MBPS

    fun median(xs: List<Double>): Double = if (xs.isEmpty()) 0.0 else xs.sorted()[xs.size / 2]

    /** Mbit/s of `bytes` read in `nanos`; 0 when nothing measurable arrived. */
    fun mbps(bytes: Long, nanos: Long): Double = if (bytes <= 0 || nanos <= 0) 0.0 else bytes * 8.0 / (nanos / 1e9) / 1e6

    /** Mbit/s over several downloads (the bytes after each first chunk, and the time they took). */
    fun mbps(reads: List<Pair<Long, Long>>): Double = mbps(reads.sumOf { it.first }, reads.sumOf { it.second })

    /** "42.0 Mbit/s (5.3 MB/s)". */
    fun speedText(mbps: Double): String {
        val m = if (mbps >= 100) Math.round(mbps).toString() else String.format(java.util.Locale.US, "%.1f", mbps)
        return "$m Mbit/s (" + String.format(java.util.Locale.US, "%.1f", mbps / 8) + " MB/s)"
    }

    /** The result as label and value lines. */
    fun lines(r: ConnectionResult): List<Pair<String, String>> = buildList {
        add("Your device to Tachyon" to speedText(r.deviceMbps) + ", delay " + Math.round(r.pingMs) + " ms")
        val t = r.title
        if (t != null) {
            if (t.sourceTested && t.sourceMbps != null) {
                add("Tachyon to where this is stored" to speedText(t.sourceMbps) + (t.firstByteMs?.let { ", first data after $it ms" } ?: ""))
            }
            add("Stored on" to t.sourceLabel + if (t.sourceTested) "" else " (not tested from here)")
            t.verdict.needMbps?.let { add("This needs about" to String.format(java.util.Locale.US, "%.1f", it) + " Mbit/s") }
        }
        r.titleName?.let { add("Tested with" to it) }
    }

    /** What to tell someone when a test could not finish. */
    fun errorText(message: String?): String =
        if (message.isNullOrBlank()) "The test did not finish. Check that you are online and try again."
        else "$message Check that you are online and try again."
}
