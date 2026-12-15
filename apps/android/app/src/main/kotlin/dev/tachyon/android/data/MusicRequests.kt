package dev.tachyon.android.data

import kotlinx.serialization.Serializable

/** An album on MusicBrainz, with whether the library has it and whether you asked for it. */
@Serializable
data class MusicAlbum(
    val mbid: String,
    val title: String,
    val artist: String = "",
    val artistMbid: String? = null,
    val year: Int? = null,
    val type: String = "",
    val studio: Boolean = false,
    val cover: String = "",
    val inLibrary: Boolean = false,
    val requested: String? = null,
)

@Serializable
data class MusicArtist(
    val mbid: String,
    val name: String,
    val disambiguation: String? = null,
    val country: String? = null,
    val requested: String? = null,
)

@Serializable
data class MusicSearch(val artists: List<MusicArtist> = emptyList(), val albums: List<MusicAlbum> = emptyList())

@Serializable
data class ArtistAlbums(val albums: List<MusicAlbum> = emptyList(), val requested: String? = null)

@Serializable
data class MusicRequest(
    val id: String,
    val kind: String,
    val mbid: String,
    val title: String,
    val artist: String? = null,
    val year: Int? = null,
    val cover: String? = null,
    val watch: Boolean = false,
    val parentId: String? = null,
    val status: String,
    val detail: String? = null,
    val userName: String = "",
    val createdAt: String = "",
)

@Serializable
data class MusicRequests(val requests: List<MusicRequest> = emptyList(), val canManage: Boolean = false)

@Serializable
data class NewMusicRequest(val kind: String, val mbid: String, val watch: Boolean = false)

@Serializable
data class MusicRequested(val id: String? = null, val status: String = "", val title: String = "", val albums: Int? = null)

object MusicLogic {
    fun statusLabel(s: String): String = when (s) {
        "pending" -> "Waiting for approval"
        "approved" -> "Approved"
        "searching" -> "Looking for it"
        "sent" -> "Downloading"
        "available" -> "In your library"
        "declined" -> "Declined"
        "failed" -> "Couldn't find it"
        else -> s
    }

    fun albumMeta(a: MusicAlbum): String =
        listOfNotNull(a.artist.takeIf { it.isNotBlank() }, a.year?.toString(), if (a.type == "EP") "EP" else if (a.studio) "Album" else a.type.takeIf { it.isNotBlank() }).joinToString(" · ")

    /** Your own list: albums and artists, but not the albums an artist request brought along. */
    fun own(all: List<MusicRequest>): List<MusicRequest> = all.filter { it.parentId == null || it.kind == "album" }
}
