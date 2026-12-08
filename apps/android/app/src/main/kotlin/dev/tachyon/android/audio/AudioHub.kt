@file:OptIn(androidx.media3.common.util.UnstableApi::class)

package dev.tachyon.android.audio

import android.content.ComponentName
import android.content.Context
import android.net.Uri
import android.os.Bundle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import dev.tachyon.android.data.*
import dev.tachyon.android.util.Urls
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

/** What the mini player and the Now Playing screen draw. */
data class AudioState(
    val hasMedia: Boolean = false,
    val title: String = "",
    val subtitle: String = "",
    val artUrl: String? = null,
    val playing: Boolean = false,
    val positionMs: Long = 0,
    val durationMs: Long = 0,
    val index: Int = 0,
    val count: Int = 0,
    val titles: List<String> = emptyList(),
    val bookId: String? = null,
    val chapterTitle: String? = null,
)

/**
 * App-side handle on [PlaybackService]: connects a [MediaController], loads queues and exposes
 * state for Compose. Audiobook progress is saved to the server while a book plays.
 */
class AudioHub(
    private val context: Context,
    private val scope: CoroutineScope,
    private val api: ApiClient,
    private val conn: () -> Conn,
) {
    var state by mutableStateOf(AudioState()); private set
    var chapters by mutableStateOf<List<BookChapter>>(emptyList()); private set
    /** Called before audio starts, so the activity can ask for the notification permission once. */
    var onStart: (() -> Unit)? = null

    private var controller: MediaController? = null
    private var parts: List<BookPart> = emptyList()
    private var bookDuration: Long = 0
    private var ticker: Job? = null
    private var lastSave = 0L

    private suspend fun connect(): MediaController {
        controller?.let { return it }
        val token = SessionToken(context, ComponentName(context, PlaybackService::class.java))
        val future = MediaController.Builder(context, token).buildAsync()
        val c = suspendCancellableCoroutine<MediaController> { cont ->
            future.addListener({ runCatching { future.get() }.fold({ cont.resume(it) }, { cont.resumeWithException(it) }) }, ContextCompat.getMainExecutor(context))
            cont.invokeOnCancellation { future.cancel(true) }
        }
        c.addListener(object : Player.Listener {
            override fun onEvents(player: Player, events: Player.Events) { refresh() }
        })
        controller = c
        ticker = scope.launch { while (true) { delay(500); refresh(); maybeSave() } }
        return c
    }

    private fun mediaUri(url: String): Uri {
        val c = conn()
        return Uri.parse(Urls.media(c.baseUrl, url, c.token) ?: url)
    }

    fun playTracks(items: List<QueueItem>, startIndex: Int) {
        if (items.isEmpty()) return
        scope.launch {
            onStart?.invoke()
            val c = connect()
            parts = emptyList(); chapters = emptyList()
            val conn = conn()
            val media = items.map { t ->
                val extras = Bundle().apply { t.replayGain?.let { g -> (g.trackGain ?: g.albumGain)?.let { putDouble(PlaybackService.EXTRA_GAIN_DB, it) } } }
                MediaItem.Builder().setMediaId(AudioQueueLogic.mediaId(t)).setUri(mediaUri(t.url))
                    .setMediaMetadata(
                        MediaMetadata.Builder().setTitle(t.title).setArtist(t.artist).setAlbumTitle(t.album)
                            .setArtworkUri(Urls.media(conn.baseUrl, t.art, conn.token, 480)?.let(Uri::parse)).setExtras(extras).build(),
                    ).build()
            }
            c.setMediaItems(media, startIndex.coerceIn(0, media.lastIndex), 0L)
            c.prepare(); c.play()
        }
    }

    fun playBook(book: BookDetail) {
        val bp = AudioQueueLogic.bookParts(book)
        if (bp.isEmpty()) return
        scope.launch {
            onStart?.invoke()
            val c = connect()
            parts = bp; chapters = book.chapters; bookDuration = book.durationMs ?: bp.sumOf { it.durationMs }
            val conn = conn()
            val art = Urls.media(conn.baseUrl, book.art.poster ?: book.art.thumb, conn.token, 480)?.let(Uri::parse)
            val media = bp.map { p ->
                MediaItem.Builder().setMediaId("book:${book.id}:${p.index}").setUri(mediaUri(p.url))
                    .setMediaMetadata(MediaMetadata.Builder().setTitle(book.title).setArtist(book.author).setAlbumTitle(p.title.takeIf { bp.size > 1 }).setArtworkUri(art).build()).build()
            }
            val (i, off) = AudioQueueLogic.locate(bp, AudioQueueLogic.resumeMs(book))
            c.setMediaItems(media, i, off)
            c.prepare(); c.play()
        }
    }

    fun toggle() { controller?.let { if (it.isPlaying) it.pause() else it.play() } }
    fun next() { controller?.seekToNextMediaItem() }
    fun previous() {
        val c = controller ?: return
        val (idx, pos) = AudioQueueLogic.previousTarget(c.currentPosition, c.currentMediaItemIndex)
        c.seekTo(idx, pos)
    }
    fun skipTo(index: Int) { controller?.seekTo(index, 0L) }
    fun seekBy(deltaMs: Long) { controller?.let { it.seekTo((it.currentPosition + deltaMs).coerceAtLeast(0)) } }

    /** Seeks within the current track, or across parts of an audiobook (position is global then). */
    fun seekTo(positionMs: Long) {
        val c = controller ?: return
        if (parts.size > 1) { val (i, off) = AudioQueueLogic.locate(parts, positionMs); c.seekTo(i, off) } else c.seekTo(positionMs)
    }

    fun seekToChapter(ch: BookChapter) = seekTo(ch.startMs)

    fun stop() {
        saveProgress(force = true)
        controller?.run { stop(); clearMediaItems() }
        state = AudioState()
    }

    private fun refresh() {
        val c = controller ?: return
        val item = c.currentMediaItem
        if (item == null) { if (state.hasMedia) state = AudioState(); return }
        val md = item.mediaMetadata
        val bookId = item.mediaId.takeIf { it.startsWith("book:") }?.split(':')?.getOrNull(1)
        val idx = c.currentMediaItemIndex
        val pos = if (bookId != null) AudioQueueLogic.global(parts, idx, c.currentPosition) else c.currentPosition
        val dur = if (bookId != null) bookDuration else c.duration.takeIf { it > 0 } ?: 0L
        state = AudioState(
            hasMedia = true,
            title = md.title?.toString().orEmpty(),
            subtitle = md.artist?.toString().orEmpty(),
            artUrl = md.artworkUri?.toString(),
            playing = c.isPlaying,
            positionMs = pos, durationMs = dur, index = idx, count = c.mediaItemCount,
            titles = if (bookId == null) (0 until c.mediaItemCount).map { c.getMediaItemAt(it).mediaMetadata.title?.toString().orEmpty() } else emptyList(),
            bookId = bookId,
            chapterTitle = bookId?.let { AudioQueueLogic.chapterAt(chapters, pos)?.title },
        )
    }

    private fun maybeSave() {
        val now = System.currentTimeMillis()
        if (state.bookId != null && state.playing && now - lastSave > 15_000) saveProgress()
    }

    private fun saveProgress(force: Boolean = false) {
        val s = state
        val id = s.bookId ?: return
        if (!force && !s.playing) return
        lastSave = System.currentTimeMillis()
        val pct = AudioQueueLogic.percent(s.positionMs, s.durationMs)
        scope.launch { runCatching { api.saveBookProgress(id, s.positionMs, pct) } }
    }
}
