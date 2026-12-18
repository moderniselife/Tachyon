package dev.tachyon.android.data

import kotlinx.serialization.Serializable

/** A music playlist in the list (`GET /music/playlists`). */
@Serializable
data class MusicPlaylistCard(
    val id: String,
    val name: String,
    val description: String? = null,
    val trackCount: Int = 0,
    val durationMs: Long = 0,
    /** Up to a few album covers, as media addresses. */
    val covers: List<String> = emptyList(),
    val updatedAt: String = "",
)

@Serializable
data class MusicPlaylistList(val items: List<MusicPlaylistCard> = emptyList())

/** A track in a playlist; the same track may be there twice, so [itemId] names the entry. */
@Serializable
data class MusicPlaylistItem(
    val itemId: String,
    val id: String,
    val title: String,
    val artist: String = "",
    val album: String = "",
    val albumId: String? = null,
    val durationMs: Long? = null,
    val art: String? = null,
)

/** A playlist with its tracks. [importId] is set when it came from an import; [waiting] songs are still on their way. */
@Serializable
data class MusicPlaylistDetail(
    val id: String,
    val name: String,
    val description: String? = null,
    val trackCount: Int = 0,
    val durationMs: Long = 0,
    val covers: List<String> = emptyList(),
    val updatedAt: String = "",
    val items: List<MusicPlaylistItem> = emptyList(),
    val importId: String? = null,
    val waiting: Long = 0,
)

@Serializable data class NewMusicPlaylist(val name: String, val trackIds: List<String>? = null)
@Serializable data class RenameMusicPlaylist(val name: String)
@Serializable data class MusicTrackIds(val trackIds: List<String>)
@Serializable data class MusicItemOrder(val itemIds: List<String>)

object MusicPlaylistLogic {
    /** [ids] with the entry at [from] moved to [to]; unchanged when either is out of range. */
    fun <T> moved(ids: List<T>, from: Int, to: Int): List<T> {
        if (from == to || from < 0 || to < 0 || from >= ids.size || to >= ids.size) return ids
        val next = ids.toMutableList()
        next.add(to, next.removeAt(from))
        return next
    }

    fun countText(n: Int) = "$n ${if (n == 1) "track" else "tracks"}"

    /** The placeholder row for songs still to come, or null when none are. */
    fun waitingText(waiting: Long): String? = when {
        waiting <= 0 -> null
        waiting == 1L -> "1 song still on its way. It joins this playlist by itself when it arrives."
        else -> "$waiting songs still on their way. They join this playlist by themselves when they arrive."
    }

    /** Look again soon while songs are still arriving. */
    fun shouldPoll(d: MusicPlaylistDetail?) = (d?.waiting ?: 0) > 0
}
