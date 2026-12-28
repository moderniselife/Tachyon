package dev.tachyon.android.util

/**
 * Picking up where the viewer left off after the server restarted. A restart wipes the playing sessions, so
 * a player that keeps asking for the old one gets nothing. Pure: the player asks [decide] and does what it says.
 * The same numbers and words are in every app (see `session_ended` in docs/api.md).
 */
object ResumeAfterRestart {
    /** Shown while the new session starts, in place of "Still starting". */
    const val NOTICE = "Tachyon restarted, picking up where you left off"
    const val GIVE_UP = "Tachyon restarted and couldn't pick up where you left off. Go back and press play again."

    /** After a restart warning, this long with nothing coming from the player means the session is gone. */
    const val SILENCE_MS = 10_000L
    /** New sessions tried in a row (without a picture in between) before giving up. */
    const val MAX_TRIES = 4
    /** Wait before the n-th new session. */
    val BACKOFF_MS = longArrayOf(0, 2_000, 5_000, 10_000)

    sealed interface Decision {
        data object Wait : Decision
        data class Restart(val atMs: Long, val delayMs: Long) : Decision
        data object GiveUp : Decision
    }

    /**
     * [endedByServer]: the server said `session_ended` (410). [warned]: a restart warning was shown during this play.
     * [silentMs]: how long nothing has come from the player. [tries]: new sessions already tried since the last picture.
     */
    fun decide(endedByServer: Boolean, warned: Boolean, silentMs: Long, tries: Int, positionMs: Long): Decision {
        val trigger = endedByServer || (warned && silentMs >= SILENCE_MS)
        if (!trigger) return Decision.Wait
        if (tries >= MAX_TRIES) return Decision.GiveUp
        return Decision.Restart(positionMs.coerceAtLeast(0), BACKOFF_MS[tries.coerceIn(0, BACKOFF_MS.size - 1)])
    }
}
