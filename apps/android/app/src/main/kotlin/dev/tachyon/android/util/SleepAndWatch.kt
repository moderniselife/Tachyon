package dev.tachyon.android.util

/** What a person can pick for the player's sleep timer. */
enum class SleepChoice(val label: String, val minutes: Int) {
    Off("Off", 0), EndOfItem("After this episode", 0),
    Min15("15 minutes", 15), Min30("30 minutes", 30), Min45("45 minutes", 45), Min60("60 minutes", 60), Min90("90 minutes", 90),
}

/**
 * The sleep timer of one play session (it is dropped when the player is left). "After this episode" fires when the
 * current episode (or film) ends; a number of minutes fires that long after it was picked, whatever is playing.
 */
class SleepTimer(private val now: () -> Long = System::currentTimeMillis) {
    var choice: SleepChoice = SleepChoice.Off
        private set
    private var setAt = 0L

    fun set(c: SleepChoice) { choice = c; setAt = now() }
    fun clear() { choice = SleepChoice.Off }

    /** A timed choice has run out. */
    fun due(): Boolean = choice.minutes > 0 && now() - setAt >= choice.minutes * 60_000L

    /** The episode or film just ended: "After this episode" and a spent timer both mean stop here. */
    fun stopsAtEnd(): Boolean = choice == SleepChoice.EndOfItem || due()

    /** Whole minutes left of a timed choice, for the button's label. */
    fun minutesLeft(): Int? = if (choice.minutes > 0) ((choice.minutes * 60_000L - (now() - setAt) + 59_999L) / 60_000L).toInt().coerceAtLeast(0) else null

    fun label(): String? = when {
        choice == SleepChoice.Off -> null
        choice == SleepChoice.EndOfItem -> "Sleep: end of episode"
        else -> "Sleep: ${minutesLeft()} min"
    }
}

/**
 * "Are you still watching?": counts episodes that started by themselves in a row. Any press or touch in the player
 * starts the count again. After [limit] of them the next one waits for an answer instead of starting.
 */
class StillWatching(var enabled: Boolean = true, var limit: Int = DEFAULT) {
    var autoplayed = 0
        private set

    /** The person did something in the player. */
    fun interact() { autoplayed = 0 }

    /** The next episode is about to start by itself: true means ask first. */
    fun shouldAsk(): Boolean = enabled && autoplayed >= limit.coerceAtLeast(1)

    /** The next episode started by itself. */
    fun autoplayStarted() { autoplayed++ }

    companion object {
        const val DEFAULT = 3
        val CHOICES = listOf(2, 3, 4, 5, 6, 8, 10, 12)
        const val ANSWER_SECONDS = 60
        fun valid(n: Int) = if (n in CHOICES) n else DEFAULT
    }
}
