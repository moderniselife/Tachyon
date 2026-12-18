package dev.tachyon.android.data

import java.text.Normalizer

/** The small label on a search result: Play (the library has it), Request, or Requested. */
enum class SearchPill(val label: String) {
    Play("Play"), Request("Request"), Requested("Requested");

    companion object {
        /** A requestable title reads "Requested" once someone has asked for it (Seerr's or Tachyon's own status). */
        fun forRequest(status: String?): SearchPill =
            if (status in setOf("pending", "processing", "approved", "searching", "sent")) Requested else Request
    }
}

/** One search result: something the library has, or something that can only be requested. */
sealed interface SearchEntry<out L, out R> {
    data class Library<L>(val item: L) : SearchEntry<L, Nothing>
    data class Requestable<R>(val item: R) : SearchEntry<Nothing, R>
}

/** Library and requestable results in one list, ordered by how well each name matches the typed text. */
object SearchMix {
    /** Lowercase, no accents, no punctuation, single spaces. */
    fun fold(s: String): String =
        Normalizer.normalize(s, Normalizer.Form.NFD).replace(Regex("\\p{M}+"), "")
            .lowercase().replace("&", " and ").replace(Regex("[^\\p{L}\\p{N}]+"), " ").trim()

    /** 0 exact title, 1 starts with the text, 2 contains it, 3 anything else. */
    fun score(query: String, title: String): Int {
        val q = fold(query)
        val t = fold(title)
        return when {
            q.isEmpty() -> 3
            t == q -> 0
            t.startsWith(q) -> 1
            t.contains(q) -> 2
            else -> 3
        }
    }

    /** Best match first; equal scores keep the order they came in (so list library items first). */
    fun <T> rank(items: List<T>, query: String, name: (T) -> String): List<T> =
        items.withIndex().sortedWith(compareBy({ score(query, name(it.value)) }, { it.index })).map { it.value }

    fun <L, R> mix(library: List<L>, requestable: List<R>, query: String, libraryName: (L) -> String, requestName: (R) -> String): List<SearchEntry<L, R>> {
        val all: List<SearchEntry<L, R>> = library.map { SearchEntry.Library(it) } + requestable.map { SearchEntry.Requestable(it) }
        return rank(all, query) { e ->
            when (e) {
                is SearchEntry.Library -> libraryName(e.item)
                is SearchEntry.Requestable -> requestName(e.item)
            }
        }
    }

    /** Films and shows. A hit with a titleId is already in the library (the library search shows it). */
    fun titles(library: List<TitleCard>, requestable: List<RequestHit>, query: String) =
        mix(library, requestable.filter { it.titleId == null }, query, { it.title }, { it.title })

    fun artists(library: List<ArtistCard>, requestable: List<MusicArtist>, query: String): List<SearchEntry<ArtistCard, MusicArtist>> {
        val have = library.map { fold(it.name) }.toSet()
        return mix(library, requestable.filter { fold(it.name) !in have }, query, { it.name }, { it.name })
    }

    fun albums(library: List<AlbumCard>, requestable: List<MusicAlbum>, query: String): List<SearchEntry<AlbumCard, MusicAlbum>> {
        val have = library.map { fold("${it.title} ${it.artist}") }.toSet()
        return mix(library, requestable.filter { !it.inLibrary && fold("${it.title} ${it.artist}") !in have }, query, { it.title }, { it.title })
    }

    fun books(library: List<BookCard>, requestable: List<BookHit>, query: String): List<SearchEntry<BookCard, BookHit>> {
        val have = library.map { fold("${it.title} ${it.author.orEmpty()}") }.toSet()
        return mix(library, requestable.filter { !it.inLibrary && fold("${it.title} ${it.author.orEmpty()}") !in have }, query, { it.title }, { it.title })
    }
}

/** What the chips on a search result do. */
object SearchChips {
    /** Films request in one tap; a show asks which seasons and an artist which albums, so those chips open the request page. */
    fun requestsInOneTap(mediaType: String) = mediaType == "movie"

    /** A film plays itself; a show plays its next (or resumed) episode, like the page's Play, or its own id when the server has no next. */
    fun playTargetId(kind: String, id: String, nextId: String?) = if (kind == "show") nextId ?: id else id
}
