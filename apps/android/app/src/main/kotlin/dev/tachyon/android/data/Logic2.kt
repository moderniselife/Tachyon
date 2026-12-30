package dev.tachyon.android.data

import java.time.Instant
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min

/** Skip intro / skip credits / next episode decisions from [Markers]. */
object MarkerLogic {
    const val INTRO_LEAD_MS = 0L

    fun introActive(m: Markers?, positionMs: Long): Boolean {
        val s = m?.introStartMs ?: return false
        val e = m.introEndMs ?: return false
        return e > s && positionMs >= s - INTRO_LEAD_MS && positionMs < e - 1_000
    }

    /**
     * The earliest a credits roll can plausibly start (docs/api.md, "Markers"): films and anything
     * 40 minutes or longer, the last quarter and at most 20 minutes from the end; shorter, the
     * last fifth and at most 5 minutes from the end.
     */
    fun earliestCreditsMs(durationMs: Long): Long =
        if (durationMs >= 40 * 60_000L) max(durationMs * 3 / 4, durationMs - 20 * 60_000L)
        else max(durationMs * 4 / 5, durationMs - 5 * 60_000L)

    /** A credits marker the length allows; an unknown length can't be checked and passes. */
    fun creditsPlausible(creditsStartMs: Long, durationMs: Long): Boolean =
        durationMs <= 0 || (creditsStartMs >= earliestCreditsMs(durationMs) && creditsStartMs < durationMs)

    /** Credits have started (and the item is not yet over). A marker too early to be credits is ignored. */
    fun creditsActive(m: Markers?, positionMs: Long, durationMs: Long): Boolean {
        val c = m?.creditsStartMs ?: return false
        if (!creditsPlausible(c, durationMs)) return false
        return positionMs >= c && (durationMs <= 0 || positionMs < durationMs - 500)
    }

    /** Where "Skip credits" goes: the end, or nothing to skip to when the duration is unknown. */
    fun creditsSkipTarget(durationMs: Long): Long? = durationMs.takeIf { it > 0 }?.let { it - 100 }

    /** The next-episode card shows once credits start, else in the last [PlaybackLogic.NEXT_PROMPT_BEFORE_END_MS]. */
    fun promptNext(m: Markers?, positionMs: Long, durationMs: Long, hasNext: Boolean): Boolean {
        if (!hasNext) return false
        if (creditsActive(m, positionMs, durationMs)) return true
        return PlaybackLogic.shouldPromptNext(positionMs, durationMs, true)
    }
}

/** Where the player's keyboard/remote focus belongs right now. */
enum class PlayerFocus { Menu, Error, Controls, Prompt, Root }

/**
 * Skip intro, Skip credits and Next episode. On a TV the prompt takes the focus by itself, so one OK triggers it,
 * and the rest of the player stays hidden. It never takes the focus from an open panel, the error screen or the
 * controls the person already has up (it waits until they hide).
 */
object PromptLogic {
    /** [skipActive]: a Skip intro/credits button shows. [nextActive]: the Next episode card shows. */
    fun focusTarget(tv: Boolean, menuOpen: Boolean, hasError: Boolean, controls: Boolean, skipActive: Boolean, nextActive: Boolean): PlayerFocus = when {
        menuOpen -> PlayerFocus.Menu
        hasError -> PlayerFocus.Error
        controls -> PlayerFocus.Controls
        skipActive || (tv && nextActive) -> PlayerFocus.Prompt
        else -> PlayerFocus.Root
    }

    /** A TV shows only the focused prompt: Left/Right keep seeking, Up/Down bring the controls back, Back dismisses it. */
    fun showsAlone(tv: Boolean, inPip: Boolean, menuOpen: Boolean, hasError: Boolean, controls: Boolean, skipActive: Boolean, nextActive: Boolean): Boolean =
        tv && !inPip && focusTarget(tv, menuOpen, hasError, controls, skipActive, nextActive) == PlayerFocus.Prompt
}

/** What Back does in the player, in order: close an open menu, leave the update vote, dismiss the lone prompt, hide the controls (TV, playing), then leave. */
enum class BackStep { CloseMenu, LeaveUpdateVote, DismissPrompt, HideControls, Leave }

object BackLogic {
    fun step(menuOpen: Boolean, updateVoteFocused: Boolean, promptAlone: Boolean, tv: Boolean, controls: Boolean, playing: Boolean): BackStep = when {
        menuOpen -> BackStep.CloseMenu
        updateVoteFocused -> BackStep.LeaveUpdateVote
        promptAlone -> BackStep.DismissPrompt
        tv && controls && playing -> BackStep.HideControls
        else -> BackStep.Leave
    }
}

/** Which thumbnail of which sheet shows [positionMs] (docs/api.md, "Trickplay"). */
data class TrickTile(val sheet: Int, val x: Int, val y: Int, val w: Int, val h: Int)

object TrickplayLogic {
    fun tile(m: TrickplayManifest, positionMs: Long): TrickTile? {
        if (m.intervalMs <= 0 || m.columns <= 0 || m.rows <= 0 || m.thumbCount <= 0) return null
        val i = (max(0L, positionMs) / m.intervalMs).toInt().coerceIn(0, m.thumbCount - 1)
        val perSheet = m.columns * m.rows
        val within = i % perSheet
        return TrickTile(i / perSheet, (within % m.columns) * m.tileWidth, (within / m.columns) * m.tileHeight, m.tileWidth, m.tileHeight)
    }

    fun sheetUrl(m: TrickplayManifest, sheet: Int): String = m.sheetUrl.replace("{n}", sheet.toString())
}

/** ISO 8601 helpers for guide and recording times. */
object Iso {
    fun ms(iso: String?): Long? = iso?.let { runCatching { Instant.parse(it).toEpochMilli() }.getOrNull() }
    fun format(ms: Long): String = Instant.ofEpochMilli(ms).toString()
}

/** One programme cell in the guide grid, in dp-free units so it can be tested. */
data class GuideCell(val programme: Programme, val x: Float, val width: Float, val startsBefore: Boolean, val endsAfter: Boolean)

/**
 * Time-to-pixels math of the guide grid. The window is [startMs, endMs); [dpPerMinute] sets the zoom.
 * Programmes are clipped to the window; a cell is never narrower than [minWidth] so titles stay focusable.
 */
class GuideLayout(val startMs: Long, val endMs: Long, val dpPerMinute: Float = 4f, val minWidth: Float = 24f) {
    val totalWidth: Float get() = xFor(endMs)

    fun xFor(timeMs: Long): Float = ((timeMs.coerceIn(startMs, endMs) - startMs) / 60_000f) * dpPerMinute

    fun timeFor(x: Float): Long = startMs + (x / dpPerMinute * 60_000f).toLong()

    /** Null when the programme does not overlap the window. */
    fun cell(p: Programme): GuideCell? {
        val s = Iso.ms(p.start) ?: return null
        val e = Iso.ms(p.stop) ?: return null
        if (e <= startMs || s >= endMs || e <= s) return null
        val x = xFor(s)
        val w = max(minWidth, xFor(e) - x) - GAP
        return GuideCell(p, x, max(minWidth - GAP, w), (s < startMs), (e > endMs))
    }

    fun cells(programmes: List<Programme>): List<GuideCell> =
        programmes.mapNotNull(::cell).sortedBy { it.x }

    /** X of the "now" line, or null when now is outside the window. */
    fun nowX(nowMs: Long): Float? = if (nowMs in startMs until endMs) xFor(nowMs) else null

    /** Time ticks at every [stepMinutes] on the clock, with their x offsets. */
    fun ticks(stepMinutes: Int = 30): List<Pair<Long, Float>> {
        val step = stepMinutes * 60_000L
        var t = ceil(startMs.toDouble() / step).toLong() * step
        val out = mutableListOf<Pair<Long, Float>>()
        while (t < endMs) { out += t to xFor(t); t += step }
        return out
    }

    /** The programme airing at [timeMs] on one channel, if any. */
    fun at(programmes: List<Programme>, timeMs: Long): Programme? = programmes.firstOrNull {
        val s = Iso.ms(it.start); val e = Iso.ms(it.stop)
        s != null && e != null && timeMs in s until e
    }

    companion object {
        const val GAP = 3f

        /** Window of [hours] starting at the half hour before [nowMs]. */
        fun around(nowMs: Long, hoursBefore: Int = 1, hoursAfter: Int = 5, dpPerMinute: Float = 4f): GuideLayout {
            val half = 30 * 60_000L
            val start = floor(nowMs.toDouble() / half).toLong() * half - hoursBefore * 3_600_000L
            return GuideLayout(start, start + (hoursBefore + hoursAfter) * 3_600_000L, dpPerMinute)
        }

        fun progress(p: Programme, nowMs: Long): Float {
            val s = Iso.ms(p.start) ?: return 0f
            val e = Iso.ms(p.stop) ?: return 0f
            return if (e <= s) 0f else ((nowMs - s).toFloat() / (e - s)).coerceIn(0f, 1f)
        }
    }
}

/** Client-side mirror of a server play queue ([PlayQueue]); steps clamp at the ends like the server. */
class QueueState(queue: PlayQueue) {
    val id: String = queue.id
    var items: List<TitleCard> = queue.items; private set
    var index: Int = queue.index.coerceIn(0, max(0, queue.items.size - 1)); private set
    val count: Int get() = max(items.size, 0)
    val current: TitleCard? get() = items.getOrNull(index)
    val hasNext: Boolean get() = index < items.size - 1
    val hasPrevious: Boolean get() = index > 0
    val upcoming: TitleCard? get() = items.getOrNull(index + 1)

    /** Applies a server [QueueStep]; returns the item to play, or null past the end (index unchanged then). */
    fun apply(step: QueueStep): TitleCard? {
        val item = step.item ?: return null
        index = step.index.coerceIn(0, max(0, items.size - 1))
        if (items.getOrNull(index)?.id != item.id) {
            // server moved somewhere our copy disagrees with: trust the server's item
            items = items.toMutableList().also { if (index < it.size) it[index] = item else it.add(item) }
        }
        return item
    }

    /** Position label, "3 of 12". */
    fun label(): String = "${index + 1} of $count"

    companion object {
        /** Request that plays one source, optionally shuffled. */
        fun request(playlistId: String? = null, collectionId: String? = null, titleId: String? = null, shuffle: Boolean = false, startItemId: String? = null) =
            QueueRequest(playlistId = playlistId, collectionId = collectionId, titleId = titleId, shuffle = shuffle.takeIf { it }, startItemId = startItemId)
    }
}

/** Audio queue helpers shared by albums and audiobooks. */
object AudioQueueLogic {
    /** Codecs the device can play directly; sent as the music queue profile. */
    val DIRECT_CODECS = listOf("mp3", "aac", "flac", "opus", "vorbis", "wav")

    fun mediaId(item: QueueItem) = "track:${item.id}"

    /** Index of [startTrackId] in a queue, else the server's index, else 0. */
    fun startIndex(q: MusicQueue, startTrackId: String? = null): Int {
        val byId = startTrackId?.let { id -> q.items.indexOfFirst { it.id == id } }?.takeIf { it >= 0 }
        return (byId ?: q.index).coerceIn(0, max(0, q.items.size - 1))
    }

    /** Where the previous-button should go: restart the track when more than 3 s in, else the previous one. */
    fun previousTarget(positionMs: Long, index: Int): Pair<Int, Long> =
        if (positionMs > 3_000 || index <= 0) index to 0L else index - 1 to 0L

    /** Locates a global audiobook position in its parts: (part index, offset inside the part). */
    fun locate(parts: List<BookPart>, globalMs: Long): Pair<Int, Long> {
        if (parts.isEmpty()) return 0 to max(0L, globalMs)
        val i = parts.indexOfLast { it.startMs <= globalMs }.coerceAtLeast(0)
        val offset = (globalMs - parts[i].startMs).coerceIn(0, max(0L, parts[i].durationMs))
        return i to offset
    }

    /** The audio files of an audiobook: its parts, or the single file as one part. */
    fun bookParts(book: BookDetail): List<BookPart> = when {
        book.parts.isNotEmpty() -> book.parts.sortedBy { it.index }
        book.fileUrl != null -> listOf(BookPart(0, book.title, book.durationMs ?: 0, 0, book.fileUrl, book.mime.ifBlank { "audio/mp4" }))
        else -> emptyList()
    }

    /** Global position of a part-relative position. */
    fun global(parts: List<BookPart>, partIndex: Int, offsetMs: Long): Long = (parts.getOrNull(partIndex)?.startMs ?: 0L) + offsetMs

    /** The chapter playing at [globalMs]. */
    fun chapterAt(chapters: List<BookChapter>, globalMs: Long): BookChapter? = chapters.lastOrNull { it.startMs <= globalMs } ?: chapters.firstOrNull()

    /** A resume position stored as milliseconds text; anything else (an EPUB CFI) is ignored. */
    fun resumeMs(book: BookDetail): Long = book.resume?.position?.toLongOrNull()?.takeIf { !(book.resume.finished) } ?: 0L

    fun percent(globalMs: Long, durationMs: Long?): Double =
        if (durationMs == null || durationMs <= 0) 0.0 else min(1.0, max(0.0, globalMs.toDouble() / durationMs))
}

/** Photo timeline helpers. */
object PhotoLogic {
    private val months = listOf("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")

    /** "2024-05-17T10:00:00Z" -> "2024-05"; blank when the date is unusable. */
    fun monthKey(takenAt: String): String = takenAt.take(7).takeIf { Regex("\\d{4}-\\d{2}").matches(it) } ?: ""

    /** "2024-05" -> "May 2024". */
    fun monthLabel(key: String): String {
        if (key.isBlank()) return "Undated"
        val m = key.substring(5, 7).toIntOrNull()?.takeIf { it in 1..12 } ?: return key
        return "${months[m - 1]} ${key.take(4)}"
    }

    /** Index of the first photo of each month, so a grid can insert headers. */
    fun headers(photos: List<PhotoCard>): Map<Int, String> {
        val out = linkedMapOf<Int, String>()
        var last: String? = null
        photos.forEachIndexed { i, p ->
            val k = monthKey(p.takenAt)
            if (k != last) { out[i] = monthLabel(k); last = k }
        }
        return out
    }

    /** Screen-sized upright JPEG for the viewer. */
    fun largeUrl(id: String) = "/api/v1/photos/$id/image?w=1920"
}

/** Live TV's Networks tab: what is airing, and which airing leads the page. Pure, so it can be tested. */
object LiveNetworksLogic {
    /** A channel and the programme it is airing right now. */
    data class Featured(val channel: Channel, val programme: Programme)

    /** What a channel is airing at [nowMs] (the guide's "now" can lag a refresh behind). */
    fun airing(c: Channel, nowMs: Long): Programme? {
        val p = c.now ?: return null
        val s = Iso.ms(p.start) ?: return null
        val e = Iso.ms(p.stop) ?: return null
        return if (s <= nowMs && e > nowMs) p else null
    }

    private fun isSport(p: Programme) = p.categories.any { it.contains("sport", ignoreCase = true) }
    private fun isMovie(p: Programme) = p.categories.any { it.contains("movie", ignoreCase = true) || it.contains("film", ignoreCase = true) }

    /**
     * The airing for the big card at the top: live sport or a film that has a picture (one that is well
     * under way but not nearly over first), else what a favourite channel is showing, else anything with
     * a picture, else anything on. Same choice as the web app.
     */
    fun pickFeatured(channels: List<Channel>, nowMs: Long, favouriteNetworks: Set<String> = emptySet()): Featured? {
        val live = channels.mapNotNull { c -> airing(c, nowMs)?.let { Featured(c, it) } }
        fun art(f: Featured) = !f.programme.icon.isNullOrBlank()
        fun sweet(f: Featured): Int { val x = GuideLayout.progress(f.programme, nowMs); return if (x in 0.1f..0.85f) 0 else 1 }
        fun best(list: List<Featured>, key: (Featured) -> Int) = list.sortedBy(key).firstOrNull()
        val headline = live.filter { art(it) && (isSport(it.programme) || isMovie(it.programme)) }
        best(headline) { sweet(it) * 2 + if (isSport(it.programme)) 0 else 1 }?.let { return it }
        val fav = live.filter { it.channel.favourite || (it.channel.network?.id?.let { id -> id in favouriteNetworks } == true) }
        return best(fav) { if (art(it)) 0 else 1 } ?: best(live) { if (art(it)) 0 else 1 }
    }

    /** "5 channels · 4 on now" */
    fun counts(n: LiveNetwork): String = "${n.channelCount} ${if (n.channelCount == 1) "channel" else "channels"} · ${n.onNowCount} on now"

    /** "15 networks · 10,174 channels · on now across free-to-air and your own channels" */
    fun subtitle(networks: List<LiveNetwork>): String {
        val ch = networks.sumOf { it.channelCount }
        fun n(x: Int) = java.text.NumberFormat.getIntegerInstance(java.util.Locale.US).format(x)
        return "${networks.size} ${if (networks.size == 1) "network" else "networks"} · ${n(ch)} ${if (ch == 1) "channel" else "channels"} · on now across free-to-air and your own channels"
    }

    /** `#rrggbb` as an ARGB int, or null when it is not one (the viewer's accent is used then). */
    fun colour(hex: String?): Long? {
        val h = hex?.trim()?.removePrefix("#") ?: return null
        if (h.length != 6) return null
        return h.toLongOrNull(16)?.let { 0xFF000000L or it }
    }

    /** The server's address for a channel's logo: tuner addresses are often LAN-only, so http(s) logos go through it. */
    fun logoPath(channelId: String, logo: String?): String? = when {
        logo.isNullOrBlank() || channelId.isBlank() -> null
        logo.startsWith("http://") || logo.startsWith("https://") -> "/api/v1/livetv/channels/$channelId/logo"
        else -> logo
    }
}
