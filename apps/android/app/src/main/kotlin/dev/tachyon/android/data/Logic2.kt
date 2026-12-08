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

    /** Credits have started (and the item is not yet over). */
    fun creditsActive(m: Markers?, positionMs: Long, durationMs: Long): Boolean {
        val c = m?.creditsStartMs ?: return false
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
