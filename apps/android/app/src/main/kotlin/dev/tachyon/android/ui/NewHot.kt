package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.Chart
import dev.tachyon.android.data.ChartItem
import dev.tachyon.android.data.ChartRequestState
import dev.tachyon.android.data.RequestLogic
import dev.tachyon.android.data.WantedItem
import dev.tachyon.android.data.ChartsResponse
import dev.tachyon.android.data.MediaRequest
import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.loading
import kotlinx.coroutines.launch
import androidx.lifecycle.viewModelScope
import androidx.compose.ui.draw.drawBehind

// New & Hot and My Stuff (docs/design.md).

/** A request's state as a dot colour and a few words. */
fun requestState(status: String): Pair<Color, String> = when (status) {
    "available" -> TColors.Ready to "Ready to watch"
    "pending" -> TColors.Wait to RequestLogic.statusLabel(status)
    "declined", "failed" -> TColors.Ink3 to RequestLogic.statusLabel(status)
    "sent", "searching" -> Color(0xFFA8B8FF) to RequestLogic.statusLabel(status)
    else -> Color(0xFFA8B8FF) to "Approved"
}

@Composable
fun StatusDot(color: Color, label: String) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.size(6.dp).clip(CircleShape).background(color))
        Text(label, color = TColors.Ink2, fontSize = 12.5.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** Plain-word tabs: the chosen one white with a short bar under it. */
@Composable
fun <T> TextTabs(options: List<Pair<T, String>>, selected: T, onSelect: (T) -> Unit, modifier: Modifier = Modifier) {
    val tv = LocalIsTv.current
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(if (tv) 28.dp else if (options.size > 3) 17.dp else 22.dp), verticalAlignment = Alignment.CenterVertically) {
        options.forEach { (value, label) ->
            val on = value == selected
            Text(
                label, color = if (on) TColors.Text else TColors.Ink3, fontSize = if (tv) 18.sp else 15.sp, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Medium,
                modifier = Modifier.tvClickable(8f, tv) { onSelect(value) }.padding(vertical = 8.dp).drawBehind {
                    if (on) drawRoundRect(TColors.Text, topLeft = androidx.compose.ui.geometry.Offset(0f, size.height + 2.dp.toPx()), size = androidx.compose.ui.geometry.Size(size.width, 2.dp.toPx()), cornerRadius = androidx.compose.ui.geometry.CornerRadius(1.dp.toPx()))
                },
            )
        }
    }
}

class NewHotVm(private val app: AppContainer) : androidx.lifecycle.ViewModel() {
    var page by mutableStateOf<Load<ChartsResponse>>(Load.Loading); private set
    var requests by mutableStateOf<Load<List<MediaRequest>>>(Load.Loading); private set
    var region by mutableStateOf<String?>(null); private set
    /** For you (7 days) or Coming soon (60 days), for [chip]. */
    var forYou by mutableStateOf<Load<dev.tachyon.android.data.NewHotForYou>>(Load.Loading); private set
    var chip by mutableStateOf("all"); private set
    var days by mutableStateOf(7); private set
    init { refresh() }
    fun refresh() {
        val r = region
        viewModelScope.launch { page = loading { app.api.chartsPage(r) } }
        viewModelScope.launch { requests = loading { app.api.myRequests() } }
        loadForYou()
    }
    private fun loadForYou() {
        val (c, r, d) = Triple(chip, region, days)
        viewModelScope.launch { forYou = loading { app.api.newHot(c, r, d) } }
    }
    fun pickRegion(code: String) { region = code; refresh() }
    fun pickChip(c: String) { if (c != chip) { chip = c; loadForYou() } }
    fun pickDays(d: Int) { if (d != days) { days = d; loadForYou() } }

    /** Remind me (My List) or Request, from Coming this week. */
    suspend fun act(item: dev.tachyon.android.data.ComingItem): Boolean = runCatching {
        when {
            item.action == "remind" && item.titleId != null -> app.api.setWatchlist(item.titleId, true)
            item.action == "request" && item.tmdbId != null -> { app.api.createRequest(item.mediaType, item.tmdbId); Unit }
            else -> error("nothing to do")
        }
    }.isSuccess
}

@Composable
fun NewHotScreen(app: AppContainer, vm: NewHotVm, actions: ChartActions, onOpenTitle: (String) -> Unit, onPlay: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    // 2 For you, 0 Top 10, 3 Coming soon, 1 Requested
    var tab by rememberSaveable { mutableStateOf(2) }
    var allTop by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(tab) { if (tab == 2) vm.pickDays(7) else if (tab == 3) vm.pickDays(60) }
    val forYouActions = ForYouActions(onOpenTitle, actions.openTmdb, vm::act)
    var service by rememberSaveable { mutableStateOf<String?>(null) }
    var films by rememberSaveable { mutableStateOf(false) }
    // Home's Top 10 row opens this tab on its own service and kind
    LaunchedEffect(Unit) { app.newHotTop?.let { (s, f) -> app.newHotTop = null; tab = 0; service = s; films = f } }
    var regionMenu by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val requestsOn = (vm.requests as? Load.Ok)?.value != null
    val data = (vm.page as? Load.Ok)?.value
    val charts = data?.charts.orEmpty().filter { it.items.isNotEmpty() }
    val services = charts.map { (it.service ?: it.id) to serviceName(it) }.distinctBy { it.first }
    val current = service ?: services.firstOrNull()?.first
    val ofService = charts.filter { (it.service ?: it.id) == current }
    val chart = ofService.firstOrNull { it.id.endsWith(if (films) "-films" else "-shows") } ?: ofService.firstOrNull()
    LazyColumn(Modifier.fillMaxSize().focusGroup(), contentPadding = PaddingValues(top = if (tv) 8.dp else 4.dp, bottom = if (tv) 32.dp else 120.dp), verticalArrangement = Arrangement.spacedBy(if (tv) 18.dp else 16.dp)) {
        item {
            Column(Modifier.padding(horizontal = pad), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                // the country sits on the title line (the design): it sets the Top 10 in every tab
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text("New & Hot", style = androidx.compose.material3.MaterialTheme.typography.displayLarge, modifier = Modifier.weight(1f))
                    if (data != null && data.regions.size > 1) {
                        Box {
                            Row(Modifier.tvClickable(8f, tv) { regionMenu = true }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text(data.regions.firstOrNull { it.code == data.region }?.name ?: "Country", color = TColors.Ink2, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                                Icon(TIcons.Down, contentDescription = null, tint = TColors.Ink2, modifier = Modifier.size(14.dp))
                            }
                            androidx.compose.material3.DropdownMenu(regionMenu, { regionMenu = false }) {
                                data.regions.forEach { r ->
                                    androidx.compose.material3.DropdownMenuItem(text = { Text(r.name) }, onClick = { regionMenu = false; vm.pickRegion(r.code) })
                                }
                            }
                        }
                    }
                }
                TextTabs(listOf(2 to "For you", 0 to "Top 10", 3 to "Coming soon") + if (requestsOn) listOf(1 to "Requested") else emptyList(), tab, { tab = it })
                if (tab == 0) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Spacer(Modifier.weight(1f))
                        if (ofService.size > 1) TextTabs(listOf(false to "Shows", true to "Films"), films, { films = it })
                    }
                }
            }
        }
        if (tab == 2 || tab == 3) {
            when (val f = vm.forYou) {
                is Load.Ok -> {
                    item(key = "chips") { NewHotChipBar(f.value, vm.chip, vm::pickChip) }
                    if (tab == 2) forYou(f.value, allTop, { allTop = !allTop }, forYouActions, pad, tv)
                    else comingList(
                        f.value.coming, "Coming soon", "The next two months: new seasons of shows you watch, what you asked for, and films like the ones you finish",
                        "Nothing dated in the next two months yet.", forYouActions, pad, tv,
                    )
                }
                is Load.Err -> item { ErrorView(f.message, vm::refresh) }
                Load.Loading -> item { Box(Modifier.height(200.dp)) { Spinner() } }
            }
        } else if (tab == 0) {
            item {
                LazyRow(contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.holdSides()) {
                    items(services, key = { it.first }) { (key, label) ->
                        val on = key == current
                        Text(
                            label, color = if (on) TColors.Ground else TColors.Ink2, fontSize = 13.sp, fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.tvClickable(999f, tv) { service = key }.background(if (on) TColors.Text else TColors.Fill, CircleShape).padding(horizontal = 13.dp, vertical = 7.dp),
                        )
                    }
                }
            }
            when {
                chart == null && vm.page is Load.Loading -> item { Box(Modifier.height(200.dp)) { Spinner() } }
                chart == null -> item { Text("No charts yet. An admin can turn them on in Admin › Top 10 charts.", color = TColors.Ink2, modifier = Modifier.padding(horizontal = pad)) }
                tv -> {
                    item { ChartRow(chart, actions) }
                    if (chart.related.isNotEmpty()) item { RelatedRow("Because ${chart.items.first().title} is #1: like it, and already here", chart.related, onOpenTitle) }
                }
                else -> {
                    itemsIndexed(chart.items, key = { _, it -> "${it.rank}-${it.mediaType}-${it.tmdbId}" }) { i, it ->
                        Column(Modifier.padding(horizontal = pad)) {
                            if (i > 0) Box(Modifier.fillMaxWidth().height(0.5.dp).background(TColors.Line))
                            ChartListRow(it, onOpen = { actions.openTmdb(it.mediaType, it.tmdbId) }, onOpenTitle = onOpenTitle, onPlay = onPlay, onTrailer = {
                                scope.launch { runCatching { app.api.chartTrailer(it) }.onSuccess(actions.playTrailer) }
                            }, onNotify = {
                                scope.launch { runCatching { app.api.setWanted(it, true) }.onSuccess { vm.refresh() } }
                            })
                        }
                    }
                    if (chart.related.isNotEmpty()) item { RelatedRow("Because ${chart.items.first().title} is #1: like it, and already here", chart.related, onOpenTitle) }
                }
            }
        } else {
            when (val r = vm.requests) {
                is Load.Ok -> if (r.value.isEmpty()) item {
                    Text("Nothing requested yet. Find something in the Top 10 and press Request: Tachyon tells you when it's ready.", color = TColors.Ink2, modifier = Modifier.padding(horizontal = pad))
                } else itemsIndexed(r.value, key = { _, it -> it.id }) { i, req ->
                    Column(Modifier.padding(horizontal = pad)) {
                        if (i > 0) Box(Modifier.fillMaxWidth().height(0.5.dp).background(TColors.Line))
                        RequestLine(req, onPlay, onOpenTitle) { actions.openTmdb(it.mediaType, it.tmdbId) }
                    }
                }
                is Load.Err -> item { Text(r.message, color = TColors.Ink2, modifier = Modifier.padding(horizontal = pad)) }
                else -> item { Box(Modifier.height(160.dp)) { Spinner() } }
            }
        }
    }
}

private fun serviceName(c: Chart): String =
    if (c.service == null) c.name
    else c.name.removePrefix("Top 10 shows on ").removePrefix("Top 10 films on ").removePrefix("Popular shows on ").removePrefix("Popular films on ").removePrefix("Popular on ").substringBefore(" in ")

@Composable
private fun ChartListRow(it: ChartItem, onOpen: () -> Unit, onOpenTitle: (String) -> Unit, onPlay: (String) -> Unit, onTrailer: () -> Unit, onNotify: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(verticalAlignment = Alignment.Bottom, modifier = Modifier.height(87.dp)) {
            // Every poster starts at the same place: the numerals share one column (10 drawn smaller to fit).
            Box(Modifier.width(64.dp).height(87.dp), contentAlignment = Alignment.BottomEnd) {
                RankNumeral(it.rank, if (it.rank >= 10) 52.dp else 87.dp, Modifier.wrapContentWidth(unbounded = true))
            }
            Box(Modifier.offset(x = (-12).dp).width(58.dp).height(87.dp).clip(RoundedCornerShape(6.dp)).background(TColors.Fill1).rememberFocus("chart/${it.rank}-${it.mediaType}-${it.tmdbId}").tvClickable(6f, false) { it.titleId?.let(onOpenTitle) ?: onOpen() }) {
                it.poster?.let { p -> AsyncImage(model = p, contentDescription = it.title, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize()) }
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(it.title, color = TColors.Text, fontSize = 15.5.sp, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(listOfNotNull(it.season ?: if (it.mediaType == "tv") "Series" else "Film", it.year?.toString(),
                "On your list".takeIf { _ -> it.titleId == null && it.requested == null && it.wanted }).joinToString(" · "), color = TColors.Ink2, fontSize = 12.5.sp)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.padding(top = 2.dp)) {
                val id = it.titleId
                if (id != null) {
                    SmallPill("Play", TIcons.Play) { onPlay(id) }
                    StatusDot(TColors.Ready, "In your library")
                } else {
                    val st = ChartRequestState.of(it)
                    when {
                        st.requested == ChartRequestState.Requested.MINE -> StatusDot(TColors.Ready, "Requested")
                        st.requested == ChartRequestState.Requested.OTHERS && st.onList -> StatusDot(TColors.Ready, "Requested · Notifying you")
                        st.requested == ChartRequestState.Requested.OTHERS -> SmallPill("Notify me", TIcons.Bell, onNotify)
                        else -> SmallPill("Request", TIcons.Plus, onOpen)
                    }
                    Row(Modifier.tvClickable(8f, false, onTrailer).padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                        Icon(TIcons.Play, contentDescription = null, tint = TColors.Ink2, modifier = Modifier.size(12.dp))
                        Text("Trailer", color = TColors.Ink2, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold)
                    }
                }
            }
        }
    }
}

@Composable
fun SmallPill(label: String, icon: androidx.compose.ui.graphics.vector.ImageVector? = null, onClick: () -> Unit) {
    Row(
        Modifier.tvClickable(999f, LocalIsTv.current, onClick).background(TColors.Text, CircleShape).padding(horizontal = 13.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        if (icon != null) Icon(icon, contentDescription = null, tint = TColors.Ground, modifier = Modifier.size(13.dp))
        Text(label, color = TColors.Ground, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun RelatedRow(title: String, items: List<ChartItem>, onOpenTitle: (String) -> Unit) {
    val tv = LocalIsTv.current
    val w = if (tv) 220.dp else 200.dp
    Section(title) {
        LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = if (tv) 48.dp else 20.dp, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            items(items.filter { it.titleId != null }, key = { "${it.rank}-${it.mediaType}-${it.tmdbId}" }) { it ->
                Column(Modifier.width(w), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f).rememberFocus("related/${it.rank}-${it.mediaType}-${it.tmdbId}").tvClickable(10f, tv) { onOpenTitle(it.titleId!!) }.clip(RoundedCornerShape(10.dp)).background(TColors.Fill1)) {
                        (it.backdrop ?: it.poster)?.let { p -> AsyncImage(model = p, contentDescription = it.title, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize()) }
                    }
                    Text(it.title, color = TColors.Text, fontSize = 13.5.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

@Composable
fun RequestLine(r: MediaRequest, onPlay: (String) -> Unit, onOpenTitle: (String) -> Unit = {}, onDetails: (ChartItem) -> Unit = {}) {
    val (dot, label) = requestState(r.status)
    Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        // the poster and name open the title (here) or its details (not yet)
        Row(
            Modifier.weight(1f).tvClickable(8f, LocalIsTv.current) {
                r.titleId?.let(onOpenTitle) ?: onDetails(ChartItem(rank = 0, mediaType = r.mediaType, tmdbId = r.tmdbId, title = r.title, year = r.year, poster = r.poster, requested = "mine"))
            },
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(Modifier.width(36.dp).height(54.dp).clip(RoundedCornerShape(6.dp)).background(TColors.Fill1)) {
                r.poster?.let { AsyncImage(model = it, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize()) }
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(r.title, color = TColors.Text, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                StatusDot(dot, label)
                RequestProgressView(r.progress)
            }
        }
        val id = r.titleId
        if (r.status == "available" && id != null) SmallPill("Play", TIcons.Play) { onPlay(id) }
    }
}

class MyStuffVm(val app: AppContainer) : androidx.lifecycle.ViewModel() {
    var list by mutableStateOf<List<TitleCard>>(emptyList()); private set
    var loved by mutableStateOf<List<TitleCard>?>(null); private set
    /** Put on My List before the library had it. */
    var waiting by mutableStateOf<List<WantedItem>>(emptyList()); private set
    fun refreshWaiting() { viewModelScope.launch { waiting = runCatching { app.api.wanted() }.getOrDefault(emptyList()) } }
    var requests by mutableStateOf<List<MediaRequest>>(emptyList()); private set
    init {
        viewModelScope.launch { list = runCatching { app.api.watchlist(null).items }.getOrDefault(emptyList()) }
        viewModelScope.launch { loved = runCatching { app.api.favorites().items }.getOrDefault(emptyList()) }
        refreshWaiting()
        viewModelScope.launch { requests = runCatching { app.api.myRequests() }.getOrDefault(emptyList()) }
    }
}

/** What's yours: My List, Downloads & Requests, then everything else to browse. */
@Composable
fun MyStuffScreen(
    vm: MyStuffVm, f: Features, name: String, profile: dev.tachyon.android.data.Profile? = null, onGo: (String) -> Unit, onOpenTitle: (String) -> Unit, onPlay: (String) -> Unit,
    routes: MyStuffRoutes,
    /** Opens the full page for a title the library doesn't have: media type and TMDB id. */
    onOpenTmdb: (String, Long) -> Unit,
) {
    val pad = 20.dp
    var joining by remember { mutableStateOf(false) }
    if (joining) JoinPartyDialog(vm.app, onJoin = { id -> joining = false; onPlay(id) }, onJoinLive = { ch -> joining = false; onGo("liveplay/$ch") }) { joining = false }
    val tiles = buildList {
        add("Collections" to routes.collections)
        val shows = f.video.firstOrNull { it.kind == "shows" }
        val movies = f.video.firstOrNull { it.kind == "movies" }
        f.video.filter { it != shows && it != movies }.forEach { add(it.name to routes.library(it.id)) }
        f.music.forEach { add(it.name to routes.music(it.id)) }
        f.books.forEach { add(it.name to routes.books(it.id)) }
        f.photos.forEach { add(it.name to routes.photos(it.id)) }
        f.courses.forEach { add(it.name to routes.courses(it.id)) }
        if (f.youtubeEnabled) add("YouTube" to routes.youtube)
        add("Playlists" to routes.playlists)
        if (f.liveEnabled) add("Recordings" to routes.recordings)
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 8.dp, bottom = 120.dp), verticalArrangement = Arrangement.spacedBy(22.dp)) {
        item {
            Row(Modifier.padding(horizontal = pad), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Avatar(name, 46.dp, color = profile?.color?.let { dev.tachyon.android.util.Format.parseColor(it, TColors.Surface2) }, icon = profile?.icon)
                Column(Modifier.weight(1f)) {
                    Text(name, color = TColors.Text, fontSize = 22.sp, fontWeight = FontWeight.SemiBold)
                    Row(Modifier.tvClickable(8f, false) { onGo(routes.profiles) }.padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                        Text("Switch profile", color = TColors.Ink2, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                        Icon(TIcons.Down, contentDescription = null, tint = TColors.Ink2, modifier = Modifier.size(12.dp))
                    }
                }
                Box(Modifier.size(44.dp).tvClickable(999f, false) { onGo(routes.settings) }, contentAlignment = Alignment.Center) {
                    Icon(TIcons.Settings, contentDescription = "Settings", tint = TColors.Ink2, modifier = Modifier.size(22.dp))
                }
            }
        }
        item {
            Row(Modifier.padding(horizontal = pad)) { TButton("Join a watch party", { joining = true }) }
        }
        item {
            Section("My List", onTitle = { onGo(routes.watchlist) }) {
                if (vm.list.isEmpty()) {
                    Text("Nothing saved yet. Press + on anything to keep it here.", color = TColors.Ink2, fontSize = 14.sp, modifier = Modifier.padding(horizontal = pad))
                } else {
                    LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(vm.list.take(20), key = { it.id }) { t -> PosterCard(t, { onOpenTitle(t.id) }) }
                    }
                }
            }
        }
        if (vm.waiting.isNotEmpty()) item {
            Section("Coming to My List") {
                LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(vm.waiting, key = { "${it.mediaType}-${it.tmdbId}" }) { w ->
                        Box(Modifier.width(120.dp).aspectRatio(2f / 3f).clip(RoundedCornerShape(8.dp)).background(TColors.Fill1).tvClickable(8f, LocalIsTv.current) { onOpenTmdb(w.mediaType, w.tmdbId) }) {
                            w.poster?.let { p -> AsyncImage(model = p, contentDescription = "${w.title}, not here yet", contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize()) }
                            Text("Not here yet", color = TColors.Text, fontSize = 10.sp, fontWeight = FontWeight.SemiBold,
                                modifier = Modifier.align(Alignment.BottomStart).padding(6.dp).background(TColors.Ground.copy(alpha = 0.78f), CircleShape).padding(horizontal = 7.dp, vertical = 3.dp))
                        }
                    }
                }
            }
        }
        item {
            Section("Loved") {
                val l = vm.loved
                if (l != null && l.isEmpty()) {
                    Text("Press the heart on anything you love: it lands here, and your recommendations learn from it.", color = TColors.Ink2, fontSize = 14.sp, modifier = Modifier.padding(horizontal = pad))
                } else if (l != null) {
                    LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(l.take(40), key = { it.id }) { t -> PosterCard(t, { onOpenTitle(t.id) }) }
                    }
                }
            }
        }
        item {
            Section(if (f.requestsEnabled) "Downloads & Requests" else "Downloads", onTitle = { onGo(routes.downloads) }) {
                Column(Modifier.padding(horizontal = pad)) {
                    Row(Modifier.fillMaxWidth().tvClickable(8f, false) { onGo(routes.downloads) }.padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Box(Modifier.width(64.dp).height(36.dp).clip(RoundedCornerShape(6.dp)).background(TColors.Fill1), contentAlignment = Alignment.Center) {
                            Icon(TIcons.Download, contentDescription = null, tint = TColors.Ink2, modifier = Modifier.size(18.dp))
                        }
                        Column(Modifier.weight(1f)) {
                            Text("Downloads", color = TColors.Text, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                            Text("Saved on this device for watching offline", color = TColors.Ink2, fontSize = 12.5.sp)
                        }
                        Icon(TIcons.Chevron, contentDescription = null, tint = TColors.Ink3, modifier = Modifier.size(16.dp))
                    }
                    if (f.requestsEnabled) vm.requests.take(5).forEach { r ->
                        Box(Modifier.fillMaxWidth().height(0.5.dp).background(TColors.Line))
                        RequestLine(r, onPlay, onOpenTitle) { onOpenTmdb(it.mediaType, it.tmdbId) }
                    }
                }
            }
        }
        item {
            Section("Browse") {
                Column(Modifier.padding(horizontal = pad), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    tiles.chunked(3).forEach { row ->
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            row.forEach { (label, route) ->
                                Column(
                                    Modifier.weight(1f).height(64.dp).clip(RoundedCornerShape(14.dp)).background(TColors.Fill1).tvClickable(14f, false) { onGo(route) }.padding(horizontal = 12.dp, vertical = 10.dp),
                                    verticalArrangement = Arrangement.Bottom,
                                ) { Text(label, color = TColors.Text, fontSize = 13.5.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                            }
                            repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
                        }
                    }
                }
            }
        }
    }
}

/** Where My Stuff's links go (Root owns the route names). */
data class MyStuffRoutes(
    val collections: String, val playlists: String, val youtube: String, val recordings: String, val watchlist: String,
    val downloads: String, val settings: String, val profiles: String,
    val library: (String) -> String, val music: (String) -> String, val books: (String) -> String, val photos: (String) -> String, val courses: (String) -> String,
)

/** Type the code a friend sent or read out, see whose party it is, Join (opens the player). */
@Composable
internal fun JoinPartyDialog(app: dev.tachyon.android.AppContainer, onJoin: (String) -> Unit, initialCode: String = "", onJoinLive: (String) -> Unit = {}, onDismiss: () -> Unit) {
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    var code by remember { mutableStateOf(initialCode) }
    var found by remember { mutableStateOf<dev.tachyon.android.data.Party?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun find() {
        if (busy || code.length != 6) return
        scope.launch {
            busy = true; error = null
            runCatching { app.api.party(code) }
                .onSuccess { found = it }
                .onFailure { error = "No watch party with that code. Check it with whoever sent it, or it may have ended." }
            busy = false
        }
    }
    // Opened from a link: look the party up straight away.
    LaunchedEffect(Unit) { if (initialCode.isNotEmpty()) find() }
    TDialog("Join a watch party", onDismiss) {
        val p = found
        if (p == null) {
            TTextField(code, { code = dev.tachyon.android.data.PartySync.normalise(it).take(6) }, "Party code")
            error?.let { Text(it, color = TColors.Text, fontSize = 14.sp) }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TButton(if (busy) "Looking…" else "Find party", { find() }, primary = true)
                TButton("Cancel", onDismiss)
            }
        } else {
            val host = p.members.firstOrNull { it.host }?.name
            Text((if (host != null) "$host's watch party" else "Watch party") + " · ${p.members.size} watching", color = TColors.Ink2, fontSize = 14.sp)
            Text(if (p.showTitle != null) "${p.showTitle}: ${p.title}" else p.title, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 20.sp)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TButton("Join", {
                    val ch = p.channelId
                    if (p.kind == "live" && ch != null) {
                        ActiveParty.set(p.code, "", null, live = true)
                        onJoinLive(ch)
                    } else {
                        ActiveParty.set(p.code, p.titleId, null)
                        onJoin(p.titleId)
                    }
                }, primary = true)
                TButton("Cancel", onDismiss)
            }
        }
    }
}
