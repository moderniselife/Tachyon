@file:Suppress("UnsafeOptInUsageError")
@file:OptIn(androidx.media3.common.util.UnstableApi::class)

package dev.tachyon.android.ui

import androidx.activity.compose.BackHandler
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
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import dev.tachyon.android.util.Format
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The download manager and the offline library in one screen: everything on it comes from the
 * local store, so it opens and plays with no network.
 */
@Composable
fun DownloadsScreen(app: AppContainer, header: @Composable () -> Unit, onPlay: (String) -> Unit) {
    val offline = app.offline
    val index by offline.store.index.collectAsState()
    val online by offline.network.online.collectAsState()
    val settings by app.settings.collectAsState()
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val items = OfflineLogic.sorted(index.items)
    var confirm by remember { mutableStateOf<OfflineItem?>(null) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item { header() }
        item {
            Column(Modifier.padding(horizontal = pad), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Downloads", fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 30.sp else 28.sp)
                val used = OfflineLogic.used(items)
                val summary = listOfNotNull(
                    if (!online) "Offline: downloads still play" else null,
                    if (items.isNotEmpty()) "${items.count { it.done }} on this device, ${OfflineLogic.size(used)}" else null,
                    if (settings?.downloadWifiOnly != false) "Wi-Fi only" else null,
                ).joinToString("  ·  ")
                if (summary.isNotBlank()) Text(summary, color = TColors.Muted, fontSize = 13.sp)
                offline.lastError.collectAsState().value?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
            }
        }
        if (items.isEmpty()) item {
            Text("Nothing downloaded yet. Open a film or an episode and choose Download.", color = TColors.Muted2, modifier = Modifier.padding(horizontal = pad))
        }
        items(items, key = { it.jobId }) { i ->
            DownloadRow(i, onPlay = { onPlay(i.jobId) }, onRemove = { confirm = i }, onRetry = { offline.retry(i.jobId) }, modifier = Modifier.padding(horizontal = pad))
        }
    }
    confirm?.let { i ->
        TDialog(if (i.done) "Remove from this device?" else "Cancel this download?", { confirm = null }) {
            Text(listOfNotNull(i.title, i.subtitle).joinToString("  "), color = TColors.Muted2, fontSize = 14.sp)
            Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton(if (i.done) "Remove" else "Cancel download", { offline.remove(i.jobId); confirm = null }, primary = true)
                TButton("Keep", { confirm = null })
            }
        }
    }
}

@Composable
private fun DownloadRow(i: OfflineItem, onPlay: () -> Unit, onRemove: () -> Unit, onRetry: () -> Unit, modifier: Modifier = Modifier) {
    val tv = LocalIsTv.current
    val bg = Format.parseColor(i.bg, TColors.Surface2)
    val ink = Format.parseColor(i.ink, TColors.Text)
    Row(modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.width(54.dp).aspectRatio(2f / 3f).clip(RoundedCornerShape(8.dp)).background(bg), contentAlignment = Alignment.Center) {
            Text(i.title.take(1).uppercase(), color = ink, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = 22.sp)
            if (i.done && i.durationMs != null && i.positionMs > 0 && !i.played) ProgressBar((i.positionMs.toFloat() / i.durationMs).coerceIn(0f, 1f), Modifier.align(Alignment.BottomCenter), 3.dp)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(i.title, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            i.subtitle?.let { Text(it, color = TColors.Muted2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            val meta = listOfNotNull(OfflineLogic.label(i.quality), if (i.sizeBytes > 0) OfflineLogic.size(i.sizeBytes) else null, Format.runtime(i.durationMs), if (i.played) "Watched" else null).joinToString(" · ")
            Text(meta, color = TColors.Muted, fontSize = 12.sp)
            Text(OfflineLogic.status(i), color = if (i.phase == Phase.FAILED) Color(0xFFFF8A80) else if (i.done) LocalAccent.current else TColors.Muted2, fontSize = 12.sp)
            if (!i.done && i.phase != Phase.FAILED) ProgressBar(i.progress.toFloat().coerceIn(0f, 1f), Modifier.fillMaxWidth(), 4.dp)
        }
        Column(verticalArrangement = Arrangement.spacedBy(6.dp), horizontalAlignment = Alignment.End) {
            if (i.done) TButton("Play", onPlay, primary = true)
            if (i.phase == Phase.FAILED) TButton("Retry", onRetry)
            TButton(if (i.done) "Remove" else "Cancel", onRemove)
        }
    }
}

/** Quality choices with estimated sizes, for a movie or an episode. */
@Composable
fun DownloadDialog(durationMs: Long?, originalBytes: Long?, wifiOnly: Boolean, onPick: (String) -> Unit, onDismiss: () -> Unit) {
    val tv = LocalIsTv.current
    val first = remember { androidx.compose.ui.focus.FocusRequester() }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    TDialog("Download quality", onDismiss) {
        OfflineLogic.RUNGS.forEachIndexed { n, r ->
            val est = OfflineLogic.estimateBytes(r.id, durationMs, originalBytes)
            Column(
                Modifier.fillMaxWidth().then(if (n == 1) Modifier.focusRequester(first) else Modifier)
                    .tvClickable(10f, tv) { onPick(r.id); onDismiss() }
                    .clip(RoundedCornerShape(10.dp)).background(TColors.Fill).padding(12.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(r.label + (est?.let { "  ·  ~${OfflineLogic.size(it)}" } ?: ""), fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
                Text(r.hint, color = TColors.Muted, fontSize = 12.sp)
            }
        }
        Text(if (wifiOnly) "Downloads wait for Wi-Fi. Change this in Settings." else "Downloads may use mobile data.", color = TColors.Muted, fontSize = 12.sp)
        TButton("Cancel", onDismiss)
    }
}

/** The button on a movie or episode: Download, the state of the download, or Downloaded. */
@Composable
fun DownloadAction(app: AppContainer, titleId: String, durationMs: Long?, positionMs: Long?, originalBytes: Long?, fileId: String? = null, compact: Boolean = false, onOpenDownloads: () -> Unit) {
    val index by app.offline.store.index.collectAsState()
    val settings by app.settings.collectAsState()
    val scope = rememberCoroutineScope()
    var ask by remember { mutableStateOf(false) }
    val item = index.items.firstOrNull { it.titleId == titleId && it.phase != Phase.FAILED }
    val label = when {
        item == null -> if (compact) "Download" else "Download"
        item.done -> "Downloaded"
        else -> OfflineLogic.status(item)
    }
    if (compact) {
        SmallPill(label, item?.done == true) { if (item == null) ask = true else onOpenDownloads() }
    } else {
        TIconButton(
            if (item?.done == true) TIcon.Check else TIcon.Download,
            if (item == null) "Download" else label,
            { if (item == null) ask = true else onOpenDownloads() },
            selected = item != null,
        )
    }
    // On a TV the Downloads page is a few clicks away: say here when a download can't start (full disk, no server).
    val tv = LocalIsTv.current
    var failed by remember { mutableStateOf<String?>(null) }
    failed?.let { msg ->
        TDialog("Can't download this", { failed = null }) {
            Text(msg, color = TColors.Muted2, fontSize = 14.sp)
            TButton("OK", { failed = null }, primary = true)
        }
    }
    if (ask) DownloadDialog(durationMs, originalBytes, settings?.downloadWifiOnly != false, onPick = { q -> scope.launch { app.offline.request(titleId, q, fileId, durationMs, positionMs); if (tv) failed = app.offline.lastError.value } }, onDismiss = { ask = false })
}

/** Plays a finished download from its local file with Media3: no network needed. */
@Composable
fun OfflinePlayerScreen(app: AppContainer, jobId: String, onExit: () -> Unit) {
    val offline = app.offline
    val item = offline.store.get(jobId)
    val file = item?.let { offline.store.fileOf(it) }
    if (item == null || file == null) {
        ErrorView("This download is no longer on the device.", onExit)
        return
    }
    val context = LocalContext.current
    val player = remember(jobId) {
        ExoPlayer.Builder(context).build().apply {
            val subs = item.subtitleFiles.map { s ->
                MediaItem.SubtitleConfiguration.Builder(android.net.Uri.fromFile(java.io.File(offline.store.dir, s.file)))
                    .setMimeType(MimeTypes.TEXT_VTT).setLanguage(s.language).setLabel(s.title ?: s.language ?: "Subtitles").build()
            }
            setMediaItem(MediaItem.Builder().setUri(android.net.Uri.fromFile(file)).setMediaId(jobId).setSubtitleConfigurations(subs).build(), if (item.played) 0L else item.positionMs)
            playWhenReady = true
            prepare()
        }
    }
    fun save() {
        val d = player.duration.takeIf { it > 0 } ?: item.durationMs
        offline.watched(item.titleId, player.currentPosition, d)
    }
    // remember where the viewer is every few seconds, and when leaving
    LaunchedEffect(player) { while (true) { delay(5000); if (player.isPlaying) save() } }
    DisposableEffect(player) {
        onDispose { save(); player.release() }
    }
    PipWhilePlaying(player, LocalIsTv.current)
    val inPip = LocalInPip.current
    BackHandler { onExit() }
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        AndroidView(
            factory = { ctx -> PlayerView(ctx).apply { this.player = player; useController = true; keepScreenOn = true } },
            update = { v -> v.useController = !inPip; if (inPip) v.hideController() },
            modifier = Modifier.fillMaxSize(),
        )
        if (!inPip) TButton("Back", onExit, Modifier.padding(12.dp).align(Alignment.TopStart))
    }
}
