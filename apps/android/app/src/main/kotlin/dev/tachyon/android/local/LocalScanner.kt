package dev.tachyon.android.local

import java.io.File

/** One thing in a folder, as a file source reports it. */
data class FileEntry(val name: String, val isDirectory: Boolean, val size: Long, val modified: Long, val uri: String, val handle: String)

/**
 * Somewhere files can be listed: the system's document tree on Android (USB drives, SD cards, shares
 * mounted by other apps), or plain folders. [children] with a null handle lists the root.
 */
interface FileSource {
    fun children(handle: String?): List<FileEntry>
}

/** Plain folders (tests, and any device where the drive shows up as a normal path). */
class JavaFileSource(private val root: File) : FileSource {
    override fun children(handle: String?): List<FileEntry> {
        val dir = if (handle == null) root else File(handle)
        val list = dir.listFiles() ?: throw java.io.IOException("Can't read ${dir.name}")
        return list.map { FileEntry(it.name, it.isDirectory, if (it.isFile) it.length() else 0, it.lastModified(), it.toURI().toString(), it.path) }
    }
}

object LocalScanner {
    /**
     * Walks the whole tree (folders first-in-first-out, so shallow files come before deep ones) and builds
     * the items. Files that haven't changed (same size and date) keep their earlier item, so a second scan
     * of a big drive only has to list folders. A folder that can't be listed is skipped; if the root itself
     * can't be listed the IOException comes out, so the caller can mark the drive as not connected.
     */
    fun scan(
        source: FileSource,
        rootId: String,
        previous: List<LocalItem> = emptyList(),
        isActive: () -> Boolean = { true },
        onProgress: (found: Int) -> Unit = {},
    ): List<LocalItem> {
        val before = previous.filter { it.rootId == rootId }.associateBy { it.path }
        val out = ArrayList<LocalItem>()
        val queue = ArrayDeque<Pair<String?, List<String>>>()
        queue.add(null to emptyList())
        var first = true
        val dirArt = HashMap<String, String>()
        while (queue.isNotEmpty() && isActive()) {
            val (handle, dirs) = queue.removeFirst()
            val entries = try {
                source.children(handle)
            } catch (e: java.io.IOException) {
                if (first) throw e else continue
            } catch (e: SecurityException) {
                if (first) throw e else continue
            }
            first = false
            val own = pictureIn(entries)
            val dirKey = dirs.joinToString("/")
            if (own != null) dirArt[dirKey] = own
            val parentArt = if (dirs.isEmpty()) null else dirArt[dirs.dropLast(1).joinToString("/")]
            for (e in entries.sortedBy { it.name.lowercase() }) {
                if (e.name.startsWith(".")) continue
                if (e.isDirectory) { queue.add(e.handle to dirs + e.name); continue }
                if (!LocalNames.isVideo(e.name) && !LocalNames.isAudio(e.name)) continue
                val path = (dirs + e.name).joinToString("/")
                val old = before[path]
                if (old != null && old.size == e.size && old.modified == e.modified) {
                    out += old.copy(uri = e.uri, present = true, art = artFor(old.kind, own, parentArt))
                } else {
                    val p = LocalNames.parse(dirs, e.name)
                    val art = artFor(p.kind, own, parentArt)
                    out += LocalItem(
                        id = LocalCatalog.itemId(rootId, path), rootId = rootId, path = path, uri = e.uri,
                        size = e.size, modified = e.modified, kind = p.kind, title = p.title, year = p.year,
                        show = p.show, season = p.season, episode = p.episode, artist = p.artist, album = p.album,
                        track = p.track, disc = p.disc, art = art,
                    )
                }
                if (out.size % 50 == 0) onProgress(out.size)
            }
        }
        onProgress(out.size)
        return out
    }

    /** poster.jpg, folder.jpg, cover.png and so on in this folder: the best by [LocalNames.posterNames]. */
    private fun pictureIn(entries: List<FileEntry>): String? {
        val pics = entries.filter { !it.isDirectory && LocalNames.extension(it.name) in LocalNames.imageExt }
        for (n in LocalNames.posterNames) pics.firstOrNull { it.name.substringBeforeLast('.').equals(n, true) }?.let { return it.uri }
        return null
    }

    /** A picture in the file's own folder; episodes and tracks (in Season or Disc folders) fall back to the folder above. */
    private fun artFor(kind: String, own: String?, parentArt: String?): String? =
        own ?: if (kind == Kind.EPISODE || kind == Kind.TRACK) parentArt else null
}
