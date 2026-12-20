package dev.tachyon.android.data

import kotlinx.serialization.Serializable
import java.time.LocalDate
import java.time.format.TextStyle
import java.util.Locale

// Categories (docs/api.md "Categories and New & Hot"): the sheet, a page per category, what Home
// says about its rows, the mood tiles, the weekend band, and New & Hot's For you. Every field
// has a default so older servers keep working.

@Serializable
data class CategoryRef(val id: String, val name: String = "", val count: Int = 0, val hasChildren: Boolean = false)

/**
 * One node of the category tree (`GET /categories/tree`). Ids are dotted paths (`thrillers.kw-heist`): a node's titles
 * are the ones in all of its parts, so ticking a parent includes everything under it.
 */
@Serializable
data class TreeNode(
    val id: String,
    val name: String = "",
    val count: Int = 0,
    val hasChildren: Boolean = false,
    /** What it sits under, outermost first (search results). */
    val path: List<String> = emptyList(),
    val hidden: Boolean = false,
    /** Something above it is hidden, so it is too. */
    val hiddenAbove: Boolean = false,
) {
    fun ref() = CategoryRef(id, name, count, hasChildren)
}

@Serializable
data class TreeCrumb(val id: String, val name: String = "")

@Serializable
data class TreeParent(
    val id: String,
    val name: String = "",
    val count: Int = 0,
    val hidden: Boolean = false,
    val hiddenAbove: Boolean = false,
    val path: List<TreeCrumb> = emptyList(),
)

@Serializable
data class TreeLevel(val parent: TreeParent? = null, val items: List<TreeNode> = emptyList(), val nextCursor: String? = null)

@Serializable
data class CategoryGroup(val id: String, val name: String = "", val items: List<CategoryRef> = emptyList())

@Serializable
data class CategoryGroups(val groups: List<CategoryGroup> = emptyList())

/** A category a profile may hide (Settings > Hide categories), and whether it has. */
@Serializable
data class HideRow(val id: String, val name: String = "", val group: String = "", val hidden: Boolean = false)

@Serializable
data class HideRows(val categories: List<HideRow> = emptyList())

/** The pills on Films, Shows and Search: genres, moods and where a title is from, several at once. */
object CategoryPills {
    val groups = setOf("genres", "moods", "madeIn")

    fun pills(all: List<CategoryGroup>): List<CategoryRef> = all.filter { it.id in groups }.flatMap { it.items }

    /** Add or take away one id, keeping the order they were picked in. */
    fun toggled(list: List<String>, id: String): List<String> = if (id in list) list - id else list + id

    /** The picked ones first, then the rest in the server's order. */
    fun ordered(pills: List<CategoryRef>, selected: List<String>): List<CategoryRef> =
        selected.map { id -> pills.firstOrNull { it.id == id } ?: CategoryRef(id, id) } + pills.filter { it.id !in selected }
}

@Serializable
data class CategoryPage(
    val id: String,
    val name: String = "",
    val description: String = "",
    val libraryCount: Int = 0,
    val requestCount: Int? = null,
    /** "shows" or "movies" when the category is one kind (no All / Shows / Movies switch). */
    val only: String? = null,
    val narrow: List<CategoryRef> = emptyList(),
    val items: List<TitleCard> = emptyList(),
    val nextCursor: String? = null,
    val toRequest: List<RequestSuggestion> = emptyList(),
)

/** What Home says about one of its rows (`HomeData.about[row.id]`). */
@Serializable
data class RowAbout(
    val subtitle: String? = null,
    val category: String? = null,
    /** Card id → a short label ("84 min", "New episodes"). */
    val tags: Map<String, String> = emptyMap(),
    /** Shown after the third card, marked Request. */
    val requests: List<RequestSuggestion> = emptyList(),
)

@Serializable
data class MoodTile(val category: String, val name: String = "", val color: String = "#25262C", val art: Art? = null)

@Serializable
data class Moods(val after: String = "", val title: String = "", val tiles: List<MoodTile> = emptyList())

/** A collection shown big ("Watch in one weekend"). */
@Serializable
data class Band(
    val after: String = "",
    val eyebrow: String = "",
    val title: String = "",
    val subtitle: String = "",
    val category: String = "",
    val backdrop: String? = null,
    val items: List<TitleCard> = emptyList(),
    /** Card id → "8 episodes · 7 h". */
    val details: Map<String, String> = emptyMap(),
)

@Serializable
data class NewHotChip(val id: String, val name: String = "")

@Serializable
data class ComingItem(
    /** YYYY-MM-DD. */
    val date: String = "",
    val title: String = "",
    val reason: String = "",
    val tags: String = "",
    val backdrop: String? = null,
    val titleId: String? = null,
    val mediaType: String = "movie",
    val tmdbId: Long? = null,
    /** remind, listed, request, requested or none. */
    val action: String = "none",
)

@Serializable
data class TopEntry(val rank: Int, val item: ChartItem, val status: String = "none", val detail: String = "")

@Serializable
data class TopList(val title: String = "", val subtitle: String = "", val items: List<TopEntry> = emptyList())

@Serializable
data class WatchingHere(val card: TitleCard, val people: Int = 0)

@Serializable
data class ArrivedItem(val card: TitleCard, val tag: String = "")

@Serializable
data class NewHotForYou(
    val region: String = "",
    val regionName: String = "",
    val chips: List<NewHotChip> = emptyList(),
    val chip: String = "all",
    val coming: List<ComingItem> = emptyList(),
    /** "Coming this week", "Coming up for you" (a month ahead when this week has little) or "Coming soon". */
    val comingTitle: String? = null,
    val comingSubtitle: String? = null,
    val top: TopList? = null,
    val watching: List<WatchingHere> = emptyList(),
    val arrived: List<ArrivedItem> = emptyList(),
)

object CategoryText {
    /** A category page's line under a poster: "Series · 2024", "Film · 2023". */
    fun kindYear(t: TitleCard) = listOfNotNull(
        when (t.kind) { "show" -> "Series"; "movie" -> "Film"; else -> null }, t.year?.toString(),
    ).joinToString(" · ")

    /** "1.2K" for 1,234. */
    fun shortCount(n: Int): String {
        if (n < 1000) return n.toString()
        val k = n / 1000.0
        return if (k >= 10) "${Math.round(k)}K" else "${Math.round(k * 10) / 10.0}K"
    }

    /** "THU" and "18" for a YYYY-MM-DD date. */
    fun dayParts(date: String): Pair<String, String> = try {
        val d = LocalDate.parse(date)
        d.dayOfWeek.getDisplayName(TextStyle.SHORT, Locale.getDefault()).uppercase() to d.dayOfMonth.toString()
    } catch (_: Exception) {
        "" to ""
    }

    /** "Crews and vaults. 6,311 in your library, 7,122 more you can ask for." (the design's wording) */
    fun pageLine(p: CategoryPage): String {
        val asks = p.requestCount ?: 0
        val more = if (asks > 0 && p.toRequest.isNotEmpty()) ", ${String.format(Locale.US, "%,d", asks)} more you can ask for" else ""
        return "${p.description} ${String.format(Locale.US, "%,d", p.libraryCount)} in your library$more.".trim()
    }
}
