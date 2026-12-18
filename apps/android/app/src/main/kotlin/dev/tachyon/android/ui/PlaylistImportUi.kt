package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** "Import a playlist" (music requests): paste a YouTube link and the server builds a playlist. */
class PlaylistImportVm(private val app: AppContainer) : ViewModel() {
    var imports by mutableStateOf<Load<PlaylistImports>>(Load.Loading); private set
    var url by mutableStateOf("")
    var mode by mutableStateOf("off")
    var starting by mutableStateOf(false); private set
    var error by mutableStateOf<String?>(null); private set
    var opened by mutableStateOf<Set<String>>(emptySet()); private set
    private var poll: Job? = null

    init { refresh() }

    fun refresh() {
        viewModelScope.launch {
            imports = loading { app.api.playlistImports() }
            schedulePoll()
        }
    }

    /** While something is being imported, look again every few seconds. */
    private fun schedulePoll() {
        poll?.cancel()
        if (!ImportLogic.busy((imports as? Load.Ok)?.value)) return
        poll = viewModelScope.launch { delay(5000); refresh() }
    }

    fun start() {
        if (starting || !ImportLogic.looksLikePlaylistLink(url)) return
        starting = true; error = null
        viewModelScope.launch {
            try {
                app.api.importPlaylist(url.trim(), mode)
                url = ""
                refresh()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) { error = friendly(e) }
            starting = false
        }
    }

    fun setSync(i: PlaylistImport, m: String) {
        viewModelScope.launch { runCatching { app.api.setImportSync(i.id, m) }.onFailure { error = friendly(it) }; refresh() }
    }

    fun stop(i: PlaylistImport) {
        viewModelScope.launch { runCatching { app.api.stopImport(i.id) }.onFailure { error = friendly(it) }; refresh() }
    }

    fun toggleUnmatched(i: PlaylistImport) { opened = if (i.id in opened) opened - i.id else opened + i.id }

    override fun onCleared() { poll?.cancel() }
}

@Composable
fun ImportCard(vm: PlaylistImportVm, i: PlaylistImport, onOpen: ((String) -> Unit)? = null) {
    Column(Modifier.fillMaxWidth().widthIn(max = 720.dp).clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(i.title ?: "Imported playlist", fontWeight = FontWeight.SemiBold)
        if (onOpen != null && i.playlistId.isNotEmpty()) TButton("Open playlist", { onOpen(i.playlistId) })
        Text(ImportLogic.status(i), color = LocalAccent.current, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
        if (i.progress.total > 0) {
            Box(Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)).background(TColors.Surface2)) {
                Box(Modifier.fillMaxWidth(ImportLogic.fraction(i.progress)).fillMaxHeight().background(LocalAccent.current))
            }
            Text(i.progressText, color = TColors.Muted2, fontSize = 13.sp)
        }
        i.limitMessage?.let { Text(it, color = TColors.Muted2, fontSize = 13.sp) }
        if (i.truncated) Text("Only the first ${i.maxTracks} songs were taken.", color = TColors.Muted, fontSize = 12.sp)
        Text("Keep in sync", color = TColors.Ink2, fontSize = 13.sp)
        @OptIn(ExperimentalLayoutApi::class) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            ImportLogic.syncChoices.forEach { (m, label, _) -> Chip(label, i.syncMode == m) { if (i.syncMode != m) vm.setSync(i, m) } }
        }
        ImportLogic.syncChoices.firstOrNull { it.first == i.syncMode }?.let { Text(it.third, color = TColors.Muted, fontSize = 12.sp) }
        if (i.unmatched.isNotEmpty()) {
            val open = i.id in vm.opened
            TButton(if (open) "Hide ${i.unmatched.size} not found" else "Show ${i.unmatched.size} not found", { vm.toggleUnmatched(i) })
            if (open) i.unmatched.forEach { u ->
                Text(listOfNotNull(u.artist, u.title).joinToString(" - "), fontSize = 13.sp, fontWeight = FontWeight.Medium)
                u.reason?.let { Text(it, color = TColors.Muted, fontSize = 12.sp) }
            }
        }
        TButton("Stop importing", { vm.stop(i) })
    }
}

/** The import form (and today's limit), shared by Requests and the Playlists tab of Music. */
@Composable
private fun ImportForm(vm: PlaylistImportVm, data: PlaylistImports?) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Import a playlist", style = androidx.compose.material3.MaterialTheme.typography.titleMedium)
        Text("Paste the link of a YouTube or YouTube Music playlist. Songs you have go in straight away; the rest are requested and join the playlist when they arrive.", color = TColors.Muted, fontSize = 13.sp)
        TTextField(
            vm.url, { vm.url = it }, "Playlist link", Modifier.widthIn(max = 640.dp),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
        )
        @OptIn(ExperimentalLayoutApi::class) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            ImportLogic.syncChoices.forEach { (m, label, _) -> Chip(label, vm.mode == m) { vm.mode = m } }
        }
        TButton(if (vm.starting) "Importing…" else "Import", { vm.start() }, primary = true, enabled = !vm.starting && ImportLogic.looksLikePlaylistLink(vm.url))
        vm.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
        if (data != null) Text("Today: ${data.limit.used} of ${data.limit.daily} songs requested.", color = TColors.Muted, fontSize = 12.sp)
    }
}

/** The import form and the imports so far, at the top of the music half of Requests. */
fun LazyListScope.playlistImportItems(vm: PlaylistImportVm, onOpen: ((String) -> Unit)? = null) {
    val data = (vm.imports as? Load.Ok)?.value
    if (data != null && (!data.enabled || !data.youtube)) return
    item { ImportForm(vm, data) }
    if (data != null) items(data.imports, key = { "imp-" + it.id }) { ImportCard(vm, it, onOpen ?: LocalOpenMusicPlaylist.current) }
}

/** The same, as one block, for the Playlists tab of Music. */
@Composable
fun PlaylistImportBox(vm: PlaylistImportVm, onOpen: ((String) -> Unit)? = null) {
    val data = (vm.imports as? Load.Ok)?.value
    if (data != null && (!data.enabled || !data.youtube)) return
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        ImportForm(vm, data)
        data?.imports?.forEach { ImportCard(vm, it, onOpen) }
    }
}
