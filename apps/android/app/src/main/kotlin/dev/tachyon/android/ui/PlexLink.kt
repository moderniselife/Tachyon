package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.PlexLinkStart
import dev.tachyon.android.data.PlexWatchStatus
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Linking this profile's Plex account, and its Plex watch history settings. */
class PlexVm(private val app: AppContainer) : ViewModel() {
    var status by mutableStateOf<PlexWatchStatus?>(null)
        private set
    var pin by mutableStateOf<PlexLinkStart?>(null)
        private set
    var problem by mutableStateOf<String?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    /** Set when linking finished here: the Plex username (may be empty). */
    var linkedAs by mutableStateOf<String?>(null)
        private set
    private var poller: Job? = null

    fun load() {
        viewModelScope.launch { runCatching { app.api.plexWatchStatus() }.onSuccess { status = it } }
    }

    /** TVs get a short code to type at plex.tv/link; phones and tablets open Plex's sign-in page. */
    fun start(tv: Boolean, open: (String) -> Unit) {
        busy = true
        problem = null
        viewModelScope.launch {
            runCatching { app.api.plexLinkStart(tv) }
                .onSuccess { p ->
                    pin = p
                    if (!tv) runCatching { open(p.url) }
                    poll()
                }
                .onFailure { problem = "Couldn’t reach plex.tv. Check the server is online and try again." }
            busy = false
        }
    }

    private fun poll() {
        poller?.cancel()
        poller = viewModelScope.launch {
            while (pin != null) {
                delay(2000)
                val r = runCatching { app.api.plexLinkPoll() }.getOrNull() ?: continue
                when (r.status) {
                    "linked" -> {
                        pin = null
                        linkedAs = r.username.orEmpty()
                        load()
                    }
                    "expired" -> {
                        pin = null
                        problem = "That sign-in timed out. Try linking again."
                    }
                }
            }
        }
    }

    fun cancel() {
        pin = null
        poller?.cancel()
    }

    fun setSend(on: Boolean) = viewModelScope.launch { runCatching { app.api.plexWatchPrefs(on) }; load() }
    fun syncNow() = viewModelScope.launch { runCatching { app.api.plexSyncNow() }; load() }
    fun unlink() = viewModelScope.launch { runCatching { app.api.plexUnlink() }; linkedAs = null; load() }
}

/** The link button, then the code (TV) or "waiting for Plex" (phone) until it's done. */
@Composable
fun PlexLinkPanel(vm: PlexVm, label: String = "Link Plex", primary: Boolean = false) {
    val tv = LocalIsTv.current
    val uri = LocalUriHandler.current
    val pin = vm.pin
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (pin != null) {
            if (tv) {
                Text("On your phone or computer, go to plex.tv/link and enter", color = TColors.Muted2, fontSize = 18.sp)
                Text(pin.code.toList().joinToString(" "), fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = 56.sp, letterSpacing = 4.sp)
            } else {
                Text("Sign in to Plex in the page that opened and allow Tachyon.", color = TColors.Muted2, fontSize = 15.sp)
            }
            Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Waiting for Plex…", color = TColors.Muted, fontSize = 13.sp)
                if (!tv) TButton("Open Plex again", { runCatching { uri.openUri(pin.url) } })
                TButton("Cancel", vm::cancel)
            }
        } else {
            TButton(if (vm.busy) "Opening Plex…" else label, { vm.start(tv) { uri.openUri(it) } }, primary = primary, enabled = !vm.busy)
            vm.problem?.let {
                Text(
                    it, color = Color(0xFFFFD2CE), fontSize = 14.sp,
                    modifier = Modifier.clip(RoundedCornerShape(14.dp)).background(Color(0x1FFF453A))
                        .border(1.dp, Color(0x59FF453A), RoundedCornerShape(14.dp)).padding(horizontal = 14.dp, vertical = 10.dp),
                )
            }
        }
    }
}

/** Settings › Plex watch history. */
@Composable
fun PlexSettingsRows(vm: PlexVm, profileName: String) {
    LaunchedEffect(Unit) { vm.load() }
    val s = vm.status
    if (s?.linked == true) {
        Text("Linked${s.username?.let { " as $it" } ?: ""}. Watched and in-progress titles come across from Plex, and what you finish here is marked watched on Plex.", color = TColors.Muted, fontSize = 13.sp)
        s.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
        Row(Modifier.fillMaxWidth().focusGroup(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("Mark what I finish here as watched on Plex", fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
            val on = s.sendToPlex ?: true
            TButton(if (on) "On" else "Off", { vm.setSend(!on) }, selected = on)
        }
        Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton(if (s.syncing == true) "Syncing…" else "Sync now", { vm.syncNow() }, enabled = s.syncing != true)
            TButton("Unlink", { vm.unlink() })
        }
    } else {
        Text("Bring in what $profileName watched on Plex, and keep marking things watched on Plex as you watch here.", color = TColors.Muted, fontSize = 13.sp)
        PlexLinkPanel(vm)
    }
}
