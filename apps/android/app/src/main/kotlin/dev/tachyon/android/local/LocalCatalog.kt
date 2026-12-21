package dev.tachyon.android.local

import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.File
import java.security.MessageDigest

/** A folder the person picked (a USB drive, an SD card, a share the system has mounted). */
@Serializable
data class LocalRoot(
    val id: String,
    /** What the file source needs to open it again (for the system file picker, the tree address). */
    val address: String,
    val name: String,
    val scannedAt: Long = 0,
)

/** One playable file with what its name and folders say about it. */
@Serializable
data class LocalItem(
    val id: String,
    val rootId: String,
    /** Folders and file name from the root, joined with "/". */
    val path: String,
    val uri: String,
    val size: Long = 0,
    val modified: Long = 0,
    val kind: String,
    val title: String,
    val year: Int? = null,
    val show: String? = null,
    val season: Int? = null,
    val episode: Int? = null,
    val artist: String? = null,
    val album: String? = null,
    val track: Int? = null,
    val disc: Int? = null,
    /** Picture next to the file (poster.jpg, folder.jpg, cover.jpg): its address, if any. */
    val art: String? = null,
    /** False while the drive isn't there: kept in the library, shown greyed out. */
    val present: Boolean = true,
) {
    val isAudio get() = kind == Kind.TRACK
}

@Serializable
data class LocalCatalog(val roots: List<LocalRoot> = emptyList(), val items: List<LocalItem> = emptyList()) {
    fun withRoot(root: LocalRoot, scanned: List<LocalItem>): LocalCatalog =
        LocalCatalog(roots.filter { it.id != root.id } + root, items.filter { it.rootId != root.id } + scanned)

    /** The drive wasn't readable: keep what we know, but mark it as not connected. */
    fun markAbsent(rootId: String): LocalCatalog =
        copy(items = items.map { if (it.rootId == rootId) it.copy(present = false) else it })

    fun withoutRoot(rootId: String): LocalCatalog =
        LocalCatalog(roots.filter { it.id != rootId }, items.filter { it.rootId != rootId })

    companion object {
        fun itemId(rootId: String, path: String): String = sha("$rootId|$path").take(16)
        fun rootId(address: String): String = sha(address).take(12)
        private fun sha(s: String) = MessageDigest.getInstance("SHA-1").digest(s.toByteArray()).joinToString("") { "%02x".format(it) }
    }
}

/** The catalog on disk: one JSON file, written whole and swapped in so a crash can't leave half of it. */
class LocalCatalogStore(private val file: File) {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    @Synchronized
    fun load(): LocalCatalog = runCatching { json.decodeFromString<LocalCatalog>(file.readText()) }.getOrDefault(LocalCatalog())

    @Synchronized
    fun save(catalog: LocalCatalog) {
        file.parentFile?.mkdirs()
        val tmp = File(file.parentFile, file.name + ".tmp")
        tmp.writeText(json.encodeToString(catalog))
        if (!tmp.renameTo(file)) { file.delete(); tmp.renameTo(file) }
    }
}

// ---- how the library is laid out ----

data class LocalShow(val name: String, val seasons: Map<Int, List<LocalItem>>, val art: String?) {
    val episodeCount get() = seasons.values.sumOf { it.size }
}

data class LocalAlbum(val artist: String?, val name: String, val year: Int?, val tracks: List<LocalItem>, val art: String?)

object LocalLibrary {
    private fun key(s: String?) = (s ?: "").lowercase().filter { it.isLetterOrDigit() }

    fun movies(items: List<LocalItem>): List<LocalItem> =
        items.filter { it.kind == Kind.MOVIE }.sortedWith(compareBy({ it.title.lowercase() }, { it.year ?: 0 }))

    /** Videos with nothing to say about them (clips, home videos). */
    fun otherVideos(items: List<LocalItem>): List<LocalItem> =
        items.filter { it.kind == Kind.VIDEO }.sortedBy { it.title.lowercase() }

    /** Episodes grouped by show (names that differ only in case or punctuation are one show), seasons and episodes in order. */
    fun shows(items: List<LocalItem>): List<LocalShow> =
        items.filter { it.kind == Kind.EPISODE }
            .groupBy { key(it.show ?: "Unknown show") }
            .values.map { eps ->
                // the most common spelling is the show's name
                val name = eps.map { it.show ?: "Unknown show" }.groupingBy { it }.eachCount().maxByOrNull { it.value }!!.key
                val seasons = eps.groupBy { it.season ?: 1 }.toSortedMap()
                    .mapValues { (_, l) -> l.sortedWith(compareBy({ it.episode ?: Int.MAX_VALUE }, { it.title.lowercase() })) }
                LocalShow(name, seasons, eps.firstNotNullOfOrNull { it.art })
            }
            .sortedBy { it.name.lowercase() }

    /** Tracks grouped by album (same artist and album name), in disc and track order. */
    fun albums(items: List<LocalItem>): List<LocalAlbum> =
        items.filter { it.kind == Kind.TRACK }
            .groupBy { key(it.artist) + "|" + key(it.album ?: "Unknown album") }
            .values.map { t ->
                val sorted = t.sortedWith(compareBy({ it.disc ?: 1 }, { it.track ?: Int.MAX_VALUE }, { it.title.lowercase() }))
                LocalAlbum(t.first().artist, t.first().album ?: "Unknown album", t.firstNotNullOfOrNull { it.year }, sorted, t.firstNotNullOfOrNull { it.art })
            }
            .sortedWith(compareBy({ (it.artist ?: "").lowercase() }, { it.name.lowercase() }))
}
