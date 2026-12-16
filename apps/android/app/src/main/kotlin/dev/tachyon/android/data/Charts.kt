package dev.tachyon.android.data

import kotlinx.serialization.Serializable

// Top 10 on Netflix and Popular on the other streaming services: in the library (titleId) or
// not (request it, watch its trailer).

@Serializable
data class ChartItem(
    val rank: Int,
    /** `movie` or `tv`. */
    val mediaType: String,
    val tmdbId: Long,
    val title: String,
    val year: Int? = null,
    val overview: String? = null,
    val poster: String? = null,
    val backdrop: String? = null,
    val titleId: String? = null,
    val season: String? = null,
    /** Not here but requested: by this account (`mine`) or someone else (`others`). */
    val requested: String? = null,
    /** On this profile's list, waiting for it to arrive. */
    val wanted: Boolean = false,
)

/** Something on the profile's list that the library doesn't have yet. */
@Serializable
data class WantedItem(
    val mediaType: String,
    val tmdbId: Long,
    val title: String,
    val year: Int? = null,
    val poster: String? = null,
) {
    /** As a chart item, which is what the request and My List calls take. */
    val chartItem get() = ChartItem(rank = 0, mediaType = mediaType, tmdbId = tmdbId, title = title, year = year, poster = poster, wanted = true)
}

@Serializable
data class WantedResponse(val items: List<WantedItem> = emptyList())

@Serializable
data class WantedBody(val title: String, val year: Int? = null, val poster: String? = null)

/**
 * Where a title that isn't in the library stands for this person, and what the dialog offers
 * (the same words as the web app's lib/chartRequest.ts). [created]: what Request just answered
 * (`watching`: someone else had asked, so it went on the list); [listed]: what the list button did.
 */
data class ChartRequestState(val requested: Requested, val onList: Boolean, val primary: String, val primaryDone: Boolean, val status: String) {
    enum class Requested { MINE, OTHERS, NONE }

    companion object {
        /** [requestStatus]: the open request's real status, so the page says where it is, not just "Requested". */
        fun of(item: ChartItem, created: String? = null, listed: Boolean? = null, requestStatus: String? = null): ChartRequestState {
            val where = (requestStatus ?: created?.takeIf { it != "watching" })?.let { RequestLogic.statusLabel(it) }
            val r = when {
                item.requested == "mine" || (created != null && created != "watching") -> Requested.MINE
                item.requested == "others" || created == "watching" -> Requested.OTHERS
                else -> Requested.NONE
            }
            val on = listed ?: (item.wanted || created == "watching")
            return when {
                r == Requested.MINE -> ChartRequestState(r, on, "Requested", true, where ?: "Requested: you'll be told when it's ready")
                r == Requested.OTHERS && on -> ChartRequestState(r, on, "Requested · You'll be told", true, where?.let { "Requested by someone else: $it" } ?: "Requested by someone else: you'll be told when it's ready")
                r == Requested.OTHERS -> ChartRequestState(r, on, "Requested · Notify me", false, "Requested by someone else")
                else -> ChartRequestState(r, on, if (item.mediaType == "tv") "Request all seasons" else "Request", false,
                    if (on) "On your list: you'll be told when it's here" else "Not in your library yet")
            }
        }

        /** The little badge on a chart poster that isn't in the library. */
        fun badge(item: ChartItem) = when {
            item.requested != null -> "Requested"
            item.wanted -> "On your list"
            else -> "Not here yet"
        }
    }
}

/** The profile the app opens in without asking: the account's default, unless it needs a PIN. */
object ProfileStart {
    fun of(profiles: List<Profile>): Profile? = profiles.firstOrNull { it.isDefault && !it.hasPin }
}

@Serializable
data class Chart(
    val id: String,
    val name: String,
    val service: String? = null,
    val kind: String = "popular",
    val week: String? = null,
    val items: List<ChartItem> = emptyList(),
    /** Titles like the #1 that the library already has. */
    val related: List<ChartItem> = emptyList(),
)

@Serializable
data class ChartRegion(val code: String, val name: String)

@Serializable
data class ChartsResponse(val charts: List<Chart> = emptyList(), val region: String? = null, val regions: List<ChartRegion> = emptyList())

@Serializable
data class TrailerKey(val key: String)
