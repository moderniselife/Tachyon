package dev.tachyon.android.data

import kotlin.math.max
import kotlin.math.min

/** Load state shared by every screen. */
sealed interface Load<out T> {
    data object Loading : Load<Nothing>
    /** [code] is the server's `error.code` when it sent one (see Playback errors in docs/api.md). */
    data class Err(val message: String, val code: String? = null) : Load<Nothing>
    data class Ok<T>(val value: T) : Load<T>
}

fun <T, R> Load<T>.map(f: (T) -> R): Load<R> = when (this) {
    is Load.Ok -> Load.Ok(f(value))
    is Load.Err -> this
    Load.Loading -> Load.Loading
}

suspend fun <T> loading(block: suspend () -> T): Load<T> = try {
    Load.Ok(block())
} catch (e: kotlinx.coroutines.CancellationException) {
    throw e
} catch (e: Exception) {
    // the screen shows a short message; the log keeps what actually went wrong
    android.util.Log.w("Tachyon", "load failed", e)
    Load.Err(friendly(e), (e as? ApiException)?.code)
}

fun friendly(e: Throwable): String = when (e) {
    is ApiException -> e.message
    is java.net.UnknownHostException -> "Can't find that server. Check the address."
    is java.net.ConnectException, is java.net.SocketTimeoutException -> "Can't reach the server."
    else -> e.message ?: "Something went wrong."
}

/** Cursor paging for library grids: keeps items, ignores overlapping loads. */
class Pager<T>(private val fetch: suspend (cursor: String?) -> Page<T>) {
    var items: List<T> = emptyList(); private set
    var cursor: String? = null; private set
    var done: Boolean = false; private set
    var loading: Boolean = false; private set

    fun reset() { items = emptyList(); cursor = null; done = false; loading = false }

    /** Starts from a page already read: the next load carries on from [nextCursor]. */
    fun seed(first: List<T>, nextCursor: String?) { items = first; cursor = nextCursor; done = nextCursor == null }

    /** Returns true if it loaded a page. */
    suspend fun loadMore(): Boolean {
        if (loading || done) return false
        loading = true
        return try {
            val page = fetch(cursor)
            items = items + page.items
            cursor = page.nextCursor
            done = page.nextCursor == null
            true
        } finally {
            loading = false
        }
    }
}

/** Playback decisions kept free of Android types so they can be unit-tested. */
object PlaybackLogic {
    const val PROGRESS_INTERVAL_MS = 10_000L
    const val NEXT_PROMPT_BEFORE_END_MS = 20_000L
    const val COUNTDOWN_SECONDS = 10

    fun shouldPromptNext(positionMs: Long, durationMs: Long, hasNext: Boolean): Boolean =
        hasNext && durationMs > 0 && durationMs - positionMs <= NEXT_PROMPT_BEFORE_END_MS

    /**
     * Play/pause (Select on the remote) pauses whenever playback is meant to be running, not only
     * when frames are moving: while the player is buffering (a slow start, a seek, a stall)
     * `isPlaying` is false even though it will play on, and treating that as "paused" made the
     * first press a no-op that only showed the controls.
     */
    fun pauseOnToggle(playWhenReady: Boolean, isPlaying: Boolean, ended: Boolean): Boolean =
        !ended && (isPlaying || playWhenReady)

    /** A held remote key sends the same KeyDown again and again (repeatCount above 0). Pause/play must act on
     *  the first only: each repeat flipped it back, so Select paused for a split second and then resumed. */
    fun isFreshPress(repeatCount: Int): Boolean = repeatCount == 0

    fun seek(positionMs: Long, deltaMs: Long, durationMs: Long): Long =
        max(0L, if (durationMs > 0) min(positionMs + deltaMs, durationMs) else positionMs + deltaMs)

    const val SEEK_BURST_MS = 3_000L

    /** On a remote, Left/Right keep skipping (even with the controls showing) while the last skip was
     *  under [SEEK_BURST_MS] ago. Any other key, or a pause of 3 s, hands Left/Right back to the buttons. */
    fun keepSeeking(controlsShown: Boolean, lastSeekAtMs: Long, nowMs: Long): Boolean =
        !controlsShown || (lastSeekAtMs > 0 && nowMs - lastSeekAtMs < SEEK_BURST_MS)

    /** Resume position: ignore tiny leftovers at the start and the last seconds of an item. */
    fun resumeAt(startMs: Long, durationMs: Long?): Long = when {
        startMs < 5_000 -> 0
        durationMs != null && durationMs > 0 && durationMs - startMs < 15_000 -> 0
        else -> startMs
    }

    fun fraction(positionMs: Long, durationMs: Long): Float =
        if (durationMs <= 0) 0f else (positionMs.toFloat() / durationMs).coerceIn(0f, 1f)
}

/** Groups a flat children list into display sections (season picker uses seasons, episodes list uses episodes). */
object TitleLogic {
    /** A season's list: the library's episodes in their order, each aired one it's missing placed
     *  before the first episode numbered after it (as on the web and Apple). Each slot is either an
     *  episode the library has or a missing one. */
    fun slots(have: List<TitleCard>, gaps: List<MissingEpisode>): List<Pair<TitleCard?, MissingEpisode?>> {
        val numbers = have.mapNotNull { it.episodeNumber }.toSet()
        val pending = ArrayDeque(gaps.filter { it.episode !in numbers }.sortedBy { it.episode })
        val out = mutableListOf<Pair<TitleCard?, MissingEpisode?>>()
        for (e in have) {
            val n = e.episodeNumber
            if (n != null) while (pending.isNotEmpty() && pending.first().episode < n) out += null to pending.removeFirst()
            out += e to null
        }
        pending.forEach { out += null to it }
        return out
    }

    fun heroLabel(next: TitleCard?, fallback: String): String = when {
        next == null -> fallback
        (next.positionMs ?: 0) > 0 -> "Resume ${next.code ?: ""}".trim()
        else -> "Play ${next.code ?: ""}".trim()
    }
}
