package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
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

/** Books on the Requests screen: Open Library search, audiobook or e-book requests, your requests. */
class BookRequestsVm(private val app: AppContainer) : ViewModel() {
    /** `audiobook` or `ebook`. */
    var kind by mutableStateOf("audiobook"); private set
    var results by mutableStateOf<Load<BookSearch>?>(null); private set
    var mine by mutableStateOf<Load<BookRequests>>(Load.Loading); private set
    var waiting by mutableStateOf<List<BookRequest>>(emptyList()); private set
    var asked by mutableStateOf<Map<String, String>>(emptyMap()); private set
    var pending by mutableStateOf<String?>(null); private set
    var error by mutableStateOf<String?>(null); private set
    private var query = ""
    private var job: Job? = null

    init { refresh() }

    fun refresh() {
        viewModelScope.launch {
            mine = loading { app.api.bookRequests() }
            val m = (mine as? Load.Ok)?.value
            waiting = if (m?.canManage == true) runCatching { app.api.bookRequests(all = true).requests.filter { it.status == "pending" } }.getOrDefault(emptyList()) else emptyList()
        }
    }

    fun chooseKind(k: String) { kind = k; onQuery(query, immediate = true) }

    fun onQuery(q: String, immediate: Boolean = false) {
        query = q
        job?.cancel()
        if (q.trim().length < 2) { results = null; return }
        job = viewModelScope.launch {
            if (!immediate) delay(350)
            results = Load.Loading
            results = loading { app.api.bookSearch(q.trim(), kind) }
        }
    }

    fun request(b: BookHit) {
        val key = "$kind-${b.work}"
        if (pending != null) return
        pending = key; error = null
        viewModelScope.launch {
            try {
                asked = asked + (key to app.api.requestBook(kind, b.work).status)
                refresh()
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Throwable) { error = friendly(e) }
            pending = null
        }
    }

    fun act(r: BookRequest, action: String) {
        viewModelScope.launch { runCatching { app.api.bookRequestAction(r.id, action) }.onFailure { error = friendly(it) }; refresh() }
    }
}

@Composable
private fun BookCover(url: String?, w: androidx.compose.ui.unit.Dp) {
    Box(Modifier.width(w).aspectRatio(2f / 3f).clip(RoundedCornerShape(8.dp)).background(TColors.Surface2)) {
        if (!url.isNullOrBlank()) AsyncImage(model = url, contentDescription = null, modifier = Modifier.fillMaxSize())
    }
}

@Composable
private fun BookRow(vm: BookRequestsVm, b: BookHit) {
    val asked = vm.asked["${vm.kind}-${b.work}"] ?: b.requested
    Row(Modifier.fillMaxWidth().widthIn(max = 720.dp).clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        BookCover(b.cover, 64.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(b.title, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(BookLogic.meta(b.author, b.year), color = TColors.Muted2, fontSize = 13.sp)
            when {
                b.inLibrary -> Text("In your library", color = LocalAccent.current, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                asked != null -> Text(MusicLogic.statusLabel(asked), color = LocalAccent.current, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                else -> TButton(if (vm.pending == "${vm.kind}-${b.work}") "Requesting…" else "Request ${BookLogic.kindLabel(vm.kind).lowercase()}", { vm.request(b) }, primary = true, enabled = vm.pending == null)
            }
        }
    }
}

@Composable
private fun BookRequestRow(vm: BookRequestsVm, r: BookRequest, manage: Boolean) {
    Row(Modifier.fillMaxWidth().widthIn(max = 720.dp).clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        BookCover(r.cover, 40.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(r.title, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(listOfNotNull(BookLogic.kindLabel(r.kind), r.author, r.year?.toString(), if (manage) r.userName else null).joinToString(" · "), color = TColors.Muted2, fontSize = 12.sp)
            Text(MusicLogic.statusLabel(r.status), color = LocalAccent.current, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            RequestProgressView(r.progress)
            r.detail?.takeIf { (r.progress?.percent ?: 0.0) == 0.0 }?.let { Text(it, color = TColors.Muted, fontSize = 11.sp, maxLines = 2, overflow = TextOverflow.Ellipsis) }
        }
        if (manage && r.status == "pending") {
            TButton("Approve", { vm.act(r, "approve") }, primary = true)
            TButton("Decline", { vm.act(r, "decline") })
        }
        if (r.status != "available") TButton("Remove", { vm.act(r, "remove") })
    }
}

/** The books part of the Requests screen, as list items. */
fun LazyListScope.bookRequestItems(vm: BookRequestsVm, resultsOnly: Boolean = false) {
    if (!resultsOnly) item {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Chip("Audiobooks", vm.kind == "audiobook") { vm.chooseKind("audiobook") }
            Chip("E-books", vm.kind == "ebook") { vm.chooseKind("ebook") }
        }
    }
    vm.error?.let { e -> item { Text(e, color = Color(0xFFFF8A80), fontSize = 13.sp) } }
    when (val r = vm.results) {
        null -> {}
        is Load.Loading -> item { Text(if (resultsOnly) "Looking for books to request…" else "Searching…", color = TColors.Muted, fontSize = 13.sp) }
        is Load.Err -> item { Text(r.message, color = Color(0xFFFF8A80), fontSize = 13.sp) }
        is Load.Ok -> if (r.value.books.isEmpty()) { if (!resultsOnly) item { Text("No matches.", color = TColors.Muted) } }
            else {
                if (resultsOnly) item { Text("Not on the server", style = androidx.compose.material3.MaterialTheme.typography.titleLarge, modifier = Modifier.padding(top = 8.dp)) }
                items(r.value.books, key = { "b-" + it.work }) { BookRow(vm, it) }
            }
    }
    if (resultsOnly) return
    if (vm.waiting.isNotEmpty()) {
        item { Text("Books waiting for approval", style = androidx.compose.material3.MaterialTheme.typography.titleMedium) }
        items(vm.waiting, key = { "bw-" + it.id }) { BookRequestRow(vm, it, manage = true) }
    }
    item { Spacer(Modifier.height(6.dp)); Text("Your book requests", style = androidx.compose.material3.MaterialTheme.typography.titleMedium) }
    when (val l = vm.mine) {
        is Load.Loading -> item { Text("Loading…", color = TColors.Muted, fontSize = 13.sp) }
        is Load.Err -> item { Text(l.message, color = Color(0xFFFF8A80), fontSize = 13.sp) }
        is Load.Ok -> if (l.value.requests.isEmpty()) item { Text("No books requested yet. Audiobooks come as M4B when there is one, e-books as EPUB.", color = TColors.Muted) }
            else items(l.value.requests, key = { "bm-" + it.id }) { BookRequestRow(vm, it, manage = l.value.canManage) }
    }
}
