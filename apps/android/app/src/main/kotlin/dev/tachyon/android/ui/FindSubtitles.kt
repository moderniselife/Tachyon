package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.*

/** "Find subtitles...": search the subtitle providers for the title in one language and download a result into the player. */
@Composable
fun FindSubtitlesPanel(vm: PlayerVm, session: PlaySession, positionMs: Long, onClose: () -> Unit) {
    val tv = LocalIsTv.current
    val accent = LocalAccent.current
    var lang by remember { mutableStateOf(vm.defaultSubtitleLanguage()) }
    var results by remember { mutableStateOf<Load<List<SubtitleHit>>>(Load.Loading) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(lang) {
        results = Load.Loading
        results = try {
            Load.Ok(vm.searchSubtitles(lang))
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Throwable) {
            Load.Err(SubtitleLogic.errorMessage(e))
        }
    }
    val first = remember { androidx.compose.ui.focus.FocusRequester() }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    Column(
        Modifier.padding(24.dp).width(420.dp).heightIn(max = 340.dp).clip(RoundedCornerShape(16.dp)).background(TColors.Surface).padding(12.dp).trapFocusKeys()
            .pointerInput(Unit) { detectTapGestures { } },
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
            Text(if (vm.restarting) "Downloading…" else "Find subtitles", style = androidx.compose.material3.MaterialTheme.typography.titleMedium, modifier = Modifier.padding(8.dp))
            TButton("Close", onClose)
        }
        LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp), contentPadding = PaddingValues(FocusRoom)) {
            items(SubtitleLogic.options(lang), key = { it.first }) { (code, name) ->
                Box(if (code == lang) Modifier.focusRequester2(first) else Modifier) { Chip(name, code == lang) { lang = code } }
            }
        }
        error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
        when (val r = results) {
            is Load.Loading -> Text("Searching…", color = TColors.Muted, fontSize = 13.sp)
            is Load.Err -> Text(r.message, color = Color(0xFFFF8A80), fontSize = 13.sp)
            is Load.Ok -> if (r.value.isEmpty()) Text("No ${SubtitleLogic.languageName(lang)} subtitles found for this title.", color = TColors.Muted, fontSize = 13.sp) else
                LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp), contentPadding = PaddingValues(FocusRoom)) {
                    items(r.value, key = { it.osFileId }) { hit ->
                        Column(
                            Modifier.fillMaxWidth()
                                .tvClickable(10f, tv) {
                                    if (!vm.restarting) { error = null; vm.downloadSubtitle(session, hit, positionMs, onError = { msg -> error = msg }, onDone = onClose) }
                                }
                                .clip(RoundedCornerShape(10.dp)).background(TColors.Fill).padding(horizontal = 12.dp, vertical = 10.dp),
                            verticalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            Text(SubtitleLogic.title(hit), fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(SubtitleLogic.meta(hit), color = TColors.Muted2, fontSize = 12.sp)
                            val badges = SubtitleLogic.badges(hit)
                            if (badges.isNotEmpty()) Text(badges.joinToString("  ·  "), color = accent, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
                        }
                    }
                }
        }
    }
}

private fun Modifier.focusRequester2(r: androidx.compose.ui.focus.FocusRequester): Modifier = this.focusRequester(r)
