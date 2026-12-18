package dev.tachyon.android.data

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.Serializable
import java.io.File
import java.io.IOException
import java.time.Instant

// ---- wire types (docs/api.md, "Offline downloads") ----

@Serializable
data class DownloadSubtitle(val index: Int, val language: String? = null, val title: String? = null, val url: String)

/** One server-side download job (`GET /downloads`). */
@Serializable
data class ServerDownload(
    val id: String,
    val titleId: String,
    val kind: String = "movie",
    val title: String,
    val subtitle: String? = null,
    val art: Art? = null,
    val year: Int? = null,
    val quality: String,
    val requestedQuality: String = "",
    /** queued | preparing | ready | failed */
    val state: String,
    val progress: Double = 0.0,
    val sizeBytes: Long? = null,
    val estimatedBytes: Long? = null,
    val durationMs: Long? = null,
    val fileUrl: String? = null,
    val subtitles: List<DownloadSubtitle> = emptyList(),
    val error: String? = null,
    val expiresAt: String? = null,
)

@Serializable
data class NewDownloadBody(val quality: String, val profile: DeviceProfile, val fileId: String? = null)

@Serializable
data class OfflineProgressBody(val positionMs: Long, val played: Boolean, val at: String)

// ---- what is kept on the device ----

/** A subtitle file kept next to a download. */
@Serializable
data class LocalSub(val language: String? = null, val title: String? = null, val file: String)

/** Where a download is: asking the server, copying the file, or on the device. */
object Phase {
    const val PREPARING = "preparing"
    const val DOWNLOADING = "downloading"
    const val DONE = "done"
    const val FAILED = "failed"
}

@Serializable
data class OfflineItem(
    val jobId: String,
    val titleId: String,
    val kind: String = "movie",
    val title: String,
    val subtitle: String? = null,
    /** Artwork colours (images can't be loaded with no network). */
    val bg: String = "#1A1E2A",
    val ink: String = "#F2F4F8",
    val quality: String = "original",
    val sizeBytes: Long = 0,
    val durationMs: Long? = null,
    val phase: String = Phase.PREPARING,
    /** 0..1 of the current phase (server conversion, then the copy to the device). */
    val progress: Double = 0.0,
    val error: String? = null,
    /** File name inside the offline folder, once copied. */
    val file: String? = null,
    val subtitleFiles: List<LocalSub> = emptyList(),
    val positionMs: Long = 0,
    val played: Boolean = false,
    val addedAt: Long = 0,
) {
    val done get() = phase == Phase.DONE && file != null
}

/** A watch that happened offline, waiting to be sent. The newest per title wins on the server too. */
@Serializable
data class PendingProgress(val titleId: String, val positionMs: Long, val played: Boolean, val at: String)

@Serializable
data class OfflineIndex(val items: List<OfflineItem> = emptyList(), val pending: List<PendingProgress> = emptyList())

// ---- pure rules ----

object OfflineLogic {
    /** The server's ladder: label, hint and video+audio kbit/s (null = the source file). */
    data class Rung(val id: String, val label: String, val hint: String, val kbps: Int?)

    val RUNGS = listOf(
        Rung("original", "Original", "The file as it is", null),
        Rung("high", "High", "1080p, up to 8 Mbps", 8000 + 128),
        Rung("medium", "Medium", "720p, up to 4 Mbps", 4000 + 128),
        Rung("low", "Low", "480p, up to 1.5 Mbps", 1500 + 96),
    )

    fun label(quality: String) = RUNGS.firstOrNull { it.id == quality }?.label ?: quality.replaceFirstChar { it.uppercase() }

    /** Estimated bytes of a download before the server made it, like the server's own estimate. */
    fun estimateBytes(quality: String, durationMs: Long?, originalBytes: Long? = null): Long? {
        val rung = RUNGS.firstOrNull { it.id == quality } ?: return null
        val kbps = rung.kbps ?: return originalBytes
        if (durationMs == null || durationMs <= 0) return null
        return Math.round(kbps * 1000.0 / 8.0 * (durationMs / 1000.0) * 1.03)
    }

    fun size(bytes: Long): String {
        if (bytes <= 0) return "0 B"
        val units = listOf("B", "kB", "MB", "GB", "TB")
        var v = bytes.toDouble()
        var i = 0
        while (v >= 1000 && i < units.lastIndex) { v /= 1000; i++ }
        return if (i == 0) "${bytes} B" else "%.1f %s".format(java.util.Locale.US, v, units[i])
    }

    /** The "Download on Wi-Fi only" rule: may a transfer run on this network? */
    fun networkAllowed(wifiOnly: Boolean, online: Boolean, metered: Boolean): Boolean = online && !(wifiOnly && metered)

    /** Keep this much free after a download, so the device (a TV with a few GB) never runs out completely. */
    const val SPACE_RESERVE = 300_000_000L

    /** Is there room for [needed] more bytes with [free] bytes left? Unknown sizes always fit. */
    fun hasRoom(free: Long, needed: Long): Boolean = needed <= 0 || free - needed >= SPACE_RESERVE

    /** The message when a download does not fit. */
    fun noRoomMessage(free: Long, needed: Long): String =
        "Not enough space on this device: it needs ${size(needed)} and ${size(free.coerceAtLeast(0))} is free. Remove a download or pick a lower quality."

    /** `Range` header to resume a partly copied file; null to start from the beginning. */
    fun resumeRange(have: Long): String? = if (have > 0) "bytes=$have-" else null

    /** Watched once 92% in, or within 3 minutes of the end of anything over 30 minutes (the server's rule). */
    fun finished(positionMs: Long, durationMs: Long?): Boolean {
        if (durationMs == null || durationMs <= 0) return false
        return positionMs * 100 >= durationMs * 92 || (durationMs > 30 * 60_000 && durationMs - positionMs <= 3 * 60_000)
    }

    /** What to show for an item's state, in one line. */
    fun status(i: OfflineItem): String = when (i.phase) {
        Phase.PREPARING -> if (i.progress <= 0.0) "Waiting for the server" else "Server is preparing ${(i.progress * 100).toInt()}%"
        Phase.DOWNLOADING -> "Downloading ${(i.progress * 100).toInt()}%"
        Phase.FAILED -> "Failed" + (i.error?.let { ": $it" } ?: "")
        else -> "On this device"
    }

    /** Absolute http(s) URL for a server-relative one. */
    fun absolute(base: String, url: String): String =
        if (url.startsWith("http://") || url.startsWith("https://")) url else base.trimEnd('/') + (if (url.startsWith("/")) url else "/$url")

    /** File extension for a download: the served path's, else mp4. */
    fun extension(url: String): String {
        val path = url.substringBefore('?').substringAfterLast('/')
        val ext = path.substringAfterLast('.', "").lowercase()
        return if (ext in setOf("mp4", "m4v", "mkv", "mov", "webm")) ext else "mp4"
    }

    fun iso(millis: Long): String = Instant.ofEpochMilli(millis).toString()

    /** Items shown first: unfinished ones, then by title. */
    fun sorted(items: List<OfflineItem>): List<OfflineItem> =
        items.sortedWith(compareBy<OfflineItem>({ it.done }, { it.title.lowercase() }, { it.subtitle.orEmpty() }))

    /** Total bytes of finished downloads. */
    fun used(items: List<OfflineItem>): Long = items.filter { it.done }.sumOf { it.sizeBytes }
}

// ---- the local library ----

/**
 * The downloads kept on this device and the progress waiting to be sent, as one JSON file in
 * [dir]. Everything works with no network: this is what the offline screens read.
 */
class OfflineStore(val dir: File) {
    private val file = File(dir, "index.json")
    private val lock = Any()
    private val _index = MutableStateFlow(load())
    val index: StateFlow<OfflineIndex> = _index

    init { dir.mkdirs() }

    private fun load(): OfflineIndex = runCatching { TachyonJson.decodeFromString(OfflineIndex.serializer(), file.readText()) }.getOrDefault(OfflineIndex())

    private fun update(block: (OfflineIndex) -> OfflineIndex) = synchronized(lock) {
        val next = block(_index.value)
        if (next != _index.value) {
            dir.mkdirs()
            val tmp = File(dir, "index.json.tmp")
            tmp.writeText(TachyonJson.encodeToString(OfflineIndex.serializer(), next))
            if (!tmp.renameTo(file)) { file.delete(); tmp.renameTo(file) }
            _index.value = next
        }
    }

    fun get(jobId: String): OfflineItem? = _index.value.items.firstOrNull { it.jobId == jobId }
    fun forTitle(titleId: String): OfflineItem? = _index.value.items.firstOrNull { it.titleId == titleId && it.phase != Phase.FAILED }
    fun fileOf(item: OfflineItem): File? = item.file?.let { File(dir, it) }?.takeIf { it.exists() }

    fun put(item: OfflineItem) = update { idx -> idx.copy(items = idx.items.filter { it.jobId != item.jobId } + item) }

    fun patch(jobId: String, change: (OfflineItem) -> OfflineItem) = update { idx ->
        idx.copy(items = idx.items.map { if (it.jobId == jobId) change(it) else it })
    }

    /** Forgets a download and deletes its files. */
    fun remove(jobId: String) {
        update { idx -> idx.copy(items = idx.items.filter { it.jobId != jobId }) }
        dir.listFiles()?.filter { it.name.startsWith("$jobId.") }?.forEach { it.delete() }
    }

    /** A watch at [positionMs] of [titleId] at time [atMillis]; the latest report per title is the one kept. */
    fun recordProgress(titleId: String, positionMs: Long, played: Boolean, atMillis: Long) = update { idx ->
        val items = idx.items.map {
            if (it.titleId == titleId) it.copy(positionMs = if (played) 0 else positionMs.coerceAtLeast(0), played = played) else it
        }
        val pending = idx.pending.filter { it.titleId != titleId } + PendingProgress(titleId, if (played) 0 else positionMs.coerceAtLeast(0), played, OfflineLogic.iso(atMillis))
        idx.copy(items = items, pending = pending)
    }

    fun ack(p: PendingProgress) = update { idx -> idx.copy(pending = idx.pending - p) }
}

/** Sends queued offline progress, oldest first. Stops at the first network failure, keeps what failed. */
object OfflineSync {
    /** Returns how many reports were sent. */
    suspend fun flush(store: OfflineStore, send: suspend (PendingProgress) -> Unit): Int {
        var sent = 0
        for (p in store.index.value.pending.sortedBy { it.at }) {
            try {
                send(p)
                store.ack(p)
                sent++
            } catch (e: CancellationException) {
                throw e
            } catch (e: ApiException) {
                // the title is gone or no longer allowed: the report can never be delivered
                if (e.status == 404 || e.status == 403) store.ack(p) else return sent
            } catch (e: IOException) {
                return sent
            }
        }
        return sent
    }
}

/** Copies a server file to disk, resuming a partial one. */
object Downloader {
    /**
     * Copies the body of [open] (called with the range to ask for) into [target], appending to a
     * partial copy when the server answers 206. Returns the final size.
     */
    suspend fun copy(open: suspend (range: String?) -> okhttp3.Response, target: File, onProgress: (done: Long, total: Long) -> Unit): Long {
        val have = if (target.exists()) target.length() else 0L
        val resp = open(OfflineLogic.resumeRange(have))
        resp.use { r ->
            if (r.code == 416) {
                // asked past the end: the partial file is already whole
                return target.length()
            }
            if (!r.isSuccessful) throw ApiException(r.code, "http_${r.code}", r.message.ifBlank { "Download failed" })
            val append = r.code == 206 && have > 0
            val start = if (append) have else 0L
            val body = r.body ?: throw IOException("empty response")
            val total = start + body.contentLength().coerceAtLeast(0)
            var done = start
            target.parentFile?.mkdirs()
            java.io.FileOutputStream(target, append).use { out ->
                body.byteStream().use { input ->
                    val buf = ByteArray(64 * 1024)
                    var lastReport = 0L
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        done += n
                        if (done - lastReport >= 256 * 1024) { lastReport = done; onProgress(done, total) }
                    }
                }
            }
            onProgress(done, total.coerceAtLeast(done))
            return done
        }
    }
}
