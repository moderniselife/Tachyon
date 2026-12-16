package dev.tachyon.android.data

import kotlinx.serialization.Serializable

// Taste and Discover: what a profile told us it loves (asked once per profile, on whichever device
// opens first) and the Discover page Search shows before anything is typed.

/** A genre to pick in onboarding, or a chip on Discover. */
@Serializable
data class GenreOption(val id: String, val name: String, val art: String? = null)

@Serializable
data class GenrePicks(val love: List<String> = emptyList(), val avoid: List<String> = emptyList())

@Serializable
data class Taste(
    /** Ask: this profile has neither finished nor skipped the onboarding. */
    val needsOnboarding: Boolean = false,
    val onboarded: Boolean = false,
    val skipped: Boolean = false,
    val genres: GenrePicks = GenrePicks(),
    /** Hearted shows and movies. */
    val titles: List<TitleCard> = emptyList(),
)

@Serializable
data class TasteUpdate(
    val genres: GenrePicks? = null,
    /** The whole set of loved titles (replaces the hearted shows and movies). */
    val titles: List<String>? = null,
    val done: Boolean? = null,
    val skip: Boolean? = null,
)

/** Tonight's pick: a title card plus why, the overview and the clear logo. */
@Serializable
data class DiscoverPick(
    val id: String,
    val kind: String = "movie",
    val title: String,
    val year: Int? = null,
    val badge: String? = null,
    val art: Art = Art(),
    val meta: String = "",
    val playable: Boolean = true,
    val reason: String = "",
    val overview: String? = null,
    val logo: String? = null,
)

@Serializable
data class DiscoverRow(
    val id: String,
    val title: String,
    val subtitle: String? = null,
    /** poster or landscape. */
    val style: String = "poster",
    /** Title cards; each may carry a `reason`. */
    val items: List<TitleCard> = emptyList(),
)

@Serializable
data class DiscoverPage(
    val pick: DiscoverPick? = null,
    val genres: List<GenreOption> = emptyList(),
    val rows: List<DiscoverRow> = emptyList(),
    /** False while there is nothing to go on yet and the page is a shuffle. */
    val personalised: Boolean = false,
    /** Search only: films and shows not on the server, to request (none from older servers). */
    val requestRows: List<RequestRow> = emptyList(),
) {
    /** One entry of the page in order: a library row, or a row to request placed after it. */
    sealed interface Section { val key: String }
    data class Library(val row: DiscoverRow) : Section { override val key get() = "library-${row.id}" }
    data class Request(val row: RequestRow) : Section { override val key get() = "request-${row.id}" }

    /** The library rows with the rows to request placed among them. */
    fun sections(): List<Section> = buildList {
        requestRows.filter { it.after == 0 }.forEach { add(Request(it)) }
        rows.forEachIndexed { i, row ->
            add(Library(row))
            requestRows.filter { it.after == i + 1 }.forEach { add(Request(it)) }
        }
        requestRows.filter { it.after > rows.size }.forEach { add(Request(it)) }
    }
}

/** A film or show the server doesn't have, suggested to request (opens its TMDB page). */
@Serializable
data class RequestSuggestion(
    val mediaType: String = "movie",
    val tmdbId: Long = 0,
    val title: String = "",
    val year: Int? = null,
    val poster: String? = null,
    /** Someone here has already asked for it. */
    val requested: Boolean = false,
)

/** A row of titles to request, shown after the first [after] library rows. */
@Serializable
data class RequestRow(
    val id: String,
    val title: String,
    val subtitle: String? = null,
    val after: Int = 0,
    val items: List<RequestSuggestion> = emptyList(),
)

/** TMDB, IMDb, Rotten Tomatoes and Metacritic, as far as the server has them. */
@Serializable
data class ExternalRatings(
    val tmdb: Double? = null,
    val imdb: Double? = null,
    val rottenTomatoes: Int? = null,
    val metacritic: Int? = null,
) {
    /** "TMDB 8.4 · Rotten Tomatoes 92% · IMDb 8.7". */
    val line: String get() = listOfNotNull(
        tmdb?.let { "TMDB %.1f".format(it) },
        rottenTomatoes?.let { "Rotten Tomatoes $it%" },
        imdb?.let { "IMDb %.1f".format(it) },
        metacritic?.let { "Metacritic $it" },
    ).joinToString(" · ")
}

@Serializable
data class GuestStar(val name: String, val character: String? = null)

/** Directors, writers and guest stars of an episode, from TMDB. */
@Serializable
data class EpisodeCredits(
    val directors: List<String> = emptyList(),
    val writers: List<String> = emptyList(),
    val guestStars: List<GuestStar> = emptyList(),
) {
    val line: String get() = listOfNotNull(
        directors.takeIf { it.isNotEmpty() }?.let { "Directed by " + it.joinToString(", ") },
        writers.takeIf { it.isNotEmpty() }?.let { "Written by " + it.joinToString(", ") },
        guestStars.takeIf { it.isNotEmpty() }?.let { g -> "Guest starring " + g.take(4).joinToString(", ") { it.name } },
    ).joinToString(" · ")
}

/** One to five stars from a 1-10 rating (two per star). */
object Stars {
    fun of(rating: Int?): Int = rating?.let { (it + 1) / 2 } ?: 0
    fun toRating(stars: Int): Int = stars * 2
}
