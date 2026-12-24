@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusGroup
import androidx.compose.ui.semantics.role
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.focus.focusRequester
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.foundation.layout.heightIn
import androidx.compose.ui.layout.layout
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.viewModelScope
import coil3.compose.AsyncImage
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.Art
import androidx.activity.compose.BackHandler
import dev.tachyon.android.data.Band
import dev.tachyon.android.data.CategoryRef
import dev.tachyon.android.data.TreeNode
import dev.tachyon.android.data.TreeParent
import dev.tachyon.android.data.CategoryGroup
import dev.tachyon.android.data.CategoryPage
import dev.tachyon.android.data.CategoryText
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.Moods
import dev.tachyon.android.data.RequestSuggestion
import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.data.loading
import dev.tachyon.android.util.Format
import kotlinx.coroutines.launch

// Categories (the approved Home / Categories / New & Hot design): Home's chips, the Categories
// sheet, mood tiles, the weekend band, a title to request among a row's cards, and a category's page.

/** A frosted pill (Home's All / Shows / Movies / Categories). */
@Composable
fun GlassPill(label: String, selected: Boolean = false, chevron: Boolean = false, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    Row(
        Modifier
            .tvClickable(999f, tv, onClick)
            .then(if (selected) Modifier.background(TColors.Text, CircleShape) else Modifier.glass(CircleShape, GlassWeight.Thin).border(0.5.dp, Color(0x2EFFFFFF), CircleShape))
            .padding(horizontal = if (tv) 18.dp else 14.dp, vertical = if (tv) 9.dp else 7.dp)
            .semantics { this.selected = selected },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(label, color = if (selected) TColors.Ground else TColors.Text, fontSize = if (tv) 16.sp else 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
        if (chevron) Icon(TIcons.Down, contentDescription = null, tint = if (selected) TColors.Ground else TColors.Text, modifier = Modifier.size(if (tv) 15.dp else 13.dp))
    }
}

/** All / Shows / Movies / Categories (a TV leaves out All: Home is where it is). */
@Composable
fun HomeChips(onShows: (() -> Unit)?, onMovies: (() -> Unit)?, onCategories: () -> Unit, modifier: Modifier = Modifier) {
    val tv = LocalIsTv.current
    Row(modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        if (!tv) GlassPill("All", selected = true) {}
        onShows?.let { GlassPill("Shows", onClick = it) }
        onMovies?.let { GlassPill("Movies", onClick = it) }
        GlassPill("Categories", chevron = true, onClick = onCategories)
    }
}

/**
 * Every way into the library, grouped, with a box to find a category at any level. A category with a › has sub-categories
 * under it (four levels down); tap › to go in, and the breadcrumb to go back. On Home a tap opens the category's page. With
 * [selected] (Films, Shows and Search) a tap ticks it instead, several at once, and a parent includes everything under it.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun CategorySheet(app: AppContainer, onPick: (String) -> Unit, onDismiss: () -> Unit, selected: List<String>? = null, startKind: String = "all") {
    val tv = LocalIsTv.current
    val pick = selected != null
    var kind by remember { mutableStateOf(startKind) }
    var find by remember { mutableStateOf("") }
    var state by remember { mutableStateOf<Load<List<CategoryGroup>>>(Load.Loading) }
    var attempt by remember { mutableIntStateOf(0) }
    val trail = remember { mutableStateListOf<Pair<String, String>>() }
    var level by remember { mutableStateOf<Load<List<TreeNode>>>(Load.Loading) }
    var levelParent by remember { mutableStateOf<TreeParent?>(null) }
    var next by remember { mutableStateOf<String?>(null) }
    var moreTick by remember { mutableIntStateOf(0) }
    var found by remember { mutableStateOf<List<TreeNode>?>(null) }
    LaunchedEffect(kind, attempt) { state = loading { app.api.categories(kind) } }
    val here = trail.lastOrNull()
    // a level: the first page, then "Show more" adds the next
    LaunchedEffect(here?.first, kind, attempt) {
        if (here == null) return@LaunchedEffect
        level = Load.Loading; next = null
        level = loading { app.api.categoryTree(here.first, kind).also { levelParent = it.parent; next = it.nextCursor }.items }
    }
    LaunchedEffect(moreTick) {
        val cursor = next
        if (moreTick == 0 || here == null || cursor == null) return@LaunchedEffect
        runCatching { app.api.categoryTree(here.first, kind, cursor) }.onSuccess { page ->
            next = page.nextCursor
            (level as? Load.Ok)?.let { level = Load.Ok(it.value + page.items) }
        }
    }
    val q = find.trim()
    LaunchedEffect(q, kind) {
        if (q.length < 2) { found = null; return@LaunchedEffect }
        kotlinx.coroutines.delay(250)
        found = runCatching { app.api.categorySearch(q, kind) }.getOrDefault(emptyList())
    }
    val pad = if (tv) 64.dp else 20.dp
    @Composable
    fun Item(c: CategoryRef, plain: Boolean, path: List<String> = emptyList()) {
        val on = selected?.contains(c.id) == true
        Row(Modifier.semantics(mergeDescendants = false) {}, horizontalArrangement = Arrangement.spacedBy(2.dp), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.tvClickable(999f, tv) { onPick(c.id) }
                    .background(if (on) TColors.Text else Color(0x14FFFFFF), CircleShape).border(0.5.dp, Color(0x1AFFFFFF), CircleShape)
                    .padding(horizontal = if (tv) 18.dp else 13.dp, vertical = if (tv) 10.dp else 8.dp)
                    .semantics(mergeDescendants = true) {
                        if (!plain) contentDescription = "${(path + c.name).joinToString(", ")}, ${c.count} titles"
                        if (pick) this.selected = on
                    },
                horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically,
            ) {
                if (path.isNotEmpty()) Text(path.joinToString(" › ") + " › ", color = (if (on) TColors.Ground else TColors.Text).copy(alpha = 0.55f), fontSize = if (tv) 13.sp else 12.sp)
                Text(c.name, color = if (on) TColors.Ground else TColors.Text, fontSize = if (tv) 16.sp else 14.sp, fontWeight = FontWeight.Medium)
                if (!plain) Text(CategoryText.shortCount(c.count), color = (if (on) TColors.Ground else TColors.Text).copy(alpha = 0.55f), fontSize = if (tv) 13.sp else 12.sp)
            }
            if (c.hasChildren) {
                Box(
                    Modifier.tvClickable(999f, tv) { find = ""; trail.add(c.id to c.name) }
                        .background(Color(0x14FFFFFF), CircleShape)
                        .padding(horizontal = if (tv) 12.dp else 9.dp, vertical = if (tv) 10.dp else 8.dp)
                        .semantics { contentDescription = "Sub-categories of ${c.name}" },
                ) { Text("›", color = TColors.Text, fontSize = if (tv) 18.sp else 16.sp, fontWeight = FontWeight.Bold) }
            }
        }
    }
    Dialog(onDismiss, DialogProperties(usePlatformDefaultWidth = false)) {
        Column(Modifier.fillMaxSize().background(Color(0xFF15161C)).statusBarsPadding().padding(top = if (tv) 40.dp else 12.dp)) {
            BackHandler(enabled = trail.isNotEmpty()) { trail.removeAt(trail.lastIndex) }
            Row(Modifier.padding(horizontal = pad).fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("Categories", fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 34.sp else 24.sp, color = TColors.Text, modifier = Modifier.weight(1f).semantics { heading() })
                Text("Done", color = TColors.Text, fontSize = if (tv) 18.sp else 15.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.tvClickable(8f, tv, onDismiss).padding(12.dp))
            }
            Column(Modifier.padding(horizontal = pad, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                if (!tv) TTextField(find, { find = it }, "Find a category: heist, '90s, Korean…")
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.focusGroup()) {
                    listOf("all" to "Everything", "shows" to "Shows", "movies" to "Movies").forEach { (k, label) ->
                        GlassPill(label, selected = kind == k) { kind = k }
                    }
                }
                if (trail.isNotEmpty() && q.length < 2) {
                    FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(2.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text("All categories", color = TColors.Text.copy(alpha = 0.85f), fontSize = if (tv) 16.sp else 13.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.tvClickable(8f, tv) { trail.clear() }.padding(6.dp))
                        trail.forEachIndexed { i, c ->
                            Text("›", color = TColors.Text.copy(alpha = 0.5f), fontSize = if (tv) 16.sp else 13.sp)
                            Text(c.second, color = if (i == trail.lastIndex) TColors.Text else TColors.Text.copy(alpha = 0.85f), fontSize = if (tv) 16.sp else 13.sp, fontWeight = FontWeight.SemiBold,
                                modifier = Modifier.tvClickable(8f, tv) { while (trail.size > i + 1) trail.removeAt(trail.lastIndex) }.padding(6.dp))
                        }
                    }
                }
            }
            val results = found
            when {
                q.length >= 2 -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = pad, end = pad, bottom = 40.dp, top = 4.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (results == null) item { Spinner() }
                    else if (results.isEmpty()) item { Text("No category matches “$find”.", color = TColors.Ink2) }
                    else item { FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { results.forEach { n -> Item(n.ref(), false, n.path) } } }
                }
                here != null -> when (val l = level) {
                    is Load.Ok -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = pad, end = pad, bottom = 40.dp, top = 4.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        item { FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Item(CategoryRef(here.first, "All of ${here.second}", levelParent?.count ?: 0), false)
                            l.value.forEach { n -> Item(n.ref(), false) }
                        } }
                        if (l.value.isEmpty()) item { Text("Nothing narrower than this yet.", color = TColors.Ink2) }
                        if (next != null) item { TButton("Show more", { moreTick++ }) }
                    }
                    is Load.Err -> ErrorView(l.message, { attempt++ })
                    Load.Loading -> Spinner()
                }
                else -> when (val s = state) {
                    is Load.Ok -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = pad, end = pad, bottom = 40.dp, top = 4.dp), verticalArrangement = Arrangement.spacedBy(if (tv) 26.dp else 20.dp)) {
                        if (s.value.isEmpty()) item { Text("Nothing here yet.", color = TColors.Ink2) }
                        items(s.value, key = { it.id }) { g ->
                            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text(g.name, color = TColors.Text.copy(alpha = 0.62f), fontSize = if (tv) 16.sp else 13.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.semantics { heading() })
                                    if (g.id == "topics" || g.id == "decades") {
                                        Text("See all", color = TColors.Text.copy(alpha = 0.7f), fontSize = if (tv) 15.sp else 12.sp, modifier = Modifier.tvClickable(8f, tv) { trail.add(g.id to g.name) }.padding(horizontal = 10.dp, vertical = 4.dp))
                                    }
                                }
                                FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    g.items.forEach { c -> Item(c, g.id == "moods") }
                                }
                            }
                        }
                    }
                    is Load.Err -> ErrorView(s.message, { attempt++ })
                    Load.Loading -> Spinner()
                }
            }
        }
    }
}

/**
 * Films, Shows and Search: a Categories button that opens the same sheet as Home's (so the same categories, with the same
 * sub-categories to drill into), and what is picked as chips you can take off. Several: Match all (a title in every one, the default) or Match any.
 */
@Composable
fun CategoryPickerRow(app: AppContainer, kind: String, selected: List<String>, pad: androidx.compose.ui.unit.Dp, onToggle: (String) -> Unit, onClear: () -> Unit, matchAny: Boolean = false, onMatchAny: ((Boolean) -> Unit)? = null) {
    var open by remember { mutableStateOf(false) }
    val names = remember { mutableStateMapOf<String, String>() }
    LaunchedEffect(selected.toList()) {
        selected.filter { it !in names }.forEach { id -> names[id] = runCatching { app.api.categoryName(id) }.getOrDefault(id) }
    }
    LazyRow(Modifier.holdSides().focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), verticalAlignment = Alignment.CenterVertically) {
        item(key = "button") { GlassPill(if (selected.isEmpty()) "Categories" else "Categories (${selected.size})", chevron = true) { open = true } }
        items(selected, key = { it }) { id -> Chip((names[id] ?: id) + "  ✕", true) { onToggle(id) } }
        if (selected.size > 1 && onMatchAny != null) {
            item(key = "match-all") { Chip("Match all", !matchAny) { onMatchAny(false) } }
            item(key = "match-any") { Chip("Match any", matchAny) { onMatchAny(true) } }
        }
        if (selected.size > 1) item(key = "clear") { Chip("Clear", false, onClick = onClear) }
    }
    if (open) CategorySheet(app, onPick = onToggle, onDismiss = { open = false }, selected = selected, startKind = kind)
}

/** "In the mood for something…": a tile per mood. Two columns on a phone, one row on a TV. */
@Composable
fun MoodTiles(moods: Moods, openCategory: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    Section(moods.title) {
        @Composable
        fun tile(t: dev.tachyon.android.data.MoodTile, modifier: Modifier) {
            Box(
                modifier.height(if (tv) 96.dp else 64.dp).tvClickable(12f, tv) { openCategory(t.category) }
                    .clip(RoundedCornerShape(12.dp)).background(Format.parseColor(t.color, TColors.Fill))
                    .semantics(mergeDescendants = true) { contentDescription = t.name },
            ) {
                t.art?.let { art ->
                    ArtBox(
                        art, "", ArtKind.Poster,
                        Modifier.align(Alignment.TopEnd).offset(x = 10.dp, y = (-14).dp).width(if (tv) 80.dp else 66.dp).aspectRatio(2f / 3f)
                            .rotate(12f).shadow(9.dp, RoundedCornerShape(6.dp)).alpha(0.85f),
                        corner = 6.dp, showTitleWhenEmpty = false,
                    )
                }
                Text(
                    t.name, color = TColors.Text, fontSize = if (tv) 18.sp else 15.sp, fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.align(Alignment.BottomStart).padding(start = 12.dp, bottom = 10.dp, end = 60.dp),
                )
            }
        }
        if (tv) {
            LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                items(moods.tiles, key = { it.category }) { tile(it, Modifier.width(220.dp)) }
            }
        } else {
            Column(Modifier.padding(horizontal = pad), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                moods.tiles.chunked(2).forEach { pair ->
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        pair.forEach { tile(it, Modifier.weight(1f)) }
                        if (pair.size == 1) Spacer(Modifier.weight(1f))
                    }
                }
            }
        }
    }
}

/** A collection shown big: its own backdrop, a few titles, and the way into all of it. */
@Composable
fun BandView(band: Band, open: (TitleCard) -> Unit, openCategory: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val accent = LocalAccent.current
    Box(Modifier.fillMaxWidth()) {
        band.backdrop?.let { b ->
            ArtBox(Art(backdrop = b), "", ArtKind.Backdrop, Modifier.matchParentSize().alpha(0.45f), corner = 0.dp, showTitleWhenEmpty = false)
        }
        Box(Modifier.matchParentSize().background(Brush.verticalGradient(0f to TColors.Ground, 0.3f to TColors.Ground.copy(alpha = 0.5f), 0.75f to TColors.Ground.copy(alpha = 0.75f), 1f to TColors.Ground)))
        Column(Modifier.padding(vertical = if (tv) 32.dp else 22.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Column(Modifier.padding(horizontal = pad), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(band.eyebrow, color = accent, fontSize = if (tv) 14.sp else 12.sp, fontWeight = FontWeight.SemiBold)
                Text(band.title, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 36.sp else 26.sp, color = TColors.Text, modifier = Modifier.semantics { heading() })
                Text(band.subtitle, color = TColors.Text.copy(alpha = 0.72f), fontSize = if (tv) 16.sp else 13.sp)
            }
            LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = pad, vertical = if (tv) FocusRoom else 4.dp), horizontalArrangement = Arrangement.spacedBy(if (tv) 12.dp else 8.dp)) {
                items(band.items, key = { it.id }) { c ->
                    val w = if (tv) 240.dp else 150.dp
                    Column(Modifier.width(w), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        ArtBox(c.art, c.title, ArtKind.Thumb, Modifier.width(w).aspectRatio(16f / 9f).rememberFocus(focusKey("row", c.id)).tvClickable(14f, tv) { open(c) }, corner = 14.dp, titleSize = 14)
                        Text(c.title, color = TColors.Text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        band.details[c.id]?.let { Text(it, color = TColors.Text.copy(alpha = 0.65f), fontSize = 12.sp, maxLines = 1) }
                    }
                }
            }
            Text(
                "See the collection", color = TColors.Ground, fontSize = if (tv) 16.sp else 13.5.sp, fontWeight = FontWeight.SemiBold,
                modifier = Modifier.padding(horizontal = pad).tvClickable(999f, tv) { openCategory(band.category) }.background(TColors.Text, CircleShape).padding(horizontal = 16.dp, vertical = 9.dp),
            )
        }
    }
}

/** A short label on a card ("84 min", "New episodes", "Request"). */
@Composable
fun CardTag(text: String, modifier: Modifier = Modifier) {
    Text(
        text, color = TColors.Text, fontSize = 10.5.sp, fontWeight = FontWeight.SemiBold, maxLines = 1,
        modifier = modifier.padding(6.dp).glass(CircleShape, GlassWeight.Thin).background(TColors.Ground.copy(alpha = 0.5f), CircleShape).padding(horizontal = 7.dp, vertical = 2.dp),
    )
}

/** The one place the search chip colours live: Play is dark glass, Request and Requested a soft purple tint over a dark base.
 *  White text and an edge on both, so they read on a white poster and on a black one. */
object SearchChipColors {
    val PlayBg = Color(0xC70E101C)   // dark glass
    val PlayInk = Color(0xFFFFFFFF)
    val PlayEdge = Color(0x59FFFFFF)
    val AskBg = Color(0xE05A5EAC)    // soft purple tint over a dark base, so it reads on a white poster
    val AskInk = Color(0xFFFFFFFF)
    val AskEdge = Color(0xBFC8CCFF)
}

/** Links a TV card with its chip, so the D-pad can step from one to the other (Down from a poster, Right from a row). */
class ChipLink {
    val chip = androidx.compose.ui.focus.FocusRequester()
    val host = androidx.compose.ui.focus.FocusRequester()
    var hostFocused by mutableStateOf(false)
}

@Composable
fun rememberChipLink() = remember { ChipLink() }

/** Put before the card's tvClickable. On a TV, [toChip] (Down for a poster, Right for a row) moves focus to the card's chip. */
fun Modifier.chipHost(link: ChipLink?, tv: Boolean, toChip: androidx.compose.ui.input.key.Key = androidx.compose.ui.input.key.Key.DirectionDown): Modifier =
    if (link == null || !tv) this else this
        .focusRequester(link.host)
        .onFocusChanged { link.hostFocused = it.isFocused }
        .onKeyEvent { e ->
            if (link.hostFocused && e.type == androidx.compose.ui.input.key.KeyEventType.KeyDown && e.key == toChip) { runCatching { link.chip.requestFocus() }.isSuccess } else false
        }

/**
 * The chip at the bottom-left of a search result: Play, + Request or Requested. Given [onClick] it is a button of its own
 * (44dp to tap on a phone; a second focus target on a TV, see [chipHost]) and "Requested" stays a plain label.
 */
@Composable
fun SearchPillChip(
    pill: dev.tachyon.android.data.SearchPill, modifier: Modifier = Modifier, description: String? = null, busy: Boolean = false,
    link: ChipLink? = null, back: androidx.compose.ui.input.key.Key = androidx.compose.ui.input.key.Key.DirectionUp, onClick: (() -> Unit)? = null,
) {
    val tv = LocalIsTv.current
    val play = pill == dev.tachyon.android.data.SearchPill.Play
    val live = onClick != null && pill != dev.tachyon.android.data.SearchPill.Requested
    val bg = if (play) SearchChipColors.PlayBg else SearchChipColors.AskBg
    val ink = if (play) SearchChipColors.PlayInk else SearchChipColors.AskInk
    val edge = if (play) SearchChipColors.PlayEdge else SearchChipColors.AskEdge
    val mark = when (pill) { dev.tachyon.android.data.SearchPill.Play -> "▶ "; dev.tachyon.android.data.SearchPill.Request -> "+ "; else -> "✓ " }
    val label = if (busy) "Requesting…" else pill.label
    val focus = if (live && tv && link != null) Modifier
        .focusRequester(link.chip)
        .onKeyEvent { e -> if (e.type == androidx.compose.ui.input.key.KeyEventType.KeyDown && e.key == back) { runCatching { link.host.requestFocus() }.isSuccess } else false } else Modifier
    val tap = when {
        !live -> Modifier
        tv -> focus.tvClickable(999f, true, 1.12f) { if (!busy) onClick!!() }
        else -> Modifier.clickable(interactionSource = null, indication = null) { if (!busy) onClick!!() }
    }
    val a11y = if (description != null && live) Modifier.semantics { contentDescription = description; if (live) role = androidx.compose.ui.semantics.Role.Button } else Modifier
    // A phone taps the whole 44dp box around the chip; a TV focuses the chip itself.
    Box(
        modifier.then(if (live && !tv) Modifier.sizeIn(minWidth = 44.dp, minHeight = 44.dp).then(tap).then(a11y) else Modifier).then(if (tv) Modifier.padding(7.dp) else Modifier),
        contentAlignment = Alignment.BottomStart,
    ) {
        Text(
            mark + label, color = ink, fontSize = if (tv) 11.sp else 10.5.sp, fontWeight = FontWeight.Normal, maxLines = 1,
            modifier = Modifier.then(if (tv) tap.then(a11y) else Modifier.padding(6.dp))
                .shadow(2.dp, CircleShape).background(bg, CircleShape).border(1.dp, edge, CircleShape)
                .padding(horizontal = if (tv) 9.dp else 7.dp, vertical = if (tv) 3.dp else 2.dp),
        )
    }
}

/** A title the server doesn't have, among a row's cards: its page, where it can be requested. */
@Composable
fun RequestPosterCard(item: RequestSuggestion, openTmdb: (String, Long) -> Unit) {
    val tv = LocalIsTv.current
    val w = if (tv) 112.dp else 124.dp
    Column(Modifier.width(w), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(
            Modifier.width(w).aspectRatio(2f / 3f).rememberFocus("tmdb/${item.mediaType}-${item.tmdbId}").tvClickable(14f, tv) { openTmdb(item.mediaType, item.tmdbId) }.clip(RoundedCornerShape(14.dp)).background(TColors.Fill1)
                .semantics(mergeDescendants = true) { contentDescription = "${item.title}, not on the server, ${if (item.requested) "requested" else "can be requested"}" },
        ) {
            item.poster?.let { AsyncImage(model = it, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize()) }
            CardTag(if (item.requested) "Requested" else "Request", Modifier.align(Alignment.BottomStart))
        }
        Text(item.title, color = TColors.Text, fontSize = 13.sp, lineHeight = 17.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** What a category page shows and can do; CategoryVm is the real one (screenshot tests use a fixed one). */
interface CategoryState {
    val page: Load<CategoryPage>
    val more: List<TitleCard>
    val cursor: String?
    val loadingMore: Boolean
    val kind: String
    val chip: String?
    val sort: String
    val asked: Set<String>
    fun refresh()
    fun pickKind(k: String)
    fun pickChip(c: String?)
    fun pickSort(s: String)
    fun loadMore()
    fun request(r: RequestSuggestion)
}

class CategoryVm(private val app: AppContainer, val id: String) : androidx.lifecycle.ViewModel(), CategoryState {
    override var page by mutableStateOf<Load<CategoryPage>>(Load.Loading); private set
    override var more by mutableStateOf<List<TitleCard>>(emptyList()); private set
    override var cursor by mutableStateOf<String?>(null); private set
    override var loadingMore by mutableStateOf(false); private set
    override var kind by mutableStateOf("all"); private set
    override var chip by mutableStateOf<String?>(null); private set
    override var sort by mutableStateOf("best"); private set
    override var asked by mutableStateOf<Set<String>>(emptySet()); private set

    init { refresh() }

    override fun refresh() {
        val (k, c, s) = Triple(kind, chip, sort)
        viewModelScope.launch {
            more = emptyList()
            page = loading { app.api.category(id, k, c, s) }
            cursor = (page as? Load.Ok)?.value?.nextCursor
        }
    }

    override fun pickKind(k: String) { kind = k; refresh() }
    override fun pickChip(c: String?) { chip = c; refresh() }
    override fun pickSort(s: String) { sort = s; refresh() }

    override fun loadMore() {
        val c = cursor ?: return
        if (loadingMore) return
        loadingMore = true
        viewModelScope.launch {
            runCatching { app.api.category(id, kind, chip, sort, limit = 200, cursor = c) }.onSuccess {
                more = more + it.items
                cursor = it.nextCursor
            }
            loadingMore = false
        }
    }

    override fun request(r: RequestSuggestion) {
        viewModelScope.launch {
            runCatching { app.api.createRequest(r.mediaType, r.tmdbId) }.onSuccess { asked = asked + "${r.mediaType}-${r.tmdbId}" }
        }
    }
}

private val SORTS = listOf("best" to "Best rated", "newest" to "Newest", "added" to "Recently added", "name" to "A to Z")

/** One category: what the library has, narrowed and sorted, and what it could ask for. Laid out
 *  like the approved design (Phone · A category): a 330dp backdrop that fades out, the name and
 *  count over it, the kind pills and sort, "Narrow it down", three rows of the library with
 *  "Show all", then what could be requested. A TV gets the same page, wider. */
@Composable
fun CategoryScreen(vm: CategoryState, open: (TitleCard) -> Unit, onBack: () -> Unit, openTmdb: (String, Long) -> Unit) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val inset = LocalTopInset.current
    var sortMenu by remember { mutableStateOf(false) }
    // the first rows only, until "Show all" (a new filter or sort starts folded again)
    var showAll by rememberSaveable(vm.kind, vm.chip, vm.sort) { mutableStateOf(false) }
    when (val s = vm.page) {
        Load.Loading -> Spinner()
        is Load.Err -> ErrorView(s.message, vm::refresh)
        is Load.Ok -> {
            val p = s.value
            val items = p.items + vm.more
            val columns = if (tv) 7 else 3
            val shown = if (showAll) items else items.take(columns * if (tv) 2 else 3)
            // After "Show all" / "Show more", a TV's focus goes to the first new title, not the pill
            // that moved to the end of the longer list (which dragged the page to the bottom).
            var focusFrom by remember { mutableStateOf<Int?>(null) }
            var focusId by remember { mutableStateOf<String?>(null) }
            val focusNew = remember { androidx.compose.ui.focus.FocusRequester() }
            LaunchedEffect(focusFrom, shown.size) {
                val from = focusFrom ?: return@LaunchedEffect
                if (shown.size > from) { focusId = shown[from].id; focusFrom = null }
            }
            LaunchedEffect(focusId) {
                if (focusId == null) return@LaunchedEffect
                repeat(5) {
                    androidx.compose.runtime.withFrameNanos { }
                    if (runCatching { focusNew.requestFocus() }.isSuccess) { focusId = null; return@LaunchedEffect }
                }
                focusId = null
            }
            val backdrop = items.firstOrNull { it.art.backdrop != null }?.art
            val heroHeight = if (tv) 300.dp else 330.dp
            LazyVerticalGrid(
                GridCells.Fixed(columns), Modifier.fillMaxSize().background(TColors.Ground).holdSides(),
                contentPadding = PaddingValues(start = pad, end = pad, bottom = if (tv) 40.dp else 140.dp),
                horizontalArrangement = Arrangement.spacedBy(if (tv) 16.dp else 8.dp), verticalArrangement = Arrangement.spacedBy(if (tv) 18.dp else 10.dp),
            ) {
                // the backdrop, edge to edge behind the name, then the name and the count
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Box(Modifier.fillMaxWidth()) {
                        if (backdrop != null) Box(Modifier.bleed(pad, behind = true).height(heroHeight)) {
                            Box(
                                Modifier.matchParentSize()
                                    .graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
                                    .drawWithContent {
                                        drawContent()
                                        drawRect(Brush.verticalGradient(0f to Color.Black, 0.4f to Color.Black, 1f to Color.Transparent), blendMode = BlendMode.DstIn)
                                    },
                            ) { ArtBox(backdrop, "", ArtKind.Backdrop, Modifier.matchParentSize(), corner = 0.dp, showTitleWhenEmpty = false) }
                            Box(Modifier.matchParentSize().background(Brush.verticalGradient(0f to TColors.Ground.copy(alpha = 0.7f), 0.35f to TColors.Ground.copy(alpha = 0.2f), 1f to TColors.Ground.copy(alpha = 0.85f))))
                        }
                        Column(Modifier.padding(top = inset + 2.dp)) {
                            if (!tv) Box(
                                Modifier.offset(x = (-12).dp).size(44.dp).tvClickable(999f, false, onBack).semantics { contentDescription = "Back" },
                                contentAlignment = Alignment.Center,
                            ) { Icon(TIcons.Back, contentDescription = null, tint = TColors.Text, modifier = Modifier.size(22.dp)) }
                            Spacer(Modifier.height(if (tv) 120.dp else 124.dp))
                            Text(p.name, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 48.sp else 34.sp, lineHeight = if (tv) 50.sp else 35.sp, letterSpacing = (if (tv) -1.7 else -1.2).sp, color = TColors.Text, modifier = Modifier.semantics { heading() })
                            Spacer(Modifier.height(8.dp))
                            Text(CategoryText.pageLine(p), color = TColors.Text.copy(alpha = 0.75f), fontSize = if (tv) 17.sp else 14.sp, lineHeight = if (tv) 25.sp else 20.sp)
                        }
                    }
                }
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Row(Modifier.fillMaxWidth().padding(top = 6.dp).focusGroup(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (p.only == null) listOf("all" to "All", "shows" to "Shows", "movies" to "Movies").forEach { (k, label) -> KindPill(label, vm.kind == k) { vm.pickKind(k) } }
                        Spacer(Modifier.weight(1f))
                        Box {
                            Row(Modifier.tvClickable(8f, tv) { sortMenu = true }.padding(vertical = 7.dp, horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text(SORTS.firstOrNull { it.first == vm.sort }?.second ?: "Best rated", color = TColors.Text.copy(alpha = 0.75f), fontSize = if (tv) 16.sp else 14.sp, fontWeight = FontWeight.Medium)
                                Icon(TIcons.Down, contentDescription = null, tint = TColors.Text.copy(alpha = 0.75f), modifier = Modifier.size(14.dp))
                            }
                            DropdownMenu(sortMenu, { sortMenu = false }) {
                                SORTS.forEach { (k, label) -> DropdownMenuItem(text = { Text(label) }, onClick = { sortMenu = false; vm.pickSort(k) }) }
                            }
                        }
                    }
                }
                if (p.narrow.isNotEmpty()) item(span = { GridItemSpan(maxLineSpan) }) {
                    Column(Modifier.padding(top = 6.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("Narrow it down", color = TColors.Text.copy(alpha = 0.62f), fontSize = if (tv) 15.sp else 13.sp, fontWeight = FontWeight.SemiBold)
                        FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            p.narrow.forEach { n ->
                                val on = vm.chip == n.id
                                Box(
                                    Modifier.heightIn(min = if (tv) 40.dp else 34.dp)
                                        .tvClickable(999f, tv) { vm.pickChip(if (on) null else n.id) }
                                        .then(if (on) Modifier.background(TColors.Text, CircleShape) else Modifier.border(0.5.dp, Color(0x38FFFFFF), CircleShape))
                                        .padding(horizontal = 12.dp).semantics { selected = on },
                                    contentAlignment = Alignment.Center,
                                ) { Text(n.name, color = if (on) TColors.Ground else TColors.Text, fontSize = if (tv) 15.sp else 13.5.sp, fontWeight = FontWeight.Medium) }
                            }
                        }
                    }
                }
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Column(Modifier.padding(top = 6.dp)) {
                        SectionHeading("In your library")
                        if (items.isEmpty()) Text("Nothing in your library fits${if (vm.chip == null) "" else " with that filter"} yet.", color = TColors.Ink2, fontSize = 14.sp, modifier = Modifier.padding(top = 10.dp))
                    }
                }
                // the poster carries the name; under it just "Series · 2024" (the design)
                items(shown, key = { it.id }) { c ->
                    Column(Modifier.fillMaxWidth().semantics(mergeDescendants = true) { contentDescription = "${c.title}, ${CategoryText.kindYear(c)}" }, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        ArtBox(c.art, c.title, ArtKind.Poster, Modifier.fillMaxWidth().aspectRatio(2f / 3f).rememberFocus(focusKey("grid", c.id)).then(if (tv && c.id == focusId) Modifier.focusRequester(focusNew) else Modifier).tvClickable(7f, tv) { open(c) }, corner = 7.dp, titleSize = if (tv) 14 else 13)
                        Text(CategoryText.kindYear(c), color = TColors.Text.copy(alpha = 0.68f), fontSize = if (tv) 14.sp else 12.sp, maxLines = 1)
                    }
                }
                val folded = !showAll && p.libraryCount > shown.size
                if (folded || vm.cursor != null) item(span = { GridItemSpan(maxLineSpan) }) {
                    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                        val label = when {
                            vm.loadingMore -> "Loading…"
                            folded || p.libraryCount - items.size <= 200 -> "Show all ${String.format(java.util.Locale.US, "%,d", p.libraryCount)}"
                            else -> "Show more"
                        }
                        SoftPill(label) {
                            if (tv) focusFrom = if (folded) shown.size else items.size
                            if (folded) { showAll = true; if (items.size < p.libraryCount) vm.loadMore() } else vm.loadMore()
                        }
                    }
                }
                if (p.toRequest.isNotEmpty()) item(span = { GridItemSpan(maxLineSpan) }) {
                    Column(Modifier.padding(top = 6.dp).bleedEnd(pad), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                            SectionHeading("Not on the server yet")
                            Text("Popular in this category: ask and it arrives on its own", color = TColors.Text.copy(alpha = 0.65f), fontSize = if (tv) 15.sp else 12.5.sp)
                        }
                        LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(end = pad, top = if (tv) FocusRoom else 0.dp, bottom = if (tv) FocusRoom else 0.dp), horizontalArrangement = Arrangement.spacedBy(if (tv) 16.dp else 10.dp)) {
                            items(p.toRequest, key = { "${it.mediaType}-${it.tmdbId}" }) { r ->
                                val w = if (tv) 150.dp else 112.dp
                                val done = r.requested || "${r.mediaType}-${r.tmdbId}" in vm.asked
                                Column(Modifier.width(w), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                    Box(Modifier.width(w).aspectRatio(2f / 3f).rememberFocus("tmdb/${r.mediaType}-${r.tmdbId}").tvClickable(7f, tv) { openTmdb(r.mediaType, r.tmdbId) }.clip(RoundedCornerShape(7.dp)).background(TColors.Fill1).alpha(0.88f)) {
                                        r.poster?.let { AsyncImage(model = it, contentDescription = r.title, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize()) }
                                    }
                                    Text(r.title, color = TColors.Text, fontSize = if (tv) 15.sp else 12.5.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Box(
                                        Modifier.fillMaxWidth().height(if (tv) 40.dp else 32.dp)
                                            .tvClickable(999f, tv) { if (!done) vm.request(r) }
                                            .background(if (done) Color(0x17FFFFFF) else TColors.Text, CircleShape)
                                            .semantics { contentDescription = if (done) "${r.title}: requested" else "Request ${r.title}" },
                                        contentAlignment = Alignment.Center,
                                    ) { Text(if (done) "Requested" else "Request", color = if (done) TColors.Text else TColors.Ground, fontSize = if (tv) 15.sp else 13.sp, fontWeight = FontWeight.SemiBold) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/** All / Shows / Movies on a category page: solid when picked, a soft fill otherwise (the design). */
@Composable
private fun KindPill(label: String, selected: Boolean, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    Text(
        label, color = if (selected) TColors.Ground else TColors.Text, fontSize = if (tv) 16.sp else 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1,
        modifier = Modifier.tvClickable(999f, tv, onClick)
            .background(if (selected) TColors.Text else Color(0x17FFFFFF), CircleShape)
            .padding(horizontal = 14.dp, vertical = 7.dp)
            .semantics { this.selected = selected },
    )
}

/** "Show all 96": a soft pill. */
@Composable
private fun SoftPill(label: String, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    Text(
        label, color = TColors.Text, fontSize = if (tv) 16.sp else 14.sp, fontWeight = FontWeight.SemiBold,
        modifier = Modifier.tvClickable(999f, tv, onClick).background(Color(0x17FFFFFF), CircleShape).padding(horizontal = 18.dp, vertical = 10.dp),
    )
}

/** A category page's section title: 17, semibold, tight. */
@Composable
private fun SectionHeading(text: String) {
    val tv = LocalIsTv.current
    Text(text, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 22.sp else 17.sp, letterSpacing = (-0.25).sp, color = TColors.Text, modifier = Modifier.semantics { heading() })
}

/** Widens an item past the grid's side padding, so it reaches the screen's edges. [behind] takes
 *  no room of its own: the backdrop sits behind the name and the page carries on under it. */
private fun Modifier.bleed(pad: androidx.compose.ui.unit.Dp, behind: Boolean = false) = layout { m, c ->
    val extra = pad.roundToPx() * 2
    val p = m.measure(c.copy(minWidth = c.maxWidth + extra, maxWidth = c.maxWidth + extra, minHeight = 0, maxHeight = androidx.compose.ui.unit.Constraints.Infinity))
    layout(c.maxWidth, if (behind) 0 else p.height) { p.place(-extra / 2, 0) }
}

/** Widens an item past the grid's right padding only (a row that runs off the right edge). */
private fun Modifier.bleedEnd(pad: androidx.compose.ui.unit.Dp) = layout { m, c ->
    val extra = pad.roundToPx()
    val p = m.measure(c.copy(minWidth = c.maxWidth + extra, maxWidth = c.maxWidth + extra))
    layout(c.maxWidth, p.height) { p.place(0, 0) }
}

/** Inside one hideable category, a level at a time: hide any sub-category, or go deeper. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HideDrill(vm: SettingsVm, root: dev.tachyon.android.data.HideRow) {
    val trail = remember(root.id) { mutableStateListOf(root.id to root.name) }
    var items by remember(root.id) { mutableStateOf<List<TreeNode>?>(null) }
    var next by remember(root.id) { mutableStateOf<String?>(null) }
    var more by remember(root.id) { mutableIntStateOf(0) }
    val here = trail.last()
    LaunchedEffect(here.first, vm.hideRows) {
        items = null; next = null
        runCatching { vm.hideTree(here.first) }.onSuccess { items = it.items; next = it.nextCursor }.onFailure { items = emptyList() }
    }
    LaunchedEffect(more) {
        val c = next ?: return@LaunchedEffect
        if (more == 0) return@LaunchedEffect
        runCatching { vm.hideTree(here.first, c) }.onSuccess { items = items.orEmpty() + it.items; next = it.nextCursor }
    }
    Column(Modifier.padding(start = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            trail.forEachIndexed { i, c ->
                if (i > 0) Text("›", color = TColors.Muted2)
                Text(c.second, color = TColors.Text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.tvClickable(8f, LocalIsTv.current) { while (trail.size > i + 1) trail.removeAt(trail.lastIndex) }.padding(6.dp))
            }
        }
        val list = items
        if (list == null) Text("Loading…", color = TColors.Muted2, fontSize = 13.sp)
        else if (list.isEmpty()) Text("Nothing narrower than this.", color = TColors.Muted2, fontSize = 13.sp)
        FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            list.orEmpty().forEach { n ->
                Chip(n.name, n.hidden || n.hiddenAbove) { if (!vm.hideSaving && !n.hiddenAbove) vm.toggleHidden(n.id) }
                if (n.hasChildren) Chip("›", false) { trail.add(n.id to n.name) }
            }
        }
        if (next != null) TButton("Show more", { more++ })
    }
}

/** Settings > Hide categories: titles in a picked category (at any level) stay out of Home, Films, Shows and Search for this profile. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun HideCategoriesRows(vm: SettingsVm, profileName: String?) {
    Text(
        "Anything in a category you pick here stays out of Home, Movies, Shows and Search for ${profileName ?: "this profile"}. Tap › to hide just part of one, like a single topic inside Thrillers. Other profiles aren't affected, and you can bring a category back any time.",
        color = TColors.Muted2, fontSize = 13.sp,
    )
    var open by remember { mutableStateOf<String?>(null) }
    val groups = vm.hideRows.groupBy { it.group }
    groups.forEach { (name, rows) ->
        Text(name, fontWeight = FontWeight.SemiBold, modifier = Modifier.semantics { heading() })
        FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            rows.forEach { r ->
                Chip(r.name, r.hidden) { if (!vm.hideSaving) vm.toggleHidden(r.id) }
                if (name != "Narrower") Chip("›", open == r.id) { open = if (open == r.id) null else r.id }
            }
        }
        rows.firstOrNull { it.id == open }?.let { HideDrill(vm, it) }
    }
    if (vm.hideRows.any { it.hidden }) TButton("Show everything again", vm::showEverything)
    vm.hideError?.let { Text(it, color = TColors.Muted2, fontSize = 13.sp) }
}
