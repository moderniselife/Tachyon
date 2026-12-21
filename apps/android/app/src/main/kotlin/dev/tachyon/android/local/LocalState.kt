package dev.tachyon.android.local

import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.File

/** Where someone is in one local file. Kept on the device only. */
@Serializable
data class LocalProgress(val positionMs: Long = 0, val durationMs: Long = 0, val watched: Boolean = false, val updatedAt: Long = 0)

/**
 * Watched and resume points for local files, by item id (so a rescan keeps them). A file counts as
 * watched once 90% of it has played.
 */
class LocalStateStore(private val file: File, private val now: () -> Long = System::currentTimeMillis) {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }
    private val map: MutableMap<String, LocalProgress> =
        runCatching { json.decodeFromString<Map<String, LocalProgress>>(file.readText()).toMutableMap() }.getOrDefault(mutableMapOf())

    @Synchronized fun get(id: String): LocalProgress? = map[id]

    /** Call while playing and when stopping. Under 10 seconds in is not worth resuming. */
    @Synchronized
    fun record(id: String, positionMs: Long, durationMs: Long) {
        val done = durationMs > 0 && positionMs * 100 >= durationMs * WATCHED_PERCENT
        val old = map[id]
        map[id] = LocalProgress(
            positionMs = if (done) 0 else positionMs,
            durationMs = durationMs,
            watched = done || old?.watched == true,
            updatedAt = now(),
        )
        save()
    }

    @Synchronized
    fun setWatched(id: String, watched: Boolean) {
        val old = map[id] ?: LocalProgress()
        map[id] = old.copy(watched = watched, positionMs = 0, updatedAt = now())
        save()
    }

    /** Where to start: the saved point, or the start when there's nothing worth resuming. */
    @Synchronized
    fun resumeAt(id: String): Long = map[id]?.positionMs?.takeIf { it >= MIN_RESUME_MS } ?: 0

    /** Started and not finished, most recently played first. */
    @Synchronized
    fun continueWatching(items: List<LocalItem>): List<LocalItem> {
        val byId = items.associateBy { it.id }
        return map.entries
            .filter { it.value.positionMs >= MIN_RESUME_MS && !it.value.watched && byId[it.key]?.kind != Kind.TRACK }
            .sortedByDescending { it.value.updatedAt }
            .mapNotNull { byId[it.key] }
    }

    /** Items that went from the library (removed drive) stop taking space. */
    @Synchronized
    fun forget(ids: Collection<String>) { if (map.keys.removeAll(ids.toSet())) save() }

    private fun save() {
        file.parentFile?.mkdirs()
        val tmp = File(file.parentFile, file.name + ".tmp")
        tmp.writeText(json.encodeToString<Map<String, LocalProgress>>(map))
        if (!tmp.renameTo(file)) { file.delete(); tmp.renameTo(file) }
    }

    companion object {
        const val WATCHED_PERCENT = 90
        const val MIN_RESUME_MS = 10_000L
    }
}
