package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.layout
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.data.*
import kotlinx.coroutines.launch
import dev.tachyon.android.util.Format

@Composable
fun screenPad(): Dp = if (LocalIsTv.current) 48.dp else 20.dp

@Composable
fun ScreenTitle(text: String, modifier: Modifier = Modifier) {
    Text(text, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (LocalIsTv.current) 30.sp else 26.sp, modifier = modifier)
}

/** Modal card used for small forms and pickers; Back dismisses it. */
@Composable
fun TDialog(title: String, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Dialog(onDismissRequest = onDismiss) {
      CompositionLocalProvider(LocalHaze provides null) {
        Column(
            Modifier.widthIn(max = 420.dp).glass(RoundedCornerShape(24.dp), GlassWeight.Thick).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            content()
        }
      }
    }
}

/** Triggers [onMore] when the grid scrolls within a dozen items of its end. */
@Composable
fun rememberGridPaging(onMore: () -> Unit, itemCount: Int): androidx.compose.foundation.lazy.grid.LazyGridState {
    val state = rememberLazyGridState()
    val nearEnd by remember { derivedStateOf {
        val info = state.layoutInfo
        val last = info.visibleItemsInfo.lastOrNull()?.index ?: 0
        info.totalItemsCount > 0 && last >= info.totalItemsCount - 12
    } }
    LaunchedEffect(nearEnd, itemCount) { if (nearEnd) onMore() }
    return state
}

fun LazyGridScope.pagedFooter(loading: Boolean, error: String?, empty: Boolean, emptyText: String, retry: () -> Unit) {
    if (loading) item(span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.fillMaxWidth().height(64.dp)) { Spinner() } }
    error?.let { err -> item(span = { GridItemSpan(maxLineSpan) }) { Column { Text(err, color = TColors.Muted2); TButton("Try again", retry, primary = true) } } }
    if (empty && !loading && error == null) item(span = { GridItemSpan(maxLineSpan) }) { Text(emptyText, color = TColors.Muted, modifier = Modifier.padding(vertical = 24.dp)) }
}

// ---- watchlist ----

@Composable
fun WatchlistScreen(vm: WatchlistVm, onOpen: (TitleCard) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val state = rememberGridPaging(vm::loadMore, vm.items.size)
    LazyVerticalGrid(
        state = state, columns = GridCells.Adaptive(if (tv) 110.dp else 108.dp), modifier = Modifier.fillMaxSize().holdSides(),
        contentPadding = PaddingValues(start = pad, end = pad, top = 12.dp, bottom = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Column {
                ScreenTitle("Watchlist")
                LazyRow(Modifier.holdSides(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = FocusRoom, horizontal = FocusRoom)) {
                    items(listOf("all" to "All", "movie" to "Movies", "show" to "Shows"), key = { it.first }) { (k, label) -> Chip(label, vm.kind == k) { vm.pick(k) } }
                }
            }
        }
        items(vm.items, key = { it.id }) { c -> PosterCard(c, { onOpen(c) }, Modifier.fillMaxWidth()) }
        pagedFooter(vm.loading, vm.error, vm.items.isEmpty(), when (vm.kind) { "movie" -> "No movies on your watchlist yet."; "show" -> "No shows on your watchlist yet."; else -> "Nothing on your watchlist yet. Add titles from their page." }, vm::loadMore)
    }
}

// ---- collections ----

/** 2x2 mosaic of up to four posters. */
@Composable
fun Mosaic(art: List<Art>, name: String, size: Dp, modifier: Modifier = Modifier) {
    Column(modifier.size(size).clip(RoundedCornerShape(12.dp)).background(TColors.Surface2), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        if (art.isEmpty()) Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text(name.take(1).uppercase(), fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = 32.sp, color = TColors.Muted) }
        else {
            val cells = (art + List(4) { null }).take(4)
            cells.chunked(2).forEach { row ->
                Row(Modifier.weight(1f).fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    row.forEach { a ->
                        if (a != null) ArtBox(a, "", ArtKind.Poster, Modifier.weight(1f).fillMaxHeight(), corner = 0.dp, showTitleWhenEmpty = false)
                        else Box(Modifier.weight(1f).fillMaxHeight().background(TColors.Surface))
                    }
                }
            }
        }
    }
}

@Composable
private fun ListCard(name: String, line: String, art: List<Art>, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    val size = if (tv) 130.dp else 150.dp
    Column(Modifier.width(size), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Mosaic(art, name, size, Modifier.rememberFocus("list/$name").tvClickable(12f, tv, onClick))
        Text(name, fontWeight = FontWeight.SemiBold, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(line, color = TColors.Muted, fontSize = 12.sp, maxLines = 1)
    }
}

/** Collections: the streaming charts on top, then the collections, searchable and sortable. */
class CollectionsVm(private val app: dev.tachyon.android.AppContainer) : androidx.lifecycle.ViewModel() {
    var state by mutableStateOf<Load<List<CollectionSummary>>>(Load.Loading); private set
    var charts by mutableStateOf<List<Chart>>(emptyList()); private set
    var query by mutableStateOf(""); private set
    var byName by mutableStateOf(false); private set
    private var job: kotlinx.coroutines.Job? = null
    init {
        refresh()
        viewModelScope.launch { charts = runCatching { app.api.charts() }.getOrDefault(emptyList()) }
    }
    fun refresh() {
        val (q, n) = query to byName
        job?.cancel()
        job = viewModelScope.launch { state = loading { app.api.collections(q.ifBlank { null }, n) } }
    }
    fun search(q: String) { if (q.trim() != query) { query = q.trim(); refresh() } }
    fun sortByName(on: Boolean) { if (on != byName) { byName = on; refresh() } }
}

@Composable
fun CollectionsScreen(vm: CollectionsVm, chartRow: @Composable (Chart) -> Unit, onOpen: (CollectionSummary) -> Unit) {
    val pad = screenPad()
    val tv = LocalIsTv.current
    var text by remember { mutableStateOf(vm.query) }
    LazyVerticalGrid(
        columns = GridCells.Adaptive(if (tv) 130.dp else 150.dp), modifier = Modifier.fillMaxSize().holdSides(),
        contentPadding = PaddingValues(start = pad, end = pad, top = 12.dp, bottom = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) { ScreenTitle("Collections") }
        if (vm.query.isBlank()) {
            vm.charts.filter { it.items.isNotEmpty() }.forEach { c ->
                item(span = { GridItemSpan(maxLineSpan) }, key = "chart-${c.id}") {
                    // full bleed: the row pads itself
                    Box(Modifier.layout { m, cs ->
                        val p = pad.roundToPx()
                        val placed = m.measure(cs.copy(minWidth = cs.maxWidth + 2 * p, maxWidth = cs.maxWidth + 2 * p))
                        layout(cs.maxWidth, placed.height) { placed.place(-p, 0) }
                    }) { chartRow(c) }
                }
            }
        }
        item(span = { GridItemSpan(maxLineSpan) }) {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                TTextField(
                    text, { text = it; if (it.isBlank()) vm.search("") }, "Find a collection: Marvel, Harry Potter…",
                    keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(imeAction = androidx.compose.ui.text.input.ImeAction.Search),
                    keyboardActions = androidx.compose.foundation.text.KeyboardActions(onSearch = { vm.search(text) }),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Chip("Biggest first", !vm.byName) { vm.sortByName(false) }
                    Chip("A–Z", vm.byName) { vm.sortByName(true) }
                }
            }
        }
        when (val s = vm.state) {
            is Load.Loading -> item(span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.height(160.dp)) { Spinner() } }
            is Load.Err -> item(span = { GridItemSpan(maxLineSpan) }) { ErrorView(s.message, vm::refresh, Modifier.height(200.dp)) }
            is Load.Ok -> {
                items(s.value, key = { it.id }) { c -> ListCard(c.name, "${c.count} titles", c.art) { onOpen(c) } }
                if (s.value.isEmpty()) item(span = { GridItemSpan(maxLineSpan) }) {
                    Text(if (vm.query.isNotBlank()) "No collection called “${vm.query}”." else "No collections yet.", color = TColors.Muted)
                }
            }
        }
    }
}

@Composable
fun CollectionScreen(info: Load<CollectionSummary>, vm: PagedListVm<TitleCard>, onPlay: (shuffle: Boolean) -> Unit, onOpen: (TitleCard) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val state = rememberGridPaging(vm::loadMore, vm.items.size)
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (tv) runCatching { focus.requestFocus() } }
    LazyVerticalGrid(
        state = state, columns = GridCells.Adaptive(if (tv) 110.dp else 108.dp), modifier = Modifier.fillMaxSize().holdSides(),
        contentPadding = PaddingValues(start = pad, end = pad, top = 12.dp, bottom = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                val c = (info as? Load.Ok)?.value
                ScreenTitle(c?.name ?: "Collection")
                c?.description?.takeIf { it.isNotBlank() }?.let { Text(it, color = TColors.Muted2, fontSize = 14.sp) }
                Row(Modifier.focusGroup().padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TButton("Play all", { onPlay(false) }, Modifier.focusRequester(focus), primary = true)
                    TButton("Shuffle", { onPlay(true) })
                }
            }
        }
        items(vm.items, key = { it.id }) { c -> PosterCard(c, { onOpen(c) }, Modifier.fillMaxWidth()) }
        pagedFooter(vm.loading, vm.error, vm.items.isEmpty(), "This collection is empty.", vm::loadMore)
    }
}

// ---- playlists ----

@Composable
fun PlaylistsScreen(vm: LoadVm<List<PlaylistSummary>>, onOpen: (PlaylistSummary) -> Unit, onCreate: (String) -> Unit) {
    val pad = screenPad()
    var creating by remember { mutableStateOf(false) }
    if (creating) {
        var name by remember { mutableStateOf("") }
        TDialog("New playlist", { creating = false }) {
            TTextField(name, { name = it }, "Name")
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton("Create", { onCreate(name); creating = false }, primary = true, enabled = name.isNotBlank())
                TButton("Cancel", { creating = false })
            }
        }
    }
    LoadView(vm.state, vm::refresh) { list ->
        LazyVerticalGrid(
            columns = GridCells.Adaptive(if (LocalIsTv.current) 130.dp else 150.dp), modifier = Modifier.fillMaxSize().holdSides(),
            contentPadding = PaddingValues(start = pad, end = pad, top = 12.dp, bottom = 32.dp),
            horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    ScreenTitle("Playlists"); TButton("New playlist", { creating = true })
                }
            }
            items(list, key = { it.id }) { p -> ListCard(p.name, listOfNotNull("${p.count} items", Format.runtime(p.durationMs)).joinToString(" · "), p.art) { onOpen(p) } }
            if (list.isEmpty()) item(span = { GridItemSpan(maxLineSpan) }) { Text("No playlists yet. Create one, or add a title to a playlist from its page.", color = TColors.Muted) }
        }
    }
}

@Composable
fun PlaylistScreen(vm: LoadVm<PlaylistDetail>, onPlay: (shuffle: Boolean, startItemId: String?) -> Unit, onRemove: (String) -> Unit, onDelete: () -> Unit, onOpen: (TitleCard) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val focus = remember { FocusRequester() }
    LaunchedEffect(vm.state is Load.Ok) { if (tv) runCatching { focus.requestFocus() } }
    LoadView(vm.state, vm::refresh) { p ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    ScreenTitle(p.name)
                    Text(listOfNotNull("${p.count} items", Format.runtime(p.durationMs)).joinToString(" · "), color = TColors.Muted, fontSize = 14.sp)
                    Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        if (p.items.isNotEmpty()) {
                            TButton("Play all", { onPlay(false, null) }, Modifier.focusRequester(focus), primary = true)
                            TButton("Shuffle", { onPlay(true, null) })
                        }
                        TButton("Delete playlist", onDelete)
                    }
                }
            }
            if (p.items.isEmpty()) item { Text("Empty. Add titles from their page.", color = TColors.Muted) }
            items(p.items, key = { it.itemId }) { it2 ->
                val t = it2.title
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Row(
                        Modifier.weight(1f).tvClickable(12f, tv) { onPlay(false, it2.itemId) }.clip(RoundedCornerShape(12.dp)).background(TColors.Surface).padding(8.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
                    ) {
                        ArtBox(t.art, t.title, ArtKind.Thumb, Modifier.width(if (tv) 130.dp else 110.dp).aspectRatio(16f / 9f), corner = 8.dp, titleSize = 12)
                        Column(Modifier.weight(1f)) {
                            Text(if (t.isEpisode) (t.showTitle ?: t.title) else t.title, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(if (t.isEpisode) listOfNotNull(t.code, t.title).joinToString("  ") else t.meta, color = TColors.Muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                    Text("Remove", color = TColors.Muted, fontSize = 12.sp, modifier = Modifier.tvClickable(999f, tv) { onRemove(it2.itemId) }.clip(RoundedCornerShape(999.dp)).background(TColors.Fill).padding(horizontal = 10.dp, vertical = 8.dp))
                }
            }
        }
    }
}
