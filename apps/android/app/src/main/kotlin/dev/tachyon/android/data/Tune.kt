package dev.tachyon.android.data

import kotlinx.serialization.Serializable

// "Tune your recommendations": genres to love or avoid, then one title at a time.

/** One title to ask about. */
@Serializable
data class TuneCard(
    val id: String,
    val kind: String = "movie",
    val title: String,
    val year: Int? = null,
    val art: Art = Art(),
    val overview: String? = null,
    val runtimeMin: Int? = null,
    val rating: Double? = null,
    /** YouTube video id of its trailer. */
    val trailerKey: String? = null,
)

@Serializable
data class TuneNext(val items: List<TuneCard> = emptyList())

@Serializable
data class TunePromptState(val show: Boolean = false)

object TuneLogic {
    /** Fetch more when this few are left. */
    const val LOW = 3

    /** A genre chip: love, then avoid, then neither. */
    fun cycle(picks: GenrePicks, id: String): GenrePicks = when (id) {
        in picks.love -> GenrePicks(picks.love - id, picks.avoid + id)
        in picks.avoid -> GenrePicks(picks.love, picks.avoid - id)
        else -> GenrePicks(picks.love + id, picks.avoid)
    }

    /** Newly fetched cards join the end, minus those already queued or answered. */
    fun merge(queue: List<TuneCard>, fresh: List<TuneCard>, answered: Set<String>): List<TuneCard> {
        val have = queue.mapTo(HashSet()) { it.id }
        return queue + fresh.filter { it.id !in have && it.id !in answered }
    }

    fun meta(c: TuneCard): String = listOfNotNull(
        c.year?.toString(),
        c.runtimeMin?.let { "$it min" },
        c.rating?.let { "★ " + String.format(java.util.Locale.US, "%.1f", it) },
    ).joinToString(" · ")
}
