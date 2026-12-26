package dev.tachyon.android.util

import dev.tachyon.android.data.Version

/**
 * Which other version to try when a stream won't open; the same rules as the Apple apps'
 * StreamRecovery: the heaviest untried version that is lighter than the one that failed, else the
 * lightest untried one, and never one that already failed in this play.
 */
class StreamRecovery {
    private val failed = linkedSetOf<String>()
    /** Automatic switches done (at most [MAX_AUTOMATIC] a title, so it cannot loop). */
    var automatic = 0; private set

    fun reset() { failed.clear(); automatic = 0 }
    fun recordFailure(fileId: String?) { if (fileId != null) failed += fileId }
    fun hasFailed(fileId: String?) = fileId != null && fileId in failed
    val canRetryAutomatically: Boolean get() = automatic < MAX_AUTOMATIC
    fun noteAutomatic() { automatic++ }

    /** The version to try after [failedFileId], or null when every version has failed already. */
    fun next(versions: List<Version>, failedFileId: String?): Version? {
        val untried = versions.filter { it.fileId !in failed && it.fileId != failedFileId }
        if (untried.isEmpty()) return null
        val useBitrate = versions.isNotEmpty() && versions.all { (it.bitrateKbps ?: 0) > 0 }
        fun weight(v: Version): Long = if (useBitrate) (v.bitrateKbps ?: 0).toLong() else v.size
        val bad = versions.firstOrNull { it.fileId == failedFileId }
        if (bad != null) untried.filter { weight(it) < weight(bad) }.maxByOrNull { weight(it) }?.let { return it }
        return untried.minByOrNull { weight(it) }
    }

    companion object {
        const val MAX_AUTOMATIC = 1

        /** The words under "Can't play this": plain, with the player's own message kept small beneath. */
        fun explain(otherVersions: Boolean): String =
            if (otherVersions) "This version wouldn't open. Another version of it may play."
            else "This wouldn't open. You can try again or go back."
    }
}
