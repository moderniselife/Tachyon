package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.SettingsStore
import dev.tachyon.android.data.Settings
import kotlinx.coroutines.launch

/** What a server is called in lists: its address without the scheme (the name is only known to the server). */
fun serverLabel(url: String) = url.removePrefix("http://").removePrefix("https://").trimEnd('/')

/**
 * "Switch server": the servers this device is signed in to or knows. Each keeps its own sign-in, so picking one
 * needs no new login. Every row is a button, so a TV remote reaches all of them.
 */
@Composable
fun ServerSwitchDialog(store: SettingsStore, settings: Settings, onDismiss: () -> Unit) {
    val scope = rememberCoroutineScope()
    var confirm by remember { mutableStateOf<String?>(null) }
    TDialog("Servers", onDismiss) {
        settings.serverUrl?.takeIf { it.isNotBlank() }?.let { url ->
            ServerRow(url, if (settings.signedIn) "In use, signed in" else "In use, not signed in", active = true, onPick = onDismiss, onRemove = { confirm = url })
        }
        settings.savedServers.forEach { s ->
            ServerRow(s.url, if (s.signedIn) "Signed in" else "Not signed in", active = false,
                onPick = { scope.launch { store.switchServer(s.url); onDismiss() } }, onRemove = { confirm = s.url })
        }
        confirm?.let { url ->
            Text("Remove ${serverLabel(url)} from this device? You are signed out of that server only.", color = TColors.Muted, fontSize = 13.sp)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton("Remove", { scope.launch { store.removeServer(url); confirm = null; onDismiss() } }, primary = true)
                TButton("Keep it", { confirm = null })
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton("Add a server", { scope.launch { store.addServer(); onDismiss() } })
            TButton("Close", onDismiss)
        }
    }
}

@Composable
private fun ServerRow(url: String, note: String, active: Boolean, onPick: () -> Unit, onRemove: () -> Unit) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Column(
            Modifier.weight(1f).clip(RoundedCornerShape(14.dp)).background(if (active) TColors.Fill else TColors.Fill1)
                .tvClickable(14f, LocalIsTv.current, onPick).padding(horizontal = 16.dp, vertical = 10.dp),
        ) {
            Text(serverLabel(url), color = TColors.Text, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            Text(note, color = TColors.Muted, fontSize = 12.sp)
        }
        TButton("Remove", onRemove)
    }
}
