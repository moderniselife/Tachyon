package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import dev.tachyon.android.util.Format
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The Playlists tab of Music: the person's playlists, creating one, and importing one. */
class MusicPlaylistsVm(private val app: AppContainer) : ViewModel() {
    val importVm by lazy { PlaylistImportVm(app) }
    var playlists by mutableStateOf<Load<List<MusicPlaylistCard>>>(Load.Loading); private set
    var name by mutableStateOf("")
    var error by mutableStateOf<String?>(null); private set

    init { refresh() }

    fun refresh() {
        viewModelScope.launch {
            playlists = loading { app.api.musicPlaylists() }
            importVm.refresh()
        }
    }

    fun create() {
        val n = name.trim()
        if (n.isEmpty()) return
        viewModelScope.launch {
            runCatching { app.api.createMusicPlaylist(n) }.onSuccess { name = ""; error = null }.onFailure { error = friendly(it) }
            refresh()
        }
    }

    /** Playlists for the "Add to playlist" pickers. */
    suspend fun add(id: String, trackIds: List<String>) = runCatching { app.api.addToMusicPlaylist(id, trackIds) }
    suspend fun createWith(name: String, trackIds: List<String>) = runCatching { app.api.createMusicPlaylist(name.trim(), trackIds) }
}

/** One playlist: its tracks in order, songs still arriving, and (when imported) the import's progress. */
class MusicPlaylistVm(private val app: AppContainer, private val id: String) : ViewModel() {
    val importVm by lazy { PlaylistImportVm(app) }
    var state by mutableStateOf<Load<MusicPlaylistDetail>>(Load.Loading); private set
    var error by mutableStateOf<String?>(null); private set
    var gone by mutableStateOf(false); private set
    private var poll: Job? = null

    init { refresh() }

    fun refresh() {
        viewModelScope.launch {
            state = loading { app.api.musicPlaylist(id) }
            val d = (state as? Load.Ok)?.value
            if (d?.importId != null) importVm.refresh()
            poll?.cancel()
            // songs still on their way join by themselves: look again every few seconds
            if (MusicPlaylistLogic.shouldPoll(d)) poll = viewModelScope.launch { delay(5000); refresh() }
        }
    }

    private fun act(block: suspend () -> Unit) {
        viewModelScope.launch {
            try { block(); error = null } catch (e: CancellationException) { throw e } catch (e: Throwable) { error = friendly(e) }
            refresh()
        }
    }

    fun rename(name: String) = act { app.api.renameMusicPlaylist(id, name.trim()) }
    fun remove(itemId: String) = act { app.api.removeFromMusicPlaylist(id, itemId) }
    fun move(from: Int, to: Int) {
        val d = (state as? Load.Ok)?.value ?: return
        val ids = d.items.map { it.itemId }
        val next = MusicPlaylistLogic.moved(ids, from, to)
        if (next == ids) return
        state = Load.Ok(d.copy(items = MusicPlaylistLogic.moved(d.items, from, to)))
        act { app.api.reorderMusicPlaylist(id, next) }
    }
    fun delete() {
        viewModelScope.launch { runCatching { app.api.deleteMusicPlaylist(id) }.onSuccess { gone = true }.onFailure { error = friendly(it) } }
    }

    override fun onCleared() { poll?.cancel() }
}

/** Up to four album covers as a mosaic; one cover, or a note when there are none. */
@Composable
fun PlaylistCover(covers: List<String>, name: String, size: Dp, modifier: Modifier = Modifier) {
    val box = modifier.size(size)
    if (covers.size >= 4) {
        Column(box.clip(RoundedCornerShape(14.dp))) {
            for (r in 0..1) Row(Modifier.weight(1f)) {
                for (c in 0..1) ArtBox(Art(poster = covers[r * 2 + c]), "", ArtKind.Poster, Modifier.weight(1f).fillMaxHeight(), corner = 0.dp, showTitleWhenEmpty = false)
            }
        }
    } else {
        ArtBox(Art(poster = covers.firstOrNull()), name, ArtKind.Poster, box, titleSize = 14)
    }
}

@Composable
fun PlaylistTile(p: MusicPlaylistCard, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    val size = if (tv) 130.dp else 150.dp
    Column(Modifier.width(size), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        PlaylistCover(p.covers, p.name, size, Modifier.tvClickable(12f, tv, onClick))
        Text(p.name, fontWeight = FontWeight.SemiBold, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(MusicPlaylistLogic.countText(p.trackCount), color = TColors.Muted, fontSize = 12.sp, maxLines = 1)
    }
}

/** The create box, the import entry and the playlists, for the Playlists tab (a full-width cell of the grid). */
@Composable
fun MusicPlaylistsHeader(vm: MusicPlaylistsVm, onOpen: (String) -> Unit) {
    Column(Modifier.focusGroup(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        TTextField(vm.name, { vm.name = it }, "New playlist", Modifier.widthIn(max = 640.dp))
        TButton("Create", { vm.create() }, primary = true, enabled = vm.name.isNotBlank())
        vm.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
        PlaylistImportBox(vm.importVm, onOpen)
        if ((vm.playlists as? Load.Ok)?.value?.isEmpty() == true) {
            Text("No playlists yet. Create one here, or add tracks from an album with Add to playlist.", color = TColors.Muted, fontSize = 13.sp)
        }
        (vm.playlists as? Load.Err)?.let { ErrorView(it.message, vm::refresh) }
    }
}

/** "Add to playlist": the person's playlists, or a new one, for the given tracks. */
@Composable
fun AddToPlaylistDialog(vm: MusicPlaylistsVm, trackIds: List<String>, onDismiss: () -> Unit) {
    val scope = rememberCoroutineScope()
    var name by remember { mutableStateOf("") }
    var failed by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { vm.refresh() }
    TDialog("Add to playlist", onDismiss) {
        val list = (vm.playlists as? Load.Ok)?.value.orEmpty()
        LazyColumn(Modifier.heightIn(max = 220.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            items(list, key = { it.id }) { p ->
                Text(p.name + "  ·  ${p.trackCount}", fontSize = 14.sp, modifier = Modifier.fillMaxWidth().tvClickable(10f, LocalIsTv.current) {
                    scope.launch { vm.add(p.id, trackIds).onSuccess { vm.refresh(); onDismiss() }.onFailure { failed = friendly(it) } }
                }.clip(RoundedCornerShape(10.dp)).background(TColors.Fill).padding(12.dp))
            }
        }
        TTextField(name, { name = it }, "New playlist")
        failed?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton("Create", {
                scope.launch { vm.createWith(name, trackIds).onSuccess { vm.refresh(); onDismiss() }.onFailure { failed = friendly(it) } }
            }, primary = true, enabled = name.isNotBlank())
            TButton("Cancel", onDismiss)
        }
    }
}

@Composable
fun MusicPlaylistScreen(vm: MusicPlaylistVm, actions: MusicActions, id: String, onGone: () -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val focus = remember { FocusRequester() }
    var renaming by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    LaunchedEffect(vm.state is Load.Ok) { if (tv && vm.state is Load.Ok) runCatching { focus.requestFocus() } }
    LaunchedEffect(vm.gone) { if (vm.gone) onGone() }
    LoadView(vm.state, vm::refresh) { p ->
        val imp = p.importId?.let { iid -> (vm.importVm.imports as? Load.Ok)?.value?.imports?.firstOrNull { it.id == iid } }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            item {
                Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.Bottom) {
                    PlaylistCover(p.covers, p.name, if (tv) 160.dp else 130.dp)
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        ScreenTitle(p.name)
                        Text(listOfNotNull("Playlist", MusicPlaylistLogic.countText(p.trackCount), p.durationMs.takeIf { it > 0 }?.let { Format.runtime(it) }).joinToString(" · "), color = TColors.Muted, fontSize = 13.sp)
                    }
                }
            }
            item {
                @OptIn(ExperimentalLayoutApi::class)
                FlowRow(Modifier.focusGroup().padding(vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    TButton("Play", { actions.playPlaylist(id, false, null) }, Modifier.focusRequester(focus), primary = true, enabled = p.items.isNotEmpty())
                    TButton("Shuffle", { actions.playPlaylist(id, true, null) }, enabled = p.items.isNotEmpty())
                    TButton("Rename", { renaming = true })
                    TButton("Delete", { deleting = true })
                }
                vm.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
            }
            if (imp != null) item(key = "import") { ImportCard(vm.importVm, imp) }
            if (p.items.isEmpty() && p.waiting == 0L) item {
                Text("This playlist is empty. Add tracks from an album page with Add to playlist.", color = TColors.Muted, fontSize = 14.sp)
            }
            items(p.items.size, key = { p.items[it].itemId }) { i ->
                val t = p.items[i]
                Row(
                    Modifier.fillMaxWidth().focusGroup().clip(RoundedCornerShape(10.dp)).background(TColors.Surface).padding(horizontal = 12.dp, vertical = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically,
                ) {
                    Row(
                        Modifier.weight(1f).tvClickable(10f, tv) { actions.playPlaylist(id, false, t.id) }.padding(vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("${i + 1}", color = TColors.Dim, fontSize = 13.sp, modifier = Modifier.width(30.dp))
                        Column(Modifier.weight(1f)) {
                            Text(t.title, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(listOf(t.artist, t.album).filter { it.isNotBlank() }.joinToString(" · "), color = TColors.Muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        t.durationMs?.let { Text(Format.clock(it), color = TColors.Muted, fontSize = 13.sp) }
                    }
                    if (i > 0) Chip(if (tv) "Up" else "▲", false) { vm.move(i, i - 1) }
                    if (i < p.items.size - 1) Chip(if (tv) "Down" else "▼", false) { vm.move(i, i + 1) }
                    Chip(if (tv) "Remove" else "✕", false) { vm.remove(t.itemId) }
                }
            }
            MusicPlaylistLogic.waitingText(p.waiting)?.let { text ->
                item(key = "waiting") {
                    Row(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(TColors.Surface2).padding(horizontal = 12.dp, vertical = 14.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("…", color = LocalAccent.current, fontSize = 18.sp, modifier = Modifier.width(30.dp))
                        Text(text, color = TColors.Ink2, fontSize = 14.sp)
                    }
                }
            }
        }
    }
    if (renaming) {
        val cur = (vm.state as? Load.Ok)?.value?.name.orEmpty()
        var name by remember { mutableStateOf(cur) }
        TDialog("Rename playlist", { renaming = false }) {
            TTextField(name, { name = it }, "Playlist name")
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton("Save", { vm.rename(name); renaming = false }, primary = true, enabled = name.isNotBlank())
                TButton("Cancel", { renaming = false })
            }
        }
    }
    if (deleting) {
        TDialog("Delete this playlist?", { deleting = false }) {
            Text("The songs stay in your library.", color = TColors.Muted, fontSize = 14.sp)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton("Delete", { vm.delete(); deleting = false }, primary = true)
                TButton("Cancel", { deleting = false })
            }
        }
    }
}
