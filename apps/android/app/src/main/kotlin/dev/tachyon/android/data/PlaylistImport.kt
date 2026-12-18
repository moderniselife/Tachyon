package dev.tachyon.android.data

import kotlinx.serialization.Serializable

/** Progress of one playlist import: how many songs are ready, requested, waiting for the daily limit, or not found. */
@Serializable
data class ImportProgress(
    val total: Int = 0,
    val ready: Int = 0,
    val requested: Int = 0,
    val queued: Int = 0,
    val finding: Int = 0,
    val notFound: Int = 0,
)

@Serializable
data class ImportUnmatched(
    val position: Int = 0,
    val title: String = "",
    val artist: String? = null,
    val reason: String? = null,
    val status: String = "",
)

/** A playlist being imported from YouTube (`/music/imports`). */
@Serializable
data class PlaylistImport(
    val id: String,
    val playlistId: String = "",
    val title: String? = null,
    /** `off`, `add` (only new songs) or `mirror` (add and remove so it matches). */
    val syncMode: String = "off",
    /** `fetching`, `working`, `done` or `failed`. */
    val state: String = "working",
    val error: String? = null,
    val truncated: Boolean = false,
    val maxTracks: Int = 0,
    val progress: ImportProgress = ImportProgress(),
    val progressText: String = "",
    val limitMessage: String? = null,
    val unmatched: List<ImportUnmatched> = emptyList(),
)

@Serializable
data class ImportLimit(val daily: Int = 0, val used: Int = 0, val remaining: Int = 0)

@Serializable
data class PlaylistImports(
    val enabled: Boolean = true,
    val youtube: Boolean = true,
    val limit: ImportLimit = ImportLimit(),
    val imports: List<PlaylistImport> = emptyList(),
)

@Serializable
data class NewPlaylistImport(val url: String, val syncMode: String = "off")

@Serializable
data class SyncModeBody(val syncMode: String)

object ImportLogic {
    val syncChoices = listOf(
        Triple("off", "Don't keep in sync", "Import once."),
        Triple("add", "Add new songs", "Songs added to the original playlist are added here too."),
        Triple("mirror", "Add and remove", "The playlist always matches the original. Songs taken out there leave this playlist; your library keeps the files."),
    )

    fun syncLabel(mode: String) = syncChoices.firstOrNull { it.first == mode }?.second ?: mode

    fun status(i: PlaylistImport): String = when (i.state) {
        "fetching" -> "Reading the playlist…"
        "failed" -> i.error ?: "Couldn't read that playlist."
        "done" -> "Finished"
        else -> "Working on it"
    }

    fun busy(list: PlaylistImports?): Boolean = list?.imports?.any { it.state == "fetching" || it.state == "working" } == true

    /** Whether the text looks like a YouTube playlist link worth sending (the server checks it properly). */
    fun looksLikePlaylistLink(s: String): Boolean {
        val t = s.trim()
        return Regex("(^|//|\\.)(music\\.)?(youtube\\.com|youtu\\.be)", RegexOption.IGNORE_CASE).containsMatchIn(t) && t.contains("list=")
    }

    fun fraction(p: ImportProgress): Float = if (p.total <= 0) 0f else p.ready.toFloat() / p.total
}
