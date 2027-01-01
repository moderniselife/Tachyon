package dev.tachyon.android.util

/**
 * What to do when someone pressed play after a pause and nothing starts. After a long pause the player's
 * connections to the server can be dead without it knowing (Wi-Fi sleeps, a router forgets an idle connection),
 * and it can wait for them for half a minute; pausing and playing again used to be the cure. So: five seconds
 * without moving, ask the player to load again from here; twelve, open the stream again (a new session).
 */
object ResumeWatch {
    enum class Action { WAIT, NUDGE, REOPEN }

    const val NUDGE_AFTER = 5
    const val REOPEN_AFTER = 12

    /**
     * Whether there is a stalled stream to recover at all: only after a picture has played. The first load also
     * sits at the resume position wanting to play, and on a slow source that takes a while.
     */
    fun arms(started: Boolean, positionMs: Long): Boolean = started && positionMs > 0

    /** [elapsed] seconds since play was pressed; [moved] the picture has moved on; [nudged] the player was already asked. */
    fun next(elapsed: Int, moved: Boolean, nudged: Boolean): Action = when {
        moved -> Action.WAIT
        elapsed >= REOPEN_AFTER -> Action.REOPEN
        elapsed >= NUDGE_AFTER && !nudged -> Action.NUDGE
        else -> Action.WAIT
    }
}
