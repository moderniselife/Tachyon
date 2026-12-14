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
)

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
