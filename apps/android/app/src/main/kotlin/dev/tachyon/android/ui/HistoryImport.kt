package dev.tachyon.android.ui

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.ApiException
import dev.tachyon.android.data.HistoryImportText
import dev.tachyon.android.data.HistoryImports
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val MAX_BYTES = 16L * 1024 * 1024

/** Watch history from Netflix (or any CSV with a Title column), so suggestions know this profile's taste. */
class HistoryImportVm(private val app: AppContainer) : ViewModel() {
    var status by mutableStateOf<HistoryImports?>(null)
        private set
    var problem by mutableStateOf<String?>(null)
        private set
    var sending by mutableStateOf(false)
        private set
    /** A "Download all" file waiting for its profile, and the profiles in it. */
    private var pending: Pair<String, String>? = null
    var profiles by mutableStateOf<List<String>>(emptyList())
        private set
    /** Replace what the service already imported instead of adding to it. */
    var replace by mutableStateOf(false)
    private var poller: Job? = null

    val busy get() = sending || status?.running == true

    fun load() {
        poller?.cancel()
        poller = viewModelScope.launch {
            do {
                runCatching { app.api.historyImports() }.onSuccess { status = it }
                if (status?.running != true) break
                delay(1500)
            } while (true)
        }
    }

    /** Reads the picked file (off the main thread) and sends it. */
    fun pick(context: Context, uri: Uri) {
        viewModelScope.launch {
            val read = withContext(Dispatchers.IO) {
                runCatching {
                    val r = context.contentResolver
                    val name = r.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                        if (c.moveToFirst()) c.getString(0) else null
                    }.orEmpty()
                    val size = r.openFileDescriptor(uri, "r")?.use { it.statSize } ?: -1L
                    if (size > MAX_BYTES) null else name to (r.openInputStream(uri)?.use { it.readBytes().decodeToString() } ?: "")
                }.getOrNull()
            }
            when {
                read == null -> problem = "Could not open that file, or it is over 16 MB."
                else -> send(HistoryImportText.source(read.first, read.second), read.second, null)
            }
        }
    }

    fun choose(profile: String) {
        val p = pending ?: return
        send(p.first, p.second, profile)
    }

    private fun send(source: String, text: String, profileName: String?) {
        problem = null
        sending = true
        viewModelScope.launch {
            try {
                app.api.importHistory(source, text, profileName, replace)
                pending = null
                profiles = emptyList()
            } catch (e: ApiException) {
                if (e.code == "choose_profile") {
                    pending = source to text
                    profiles = e.choices.take(12)
                } else problem = e.message
            } catch (e: Exception) {
                problem = "Could not send that file. Try again."
            }
            sending = false
            load()
        }
    }

    fun forget(source: String) {
        viewModelScope.launch {
            runCatching { app.api.forgetHistoryImport(source) }
            load()
        }
    }
}

@Composable
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
fun HistoryImportRows(vm: HistoryImportVm) {
    val tv = LocalIsTv.current
    val context = LocalContext.current
    LaunchedEffect(Unit) { vm.load() }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> if (uri != null) vm.pick(context, uri) }
    val note = @Composable { s: String -> Text(s, color = TColors.Muted, fontSize = 13.sp) }
    note("Tachyon learns your taste from what you've watched elsewhere: it suggests more like it, and stops suggesting what you've seen. Anything that's also on this server is marked watched.")
    if (tv) {
        // TVs have no files to pick from
        note("To bring in your Netflix history, open Tachyon on your phone or a computer's browser and go to Settings.")
    } else {
        note("Netflix: in a browser, open Account, pick your profile, choose Viewing activity, then Download all at the bottom of the list. Pick that file here.")
        if (vm.status?.sources?.any { it.source != "trakt" && it.titles > 0 } == true) {
            note("If this service was imported before:")
            FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                TButton((if (!vm.replace) "● " else "") + "Add to what's already imported", { vm.replace = false }, enabled = !vm.busy)
                TButton((if (vm.replace) "● " else "") + "Replace what's already imported", { vm.replace = true }, enabled = !vm.busy)
            }
        }
        TButton(if (vm.busy) "Importing…" else "Choose a file", { picker.launch(arrayOf("text/csv", "text/comma-separated-values", "text/plain", "application/octet-stream")) }, enabled = !vm.busy)
    }
    if (vm.profiles.isNotEmpty()) {
        note("This file has every profile on the Netflix account. Which one is yours?")
        FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            vm.profiles.forEach { p -> TButton(p, { vm.choose(p) }, enabled = !vm.busy) }
        }
    }
    val s = vm.status
    when {
        s?.running == true -> note("Matching titles: ${s.done ?: 0} of ${s.total ?: 0}. You can leave this page.")
        s?.last != null -> note(HistoryImportText.describe(s.last))
    }
    (vm.problem ?: s?.error)?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
    s?.sources?.forEach { src ->
        Row(Modifier.fillMaxWidth().focusGroup(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("${HistoryImportText.sourceName(src.source)}: ${src.titles} ${if (src.titles == 1) "title" else "titles"}", modifier = Modifier.weight(1f))
            if (src.source != "trakt") TButton("Remove", { vm.forget(src.source) }, enabled = !vm.busy)
        }
    }
    note("Disney+, Prime Video and most other services don't offer a download. A Trakt browser extension can record what you watch there; link Trakt in Tachyon's Settings on the web.")
}
