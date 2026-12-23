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

/** Music on the Requests screen: MusicBrainz search, album and artist requests, your requests. */
class MusicRequestsVm(private val app: AppContainer) : ViewModel() {
    val importVm by lazy { PlaylistImportVm(app) }
    var results by mutableStateOf<Load<MusicSearch>?>(null); private set
    var mine by mutableStateOf<Load<MusicRequests>>(Load.Loading); private set
    var waiting by mutableStateOf<List<MusicRequest>>(emptyList()); private set
    /** Artist albums opened, by artist id. */
    var albums by mutableStateOf<Map<String, Load<ArtistAlbums>>>(emptyMap()); private set
    /** What was requested in this visit: "album-<id>" → status. */
    var asked by mutableStateOf<Map<String, String>>(emptyMap()); private set
    var pending by mutableStateOf<String?>(null); private set
    var error by mutableStateOf<String?>(null); private set
    /** Request an artist's new albums too (on by default). */
    var watch by mutableStateOf(true)
    private var job: Job? = null

    init { refresh() }

    fun refresh() {
        viewModelScope.launch {
            mine = loading { app.api.musicRequests() }
            val m = (mine as? Load.Ok)?.value
            waiting = if (m?.canManage == true) runCatching { app.api.musicRequests(all = true).requests.filter { it.status == "pending" && it.parentId == null } }.getOrDefault(emptyList()) else emptyList()
        }
    }

    fun onQuery(q: String, immediate: Boolean = false) {
        job?.cancel()
        if (q.trim().length < 2) { results = null; return }
        job = viewModelScope.launch {
            if (!immediate) delay(350)
            results = Load.Loading
            results = loading { app.api.musicSearch(q.trim()) }
        }
    }

    fun toggleAlbums(artist: String) {
        if (albums.containsKey(artist)) { albums = albums - artist; return }
        albums = albums + (artist to Load.Loading)
        viewModelScope.launch { albums = albums + (artist to loading { app.api.artistAlbums(artist) }) }
    }

    fun request(kind: String, mbid: String) {
        val key = "$kind-$mbid"
        if (pending != null) return
        pending = key; error = null
        viewModelScope.launch {
            try {
                val r = app.api.requestMusic(kind, mbid, watch = kind == "artist" && watch)
                asked = asked + (key to r.status)
                refresh()
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Throwable) { error = friendly(e) }
            pending = null
        }
    }

    fun act(r: MusicRequest, action: String) {
        viewModelScope.launch { runCatching { app.api.musicRequestAction(r.id, action) }.onFailure { error = friendly(it) }; refresh() }
    }
}

@Composable
private fun Cover(url: String?, w: androidx.compose.ui.unit.Dp) {
    Box(Modifier.width(w).aspectRatio(1f).clip(RoundedCornerShape(8.dp)).background(TColors.Surface2)) {
        if (!url.isNullOrBlank()) AsyncImage(model = url, contentDescription = null, modifier = Modifier.fillMaxSize())
    }
}

@Composable
private fun AlbumRow(vm: MusicRequestsVm, a: MusicAlbum) {
    val asked = vm.asked["album-${a.mbid}"] ?: a.requested
    Row(Modifier.fillMaxWidth().widthIn(max = 720.dp).clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Cover(a.cover, 64.dp)
        val musicNav = LocalMusicToRequest.current
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(a.title, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.tvClickable(6f, LocalIsTv.current) { musicNav.openAlbum(a.mbid) })
            Text(MusicLogic.albumMeta(a), color = TColors.Muted2, fontSize = 13.sp)
            when {
                a.inLibrary -> Text("In your library", color = LocalAccent.current, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                asked != null -> Text(MusicLogic.statusLabel(asked), color = LocalAccent.current, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                else -> TButton(if (vm.pending == "album-${a.mbid}") "Requesting…" else "Request album", { vm.request("album", a.mbid) }, primary = true, enabled = vm.pending == null)
            }
        }
    }
}

@Composable
private fun ArtistRow(vm: MusicRequestsVm, a: MusicArtist) {
    val asked = vm.asked["artist-${a.mbid}"] ?: a.requested
    Column(Modifier.fillMaxWidth().widthIn(max = 720.dp).clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        val musicNav = LocalMusicToRequest.current
        Text(a.name, fontWeight = FontWeight.SemiBold, modifier = Modifier.tvClickable(6f, LocalIsTv.current) { musicNav.openArtist(a.mbid) })
        Text(listOfNotNull("Artist", a.disambiguation, a.country).joinToString(" · "), color = TColors.Muted2, fontSize = 13.sp)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (asked != null) {
                Text(MusicLogic.statusLabel(asked), color = LocalAccent.current, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
            } else {
                TButton(if (vm.pending == "artist-${a.mbid}") "Requesting…" else "Request every studio album", { vm.request("artist", a.mbid) }, primary = true, enabled = vm.pending == null)
                Chip(if (vm.watch) "And new albums: on" else "And new albums: off", vm.watch) { vm.watch = !vm.watch }
            }
            TButton(if (vm.albums.containsKey(a.mbid)) "Hide albums" else "Show albums", { vm.toggleAlbums(a.mbid) })
        }
        when (val l = vm.albums[a.mbid]) {
            null -> {}
            is Load.Loading -> Text("Looking up albums…", color = TColors.Muted, fontSize = 13.sp)
            is Load.Err -> Text(l.message, color = Color(0xFFFF8A80), fontSize = 13.sp)
            is Load.Ok -> if (l.value.albums.isEmpty()) Text("No studio albums listed.", color = TColors.Muted, fontSize = 13.sp)
                else l.value.albums.forEach { AlbumRow(vm, it) }
        }
    }
}

@Composable
private fun RequestRow(vm: MusicRequestsVm, r: MusicRequest, manage: Boolean) {
    Row(Modifier.fillMaxWidth().widthIn(max = 720.dp).clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Cover(r.cover, 40.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(r.title, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val what = if (r.kind == "artist") (if (r.watch) "Artist, and new albums" else "Artist, every studio album") else r.artist
            Text(listOfNotNull(what, r.year?.toString(), if (manage) r.userName else null).joinToString(" · "), color = TColors.Muted2, fontSize = 12.sp)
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

/** The music half of the Requests screen, as list items. */
fun LazyListScope.musicRequestItems(vm: MusicRequestsVm, resultsOnly: Boolean = false) {
    vm.error?.let { e -> item { Text(e, color = Color(0xFFFF8A80), fontSize = 13.sp) } }
    when (val r = vm.results) {
        null -> {}
        is Load.Loading -> item { Text(if (resultsOnly) "Looking for music to request…" else "Searching…", color = TColors.Muted, fontSize = 13.sp) }
        is Load.Err -> item { Text(r.message, color = Color(0xFFFF8A80), fontSize = 13.sp) }
        is Load.Ok -> {
            val none = r.value.artists.isEmpty() && r.value.albums.isEmpty()
            if (none && !resultsOnly) item { Text("No matches.", color = TColors.Muted) }
            if (!none && resultsOnly) item { Text("Not on the server", style = androidx.compose.material3.MaterialTheme.typography.titleLarge, modifier = Modifier.padding(top = 8.dp)) }
            if (r.value.artists.isNotEmpty()) {
                item { Text("Artists", style = androidx.compose.material3.MaterialTheme.typography.titleMedium) }
                items(r.value.artists, key = { "ar-" + it.mbid }) { ArtistRow(vm, it) }
            }
            if (r.value.albums.isNotEmpty()) {
                item { Text("Albums", style = androidx.compose.material3.MaterialTheme.typography.titleMedium) }
                items(r.value.albums, key = { "al-" + it.mbid }) { AlbumRow(vm, it) }
            }
        }
    }
    if (resultsOnly) return
    playlistImportItems(vm.importVm, null)
    val m = (vm.mine as? Load.Ok)?.value
    if (vm.waiting.isNotEmpty()) {
        item { Text("Music waiting for approval", style = androidx.compose.material3.MaterialTheme.typography.titleMedium) }
        items(vm.waiting, key = { "w-" + it.id }) { RequestRow(vm, it, manage = true) }
    }
    item { Spacer(Modifier.height(6.dp)); Text("Your music requests", style = androidx.compose.material3.MaterialTheme.typography.titleMedium) }
    when (val l = vm.mine) {
        is Load.Loading -> item { Text("Loading…", color = TColors.Muted, fontSize = 13.sp) }
        is Load.Err -> item { Text(l.message, color = Color(0xFFFF8A80), fontSize = 13.sp) }
        is Load.Ok -> {
            val own = MusicLogic.own(l.value.requests)
            if (own.isEmpty()) item { Text("No music requested yet. FLAC is fetched when there is one, otherwise MP3 at 320 kbps.", color = TColors.Muted) }
            else items(own, key = { "m-" + it.id }) { RequestRow(vm, it, manage = m?.canManage == true) }
        }
    }
}
