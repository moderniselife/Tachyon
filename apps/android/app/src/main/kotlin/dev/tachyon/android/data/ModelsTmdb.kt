package dev.tachyon.android.data

import kotlinx.serialization.Serializable
import java.util.Locale

// A title the library doesn't have, as TMDB knows it: `GET /tmdb/{movie|tv}/{id}`. Image addresses
// here are absolute (TMDB's own), unlike the library's /api/v1/art paths.

/** The extra facts about a title (library titles too): all optional, empty when unknown. */
@Serializable
data class TitleFacts(
    val tagline: String? = null,
    /** Returning Series, Ended, Released, ... */
    val status: String? = null,
    val networks: List<String> = emptyList(),
    val studios: List<String> = emptyList(),
    /** ISO 639-1 code (`en`). */
    val originalLanguage: String? = null,
    val spokenLanguages: List<String> = emptyList(),
    /** ISO 3166-1 codes. */
    val countries: List<String> = emptyList(),
    val imdbId: String? = null,
    val tmdbId: Long? = null,
)

@Serializable
data class TmdbPerson(
    val personId: String? = null,
    val name: String = "",
    val photo: String? = null,
    val character: String? = null,
    val job: String? = null,
)

@Serializable
data class TmdbTrailer(val key: String, val name: String? = null, val type: String? = null)

@Serializable
data class TmdbSeason(
    val number: Int,
    val name: String? = null,
    val overview: String? = null,
    val airDate: String? = null,
    val episodeCount: Int = 0,
    val poster: String? = null,
)

@Serializable
data class TmdbMore(
    val mediaType: String = "movie",
    val tmdbId: Long,
    val title: String = "",
    val year: Int? = null,
    val poster: String? = null,
    val titleId: String? = null,
)

@Serializable
data class TmdbRatings(val tmdb: Double? = null)

@Serializable
data class TmdbTitle(
    val mediaType: String = "movie",
    val tmdbId: Long,
    /** Set when the library has it after all (and this account can open it). */
    val titleId: String? = null,
    val title: String = "",
    val originalTitle: String? = null,
    val year: Int? = null,
    val overview: String? = null,
    val genres: List<String> = emptyList(),
    val runtimeMs: Long? = null,
    val firstAired: String? = null,
    val lastAired: String? = null,
    val seasonCount: Int? = null,
    val episodeCount: Int? = null,
    val rating: Double? = null,
    val ratings: TmdbRatings? = null,
    val certifications: Map<String, String> = emptyMap(),
    val keywords: List<String> = emptyList(),
    val poster: String? = null,
    val backdrop: String? = null,
    val logo: String? = null,
    val cast: List<TmdbPerson> = emptyList(),
    val crew: List<TmdbPerson> = emptyList(),
    val trailers: List<TmdbTrailer> = emptyList(),
    val facts: TitleFacts = TitleFacts(),
    val seasons: List<TmdbSeason> = emptyList(),
    val moreLikeThis: List<TmdbMore> = emptyList(),
) {
    val isShow get() = mediaType == "tv"

    /** As a chart item: the shape the request, My List and trailer calls take. */
    fun asChartItem(requested: String? = null, wanted: Boolean = false) = ChartItem(
        rank = 0, mediaType = mediaType, tmdbId = tmdbId, title = title, year = year, overview = overview,
        poster = poster, backdrop = backdrop, requested = requested, wanted = wanted,
    )
}

/** One episode, as a request names it. */
@Serializable
data class EpisodeRef(val season: Int, val episode: Int)

/** `GET /requests/for/{movie|tv}/{id}`: the open requests for a title. */
@Serializable
data class TitleRequests(val items: List<TitleRequest> = emptyList(), val canManage: Boolean = false)

@Serializable
data class TitleRequest(
    val id: String = "",
    val status: String = "pending",
    val mine: Boolean = false,
    /** Null with no episodes: the whole show (or the film). */
    val seasons: List<Int>? = null,
    val episodes: List<EpisodeRef>? = null,
) {
    val wholeTitle get() = seasons == null && episodes.isNullOrEmpty()
}

/** Pure helpers behind the full page for a title the library doesn't have. */
object TmdbLogic {
    /** What the open requests say about the whole title: `mine`, `others` or null (the [ChartItem.requested] words). */
    fun requestedBy(requests: List<TitleRequest>, isShow: Boolean): String? {
        val whole = requests.filter { it.status != "declined" && (!isShow || it.wholeTitle) }
        return when {
            whole.any { it.mine } -> "mine"
            whole.isNotEmpty() -> "others"
            else -> null
        }
    }

    /** The real status (`pending`, `searching`, `sent`...) of the open request for the whole title: yours first, else anyone's. */
    fun requestStatus(requests: List<TitleRequest>, isShow: Boolean): String? {
        val whole = requests.filter { it.status != "declined" && (!isShow || it.wholeTitle) }
        return (whole.firstOrNull { it.mine } ?: whole.firstOrNull())?.status
    }

    /** The certification to show: this country's, else US, GB, else any. */
    fun certification(certs: Map<String, String>, country: String = Locale.getDefault().country): String? {
        val order = listOf(country.uppercase(), "US", "GB")
        for (c in order) certs[c]?.takeIf { it.isNotBlank() }?.let { return it }
        return certs.values.firstOrNull { it.isNotBlank() }
    }

    fun languageName(code: String, locale: Locale = Locale.getDefault()): String {
        val name = Locale.forLanguageTag(code).getDisplayLanguage(locale)
        return name.takeIf { it.isNotBlank() } ?: code.uppercase()
    }

    fun countryName(code: String, locale: Locale = Locale.getDefault()): String {
        val name = runCatching { Locale.Builder().setRegion(code.uppercase()).build().getDisplayCountry(locale) }.getOrDefault("")
        return name.takeIf { it.isNotBlank() } ?: code.uppercase()
    }

    fun imdbUrl(id: String) = "https://www.imdb.com/title/$id/"

    /** "Season 2" when TMDB has no name, else its name. */
    fun seasonName(s: TmdbSeason) = s.name?.takeIf { it.isNotBlank() } ?: "Season ${s.number}"

    /** "10 episodes" / "1 episode". */
    fun episodes(n: Int) = "$n episode${if (n == 1) "" else "s"}"

    /** The facts worth a row, label to value, in reading order; empty rows left out. */
    fun factRows(f: TitleFacts, locale: Locale = Locale.getDefault()): List<Pair<String, String>> = buildList<Pair<String, String>> {
        f.status?.takeIf { it.isNotBlank() }?.let { add("Status" to it) }
        if (f.networks.isNotEmpty()) add("Network" to f.networks.joinToString(", "))
        if (f.studios.isNotEmpty()) add("Studio" to f.studios.joinToString(", "))
        f.originalLanguage?.takeIf { it.isNotBlank() }?.let { add("Original language" to languageName(it, locale)) }
        if (f.spokenLanguages.isNotEmpty()) add("Spoken languages" to f.spokenLanguages.joinToString(", ") { languageName(it, locale) })
        if (f.countries.isNotEmpty()) add("Country" to f.countries.joinToString(", ") { countryName(it, locale) })
    }
}
