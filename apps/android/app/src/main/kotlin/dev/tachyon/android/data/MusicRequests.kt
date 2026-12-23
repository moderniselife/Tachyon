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

/** `GET /music/search`: the library's artists and albums matching a search (Search's Music chip). */
@Serializable
data class LibraryMusicSearch(
    val artists: List<ArtistCard> = emptyList(),
    val albums: List<AlbumCard> = emptyList(),
)

/** A song on an artist's or album's page: [id] is a MusicBrainz recording id or `dz:<id>`. */
@Serializable
data class MusicSong(
    val id: String,
    val title: String,
    val artist: String = "",
    val album: String? = null,
    val seconds: Int? = null,
    val cover: String? = null,
    val position: Int? = null,
    val inLibrary: Boolean = false,
    val requested: String? = null,
) {
    /** "Discovery · 5:20" (the album only where asked for). */
    fun meta(withAlbum: Boolean) = listOfNotNull(album.takeIf { withAlbum }, seconds?.let { "%d:%02d".format(it / 60, it % 60) }).joinToString(" · ")
}

@Serializable
data class MusicArtistInfo(val mbid: String, val name: String, val image: String? = null, val disambiguation: String? = null, val country: String? = null)

/** An artist's page for music to request. */
@Serializable
data class MusicArtistPage(
    val artist: MusicArtistInfo,
    val requested: String? = null,
    val songs: List<MusicSong> = emptyList(),
    val albums: List<MusicAlbum> = emptyList(),
    val otherAlbums: List<MusicAlbum> = emptyList(),
    val singles: List<MusicAlbum> = emptyList(),
)

/** An album's page for music to request. */
@Serializable
data class MusicAlbumPage(val album: MusicAlbum, val songs: List<MusicSong> = emptyList())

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
    val progress: RequestProgress? = null,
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

/** A book on Open Library, with whether a books library has it in the asked form. */
@Serializable
data class BookHit(
    val work: String,
    val title: String,
    val author: String? = null,
    val year: Int? = null,
    val cover: String? = null,
    val inLibrary: Boolean = false,
    val requested: String? = null,
)

@Serializable
data class BookSearch(val books: List<BookHit> = emptyList())

@Serializable
data class BookRequest(
    val id: String,
    val kind: String,
    val work: String,
    val title: String,
    val author: String? = null,
    val year: Int? = null,
    val cover: String? = null,
    val status: String,
    val detail: String? = null,
    val progress: RequestProgress? = null,
    val userName: String = "",
    val createdAt: String = "",
)

@Serializable
data class BookRequests(val requests: List<BookRequest> = emptyList(), val canManage: Boolean = false)

@Serializable
data class NewBookRequest(val kind: String, val work: String)

object BookLogic {
    fun kindLabel(k: String) = if (k == "audiobook") "Audiobook" else "E-book"
    fun meta(author: String?, year: Int?) = listOfNotNull(author, year?.toString()).joinToString(" · ")
}

/** Music picks for a library (`/music/discover`). */
@Serializable
data class MusicPicks(
    val rows: List<PickRow<AlbumCard>> = emptyList(),
    /** Artists to request, with pictures, among the rows (null from older servers). */
    val requestRows: List<PickRequestRow>? = null,
    val suggestedArtists: List<SuggestedArtist> = emptyList(),
    val suggestedTitle: String? = null,
    val genres: List<PicksGenre> = emptyList(),
    val pick: PicksHero<AlbumCard>? = null,
    val empty: PicksEmpty? = null,
    val canRequest: Boolean = false,
)

/** Tonight's pick on a picks page: one item and why it's there. */
@Serializable
data class PicksHero<T>(val item: T, val reason: String = "")

/** A genre chip on a picks page: pass `id` back as `genre`. */
@Serializable
data class PicksGenre(val id: String, val name: String)

/** Shown instead of rows when there's nothing yet: what's missing and what to do. */
@Serializable
data class PicksEmpty(val title: String = "", val message: String = "", val canRequest: Boolean = false)

@Serializable
data class PickRow<T>(val id: String, val title: String, val items: List<T> = emptyList())

@Serializable
data class SuggestedArtist(val mbid: String, val name: String)

/** Book picks for a library (`/books/discover`). */
@Serializable
data class BookPicks(
    val rows: List<PickRow<BookCard>> = emptyList(),
    /** Books to request, with covers, among the rows (null from older servers). */
    val requestRows: List<PickRequestRow>? = null,
    val suggestedBooks: List<BookHit> = emptyList(),
    val suggestedTitle: String? = null,
    val genres: List<PicksGenre> = emptyList(),
    val pick: PicksHero<BookCard>? = null,
    val empty: PicksEmpty? = null,
    val canRequest: Boolean = false,
)

/** Something to request on Music or Books Discover: an artist ([id] its MusicBrainz id) or a
 *  book ([id] its Open Library work), with a picture. */
@Serializable
data class PickRequest(
    val kind: String = "artist",
    val id: String,
    val title: String,
    val subtitle: String? = null,
    val image: String? = null,
    /** This profile already asked for it: the request's status (pending, approved, searching,
     *  sent, available, failed). Older servers leave it out. */
    val requested: String? = null,
)

/** A row of things to request, shown after the first [after] library rows. */
@Serializable
data class PickRequestRow(
    val id: String,
    val title: String,
    val after: Int = 0,
    val items: List<PickRequest> = emptyList(),
) {
    companion object {
        /** The rows to show after library row [n] of [count] (those placed past the end come last). */
        fun after(rows: List<PickRequestRow>?, n: Int, count: Int): List<PickRequestRow> =
            rows.orEmpty().filter { it.after == n || (n == count && n > 0 && it.after > count) }
    }
}
