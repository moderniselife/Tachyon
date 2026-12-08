package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.BuildConfig
import dev.tachyon.android.data.ACCENTS
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.Settings

@Composable
fun SettingsScreen(vm: SettingsVm, settings: Settings, onSwitchProfile: () -> Unit) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val accent = LocalAccent.current
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(20.dp)) {
        item { Text("Settings", fontFamily = SpaceGrotesk, fontWeight = FontWeight.Bold, fontSize = if (tv) 30.sp else 28.sp) }
        item {
            Group("Accent colour") {
                Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    ACCENTS.forEach { a ->
                        val c = Color(a)
                        Box(
                            Modifier.size(if (tv) 44.dp else 44.dp).tvClickable(999f, tv) { vm.setAccent(a) }.clip(CircleShape).background(c),
                            contentAlignment = Alignment.Center,
                        ) { if (c == accent) Text("OK", color = TColors.Ground, fontWeight = FontWeight.Bold, fontSize = 12.sp) }
                    }
                }
            }
        }
        item {
            Group("Account") {
                Text("${settings.user?.name ?: "Signed in"}  ·  profile ${settings.profile?.name ?: "-"}", color = TColors.Muted2)
                Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (settings.profiles.size > 1) TButton("Switch profile", onSwitchProfile)
                    TButton("Sign out", vm::signOut)
                }
            }
        }
        item {
            Group("Server") {
                Text(settings.serverUrl.orEmpty(), color = TColors.Muted2)
                when (val s = vm.status) {
                    is Load.Loading -> Text("Checking...", color = TColors.Muted, fontSize = 13.sp)
                    is Load.Err -> Text(s.message, color = Color(0xFFFF8A80), fontSize = 13.sp)
                    is Load.Ok -> {
                        val v = s.value
                        Text("Version ${v.version}" + (v.medianStartMs?.let { "  ·  median start ${it} ms" } ?: ""), color = TColors.Muted, fontSize = 13.sp)
                        v.sources.forEach { src -> Text("${if (src.online) "Online" else "Offline"}  ${src.name}" + (src.latencyMs?.let { "  ${it} ms" } ?: ""), color = if (src.online) TColors.Muted2 else Color(0xFFFF8A80), fontSize = 13.sp) }
                    }
                }
                TButton("Change server", vm::changeServer)
            }
        }
        item { Text("Tachyon for Android ${BuildConfig.VERSION_NAME}", color = TColors.Dim, fontSize = 12.sp) }
    }
}

@Composable
private fun Group(title: String, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.fillMaxWidth().widthIn(max = 640.dp).clip(RoundedCornerShape(16.dp)).background(TColors.Surface).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(title, style = androidx.compose.material3.MaterialTheme.typography.titleMedium)
        content()
    }
}
