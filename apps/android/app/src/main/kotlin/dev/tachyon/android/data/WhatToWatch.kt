package dev.tachyon.android.data

import kotlinx.serialization.Serializable

// "Not sure what to watch?": a few questions and a pick (`GET /what-to-watch`, docs/api.md).

/** One suggestion: a title card plus why, how long it is and what it's about. */
@Serializable
data class WhatPick(
    val id: String,
    val kind: String = "movie",
    val title: String,
    val year: Int? = null,
    val badge: String? = null,
    val art: Art = Art(),
    val meta: String = "",
    val playable: Boolean = true,
    val reason: String = "",
    val detail: String? = null,
    val overview: String? = null,
) {
    /** As a poster card. */
    fun card() = TitleCard(id = id, kind = kind, title = title, year = year, badge = badge, art = art, meta = meta, playable = playable)
}

@Serializable
data class WhatToWatchPage(
    val picks: List<WhatPick> = emptyList(),
    /** "time" and/or "mood" when nothing fit them and they were set aside. */
    val loosened: List<String> = emptyList(),
    val shelves: List<DiscoverRow> = emptyList(),
    val personalised: Boolean = false,
)

/** The answers so far. null means "no answer" (either, any mood, no limit). */
data class WtwChoices(
    val kind: String? = null,
    val mood: String? = null,
    val time: String? = null,
    val audience: String? = null,
    val like: List<String> = emptyList(),
    val exclude: List<String> = emptyList(),
) {
    /** The query for `/what-to-watch`; empty answers are left out. */
    fun query(): Map<String, String?> = mapOf(
        "kind" to kind,
        "mood" to mood,
        "time" to time,
        "audience" to audience,
        "like" to like.joinToString(",").ifEmpty { null },
        "exclude" to exclude.joinToString(",").ifEmpty { null },
    )
}

/** A button on a step: [value] goes to the server (null: no answer). */
data class WtwOption(val label: String, val value: String?, val caption: String? = null)

object WhatToWatchLogic {
    val kinds = listOf(WtwOption("Film", "movie"), WtwOption("Show", "show"), WtwOption("Either", null))

    val moods = listOf(
        WtwOption("Cozy", "cozy"),
        WtwOption("Feel-good", "feel-good"),
        WtwOption("Make me laugh", "laugh"),
        WtwOption("Edge of my seat", "edge"),
        WtwOption("Mind-bending", "mind-bending"),
        WtwOption("Date night", "date-night"),
        WtwOption("Scary", "scary"),
        WtwOption("Big adventure", "adventure"),
        WtwOption("Any mood", null),
    )

    /** How much time: the choices depend on film or show. */
    fun times(kind: String?): List<WtwOption> = when (kind) {
        "movie" -> listOf(WtwOption("Under 90 minutes", "quick"), WtwOption("A full film", "evening"), WtwOption("No limit", null))
        "show" -> listOf(
            WtwOption("Short episodes", "quick", "Episodes under 30 minutes"),
            WtwOption("Finish by Sunday", "weekend"),
            WtwOption("A long one to settle into", "long"),
            WtwOption("No limit", null),
        )
        else -> listOf(WtwOption("Under 90 minutes", "quick"), WtwOption("Finish by Sunday", "weekend"), WtwOption("No limit", null))
    }

    val audiences = listOf(
        WtwOption("Just me", "solo"),
        WtwOption("Me and my partner", "partner"),
        WtwOption("The family, with kids", "family"),
    )

    /** What to tell the person when the server set answers aside; null when nothing was. */
    fun loosenedLine(loosened: List<String>): String? {
        val time = "time" in loosened
        val mood = "mood" in loosened
        return when {
            time && mood -> "Nothing fit that exactly, so I set aside the time and the mood."
            time -> "Nothing fit that exactly, so I set aside the time."
            mood -> "Nothing fit that exactly, so I set aside the mood."
            else -> null
        }
    }

    /** The big pick's place after "Something else": next, wrapping round. */
    fun nextOffset(offset: Int, count: Int): Int = if (count <= 0) 0 else (offset + 1) % count

    /** Up to [n] picks after the big one, wrapping, never the big one itself. */
    fun posters(picks: List<WhatPick>, offset: Int, n: Int = 4): List<WhatPick> {
        if (picks.size < 2) return emptyList()
        val o = offset.mod(picks.size)
        return (1 until picks.size).map { picks[(o + it) % picks.size] }.take(n)
    }
}
