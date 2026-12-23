package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import coil3.compose.AsyncImage
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

class RequestsVm(private val app: AppContainer, initialQuery: String = "") : ViewModel() {
    var status by mutableStateOf<RequestsStatus?>(null); private set
    var query by mutableStateOf(initialQuery); private set
    var results by mutableStateOf<Load<List<RequestHit>>?>(null); private set
    var mine by mutableStateOf<Load<List<MediaRequest>>>(Load.Loading); private set
    /** Hits requested in this visit, as "movie-603". */
    var requested by mutableStateOf<Set<String>>(emptySet()); private set
    var pending by mutableStateOf<String?>(null); private set
    var error by mutableStateOf<String?>(null); private set
    /** What's being requested: `` (films and series), `music` or `books`. */
    var section by mutableStateOf(""); private set
    val music get() = section == "music"
    val books get() = section == "books"
    /** The music and books parts, made when first shown. */
    val musicVm by lazy { MusicRequestsVm(app) }
    val booksVm by lazy { BookRequestsVm(app) }
    private var job: Job? = null

    fun show(s: String) {
        section = s
        when (s) {
            "music" -> musicVm.onQuery(query, immediate = true)
            "books" -> booksVm.onQuery(query, immediate = true)
            else -> onQuery(query, immediate = true)
        }
    }

    init {
        viewModelScope.launch { status = runCatching { app.api.requestsStatus() }.getOrDefault(RequestsStatus()) }
        refreshMine()
        if (initialQuery.isNotBlank()) onQuery(initialQuery, immediate = true)
    }

    fun refreshMine() { viewModelScope.launch { mine = loading { app.api.myRequests() } } }

    fun onQuery(q: String, immediate: Boolean = false) {
        query = q
        if (music) { musicVm.onQuery(q, immediate); return }
        if (books) { booksVm.onQuery(q, immediate); return }
        job?.cancel()
        if (q.trim().length < 2) { results = null; return }
        job = viewModelScope.launch {
            if (!immediate) delay(300)
            results = Load.Loading
            results = loading { app.api.requestSearch(q.trim()) }
        }
    }

    fun request(h: RequestHit) {
        val key = key(h)
        if (pending != null) return
        pending = key; error = null
        viewModelScope.launch {
            try {
                app.api.createRequest(h.mediaType, h.tmdbId)
                requested = requested + key
                refreshMine()
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Throwable) { error = friendly(e) }
            pending = null
        }
    }

    fun cancel(r: MediaRequest) { viewModelScope.launch { runCatching { app.api.cancelRequest(r.id) }; refreshMine() } }

    fun key(h: RequestHit) = "${h.mediaType}-${h.tmdbId}"
}

@Composable
fun RequestsScreen(vm: RequestsVm, onOpenTitle: (String) -> Unit, onOpenTmdb: (String, Long) -> Unit = { _, _ -> }) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val status = vm.status
    if (status != null && !RequestLogic.visible(status)) {
        Text("Requests aren't set up on this server. An admin can connect Seerr under Admin > Requests.", color = TColors.Muted, modifier = Modifier.padding(pad))
        return
    }
    // While something is downloading, look again so its bar moves.
    val moving = when {
        vm.music -> ((vm.musicVm.mine as? Load.Ok)?.value?.requests ?: emptyList()).any { RequestProgressLogic.isMoving(it.progress) }
        vm.books -> ((vm.booksVm.mine as? Load.Ok)?.value?.requests ?: emptyList()).any { RequestProgressLogic.isMoving(it.progress) }
        else -> ((vm.mine as? Load.Ok)?.value ?: emptyList()).any { RequestProgressLogic.isMoving(it.progress) }
    }
    LaunchedEffect(moving, vm.section) {
        while (moving) {
            delay(10_000)
            when { vm.music -> vm.musicVm.refresh(); vm.books -> vm.booksVm.refresh(); else -> vm.refreshMine() }
        }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item { Text("Requests", fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 30.sp else 28.sp) }
        if (status?.music == true || status?.books == true) item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Chip("Films & series", vm.section == "") { vm.show("") }
                if (status.music) Chip("Music", vm.music) { vm.show("music") }
                if (status.books) Chip("Books", vm.books) { vm.show("books") }
            }
        }
        item {
            TTextField(
                vm.query, vm::onQuery, if (vm.music) "Find an artist or album to request" else if (vm.books) "Find a book to request" else "Find a film or series to request", Modifier.widthIn(max = 640.dp),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { vm.onQuery(vm.query, immediate = true) }),
            )
        }
        if (vm.music) {
            musicRequestItems(vm.musicVm)
            return@LazyColumn
        }
        if (vm.books) {
            bookRequestItems(vm.booksVm)
            return@LazyColumn
        }
        if (status != null && !status.canRequest) item { Text("This profile can browse but can't request.", color = TColors.Muted, fontSize = 13.sp) }
        vm.error?.let { e -> item { Text(e, color = Color(0xFFFF8A80), fontSize = 13.sp) } }
        when (val r = vm.results) {
            null -> {}
            is Load.Loading -> item { Text("Searching…", color = TColors.Muted, fontSize = 13.sp) }
            is Load.Err -> item { Text(r.message, color = Color(0xFFFF8A80), fontSize = 13.sp) }
            is Load.Ok -> if (r.value.isEmpty()) item { Text("No matches.", color = TColors.Muted) } else
                items(r.value, key = { vm.key(it) }) { h -> HitRow(vm, h, status?.canRequest == true, onOpenTitle, onOpenTmdb) }
        }
        item { Spacer(Modifier.height(6.dp)); Text("Your requests", style = androidx.compose.material3.MaterialTheme.typography.titleMedium) }
        when (val m = vm.mine) {
            is Load.Loading -> item { Text("Loading…", color = TColors.Muted, fontSize = 13.sp) }
            is Load.Err -> item { Text(m.message, color = Color(0xFFFF8A80), fontSize = 13.sp) }
            is Load.Ok -> if (m.value.isEmpty()) item { Text("Nothing requested yet.", color = TColors.Muted) } else
                items(m.value, key = { it.id }) { r -> MineRow(vm, r, onOpenTitle, onOpenTmdb) }
        }
    }
}

@Composable
private fun Poster(url: String?, w: androidx.compose.ui.unit.Dp) {
    Box(Modifier.width(w).aspectRatio(2f / 3f).clip(RoundedCornerShape(8.dp)).background(TColors.Surface2)) {
        if (!url.isNullOrBlank()) AsyncImage(model = url, contentDescription = null, modifier = Modifier.fillMaxSize())
    }
}

@Composable
private fun HitRow(vm: RequestsVm, h: RequestHit, canRequest: Boolean, onOpenTitle: (String) -> Unit, onOpenTmdb: (String, Long) -> Unit) {
    val done = h.status != "none" || h.key in vm.requested
    Row(Modifier.fillMaxWidth().widthIn(max = 720.dp).tvClickable(14f, LocalIsTv.current) { h.titleId?.let(onOpenTitle) ?: onOpenTmdb(h.mediaType, h.tmdbId) }.clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Poster(h.poster, 64.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(h.title, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(RequestLogic.meta(h.year, h.mediaType), color = TColors.Muted2, fontSize = 13.sp)
            h.overview?.takeIf { it.isNotBlank() }?.let { Text(it, color = TColors.Muted, fontSize = 12.sp, maxLines = 3, overflow = TextOverflow.Ellipsis) }
            when {
                h.titleId != null -> TButton("Watch now", { onOpenTitle(h.titleId) }, primary = true)
                done -> Text(if (h.key in vm.requested) "Requested" else RequestLogic.statusLabel(h.status), color = LocalAccent.current, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                canRequest -> TButton(if (vm.pending == vm.key(h)) "Requesting…" else RequestLogic.requestLabel(h), { vm.request(h) }, primary = true, enabled = vm.pending == null)
            }
        }
    }
}

private val RequestHit.key get() = "$mediaType-$tmdbId"

@Composable
private fun MineRow(vm: RequestsVm, r: MediaRequest, onOpenTitle: (String) -> Unit, onOpenTmdb: (String, Long) -> Unit) {
    Row(Modifier.fillMaxWidth().widthIn(max = 720.dp).tvClickable(14f, LocalIsTv.current) { r.titleId?.let(onOpenTitle) ?: onOpenTmdb(r.mediaType, r.tmdbId) }.clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Poster(r.poster, 40.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(r.title, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(RequestLogic.meta(r.year, r.mediaType), color = TColors.Muted2, fontSize = 12.sp)
            Text(RequestLogic.statusLabel(r.status), color = LocalAccent.current, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            RequestProgressView(r.progress)
        }
        if (r.titleId != null) TButton("Watch", { onOpenTitle(r.titleId) }) else TButton("Remove", { vm.cancel(r) })
    }
}
