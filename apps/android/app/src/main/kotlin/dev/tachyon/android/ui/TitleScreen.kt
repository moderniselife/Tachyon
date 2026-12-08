package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.data.TitleDetail
import dev.tachyon.android.data.TitleLogic
import dev.tachyon.android.data.Version
import dev.tachyon.android.util.Format
import dev.tachyon.android.util.Versions

@Composable
fun TitleScreen(app: dev.tachyon.android.AppContainer, vm: TitleVm, actions: TitleActionsVm, onPlay: (String, String?) -> Unit, onShuffle: (String) -> Unit, onDownloads: () -> Unit, onBack: () -> Unit) {
    LoadView(vm.detail, onRetry = { vm.refresh() }) { d ->
        LaunchedEffect(d) { actions.sync(d) }
        TitleBody(app, vm, actions, d, onPlay, onShuffle, onDownloads, onBack)
    }
}

@Composable
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
private fun TitleBody(app: dev.tachyon.android.AppContainer, vm: TitleVm, actions: TitleActionsVm, d: TitleDetail, onPlay: (String, String?) -> Unit, onShuffle: (String) -> Unit, onDownloads: () -> Unit, onBack: () -> Unit) {
    var picker by remember { mutableStateOf(false) }
    var versionPicker by remember { mutableStateOf(false) }
    var picked by remember(d.id) { mutableStateOf<String?>(null) }
    val multi = d.versions.size > 1
    val chosen = if (multi) Versions.resolve(d.versions, picked) else null
    // Only a version that is not the server's default needs to be sent.
    val pickedFile = chosen?.fileId?.takeIf { it != Versions.default(d.versions)?.fileId }
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val focus = remember { FocusRequester() }
    LaunchedEffect(d.id) { if (tv) runCatching { focus.requestFocus() } }
    val playTarget = d.next?.id ?: d.id.takeIf { d.kind == "movie" || d.kind == "episode" }
    val isMovie = d.kind == "movie" || d.kind == "episode"
    val watched = (d.progress ?: 0.0) >= 0.9

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 40.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        item {
            Box(Modifier.fillMaxWidth().height(if (tv) 230.dp else 230.dp)) {
                ArtBox(d.art, d.title, ArtKind.Backdrop, Modifier.matchParentSize(), corner = 0.dp, showTitleWhenEmpty = false) {
                    Box(Modifier.matchParentSize().background(Brush.verticalGradient(listOf(Color.Transparent, TColors.Ground))))
                }
                if (!tv) TButton("Back", onBack, Modifier.padding(12.dp).align(Alignment.TopStart))
            }
        }
        item {
            Column(Modifier.padding(horizontal = pad).offset(y = (-48).dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                BadgePill(d.badge)
                Text(d.title, fontFamily = SpaceGrotesk, fontWeight = FontWeight.Bold, fontSize = if (tv) 44.sp else 34.sp, lineHeight = if (tv) 46.sp else 36.sp, letterSpacing = (-1).sp)
                val meta = listOfNotNull(
                    d.year?.toString(), Format.runtime(d.runtimeMs),
                    d.seasonCount?.let { "$it season${if (it == 1) "" else "s"}" },
                    d.episodeCount?.let { "$it episodes" },
                    d.genres.take(3).joinToString(", ").takeIf { it.isNotBlank() },
                ).joinToString(" · ")
                if (meta.isNotBlank()) Text(meta, color = TColors.Muted, fontSize = 14.sp)
                if (d.tags.isNotEmpty()) LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    items(d.tags) { t -> Text(t, color = TColors.Muted2, fontSize = 12.sp, modifier = Modifier.clip(RoundedCornerShape(6.dp)).background(TColors.Fill).padding(horizontal = 8.dp, vertical = 4.dp)) }
                }
                d.overview?.let { Text(it, color = TColors.Muted2, fontSize = if (tv) 15.sp else 15.sp, lineHeight = 22.sp, maxLines = if (tv) 4 else 8, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 640.dp)) }
                if (d.readyCount != null && d.episodeCount != null && d.readyCount > 0) {
                    Text("${d.readyCount} ready to start instantly", color = LocalAccent.current, fontSize = 12.sp)
                }
                if (picker) PlaylistPicker(actions, onDismiss = { picker = false })
                if (versionPicker) VersionPicker(d.versions, chosen?.fileId, onPick = { picked = it }, onDismiss = { versionPicker = false })
                actions.message?.let { Text(it, color = LocalAccent.current, fontSize = 13.sp) }
                FlowRow(Modifier.focusGroup().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (playTarget != null && d.playable) {
                        TButton(TitleLogic.heroLabel(d.next, "Play"), { onPlay(playTarget, pickedFile) }, Modifier.focusRequester(focus), primary = true)
                    }
                    if (chosen != null) TButton("Version: ${chosen.label}", { versionPicker = true })
                    if (isMovie && d.playable) {
                        DownloadAction(app, d.id, d.runtimeMs, null, (chosen ?: Versions.default(d.versions))?.size, pickedFile, onOpenDownloads = onDownloads)
                    } else if (d.kind == "show" && d.next != null) {
                        DownloadAction(app, d.next.id, d.next.durationMs, d.next.positionMs, null, onOpenDownloads = onDownloads)
                    }
                    if (isMovie) TButton(if (watched) "Mark unwatched" else "Mark watched", { vm.toggleWatched(d.id, !watched) })
                    else TButton("Mark all watched", { vm.toggleWatched(d.id, true) })
                    val onList = actions.inWatchlist == true
                    TButton(if (onList) "On watchlist" else "Add to watchlist", { actions.toggleWatchlist() }, selected = onList)
                    TButton(if (actions.favorite == true) "Favourited" else "Favourite", { actions.toggleFavorite() }, selected = actions.favorite == true)
                    if (d.kind == "show") TButton("Shuffle", { onShuffle(d.id) })
                    TButton("Add to playlist", { actions.loadPlaylists(); actions.message = null; picker = true })
                }
            }
        }
        if (d.seasons.isNotEmpty()) item {
            LazyRow(Modifier.focusGroup().offset(y = (-32).dp), contentPadding = PaddingValues(horizontal = pad - 4.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items(d.seasons, key = { it.id }) { s -> Chip(s.title, vm.selectedSeason?.id == s.id) { vm.selectSeason(s) } }
            }
        }
        when (val eps = vm.episodes) {
            is Load.Loading -> if (d.seasons.isNotEmpty() || d.kind == "season") item { Box(Modifier.fillMaxWidth().height(120.dp)) { Spinner() } }
            is Load.Err -> item { Text(eps.message, color = TColors.Muted2, modifier = Modifier.padding(horizontal = pad)) }
            is Load.Ok -> items(eps.value, key = { it.id }) { ep ->
                EpisodeRow(ep, onPlay = { onPlay(ep.id, null) }, onToggle = { vm.toggleWatched(ep.id, !ep.watched) }, onDownload = { DownloadAction(app, ep.id, ep.durationMs, ep.positionMs, null, compact = true, onOpenDownloads = onDownloads) }, modifier = Modifier.padding(horizontal = pad).offset(y = (-32).dp))
            }
        }
    }
}

@Composable
fun EpisodeRow(ep: TitleCard, onPlay: () -> Unit, onToggle: () -> Unit, modifier: Modifier = Modifier, onDownload: (@Composable () -> Unit)? = null) {
    val tv = LocalIsTv.current
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).tvClickable(12f, tv, onPlay).clip(RoundedCornerShape(12.dp)).background(TColors.Surface).padding(8.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            ArtBox(ep.art, ep.code ?: ep.title, ArtKind.Thumb, Modifier.width(if (tv) 150.dp else 124.dp).aspectRatio(16f / 9f), corner = 8.dp, titleSize = 14) {
                ep.progress?.takeIf { it > 0 && !ep.watched }?.let { ProgressBar(it.toFloat(), Modifier.align(Alignment.BottomCenter), 3.dp) }
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(listOfNotNull(ep.code, ep.title).joinToString("  "), fontFamily = SpaceGrotesk, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val sub = listOfNotNull(Format.runtime(ep.durationMs), if (ep.ready) "Ready" else null, if (ep.watched) "Watched" else Format.left(ep.durationMs, ep.positionMs)).joinToString(" · ")
                if (sub.isNotBlank()) Text(sub, color = TColors.Muted, fontSize = 12.sp)
                ep.overview?.let { Text(it, color = TColors.Muted2, fontSize = 12.sp, lineHeight = 17.sp, maxLines = 2, overflow = TextOverflow.Ellipsis) }
            }
        }
        if (onDownload != null) onDownload()
        Text(
            if (ep.watched) "Watched" else "Mark",
            color = if (ep.watched) LocalAccent.current else TColors.Muted, fontSize = 12.sp,
            modifier = Modifier.tvClickable(999f, tv, onToggle).clip(RoundedCornerShape(999.dp)).background(TColors.Fill).padding(horizontal = 10.dp, vertical = 8.dp),
        )
    }
}

@Composable
private fun PlaylistPicker(actions: TitleActionsVm, onDismiss: () -> Unit) {
    var name by remember { mutableStateOf("") }
    TDialog("Add to playlist", onDismiss) {
        androidx.compose.foundation.lazy.LazyColumn(Modifier.heightIn(max = 220.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            items(actions.playlists, key = { it.id }) { p ->
                Text(p.name + "  ·  ${p.count}", fontSize = 14.sp, modifier = Modifier.fillMaxWidth().tvClickable(10f, LocalIsTv.current) { actions.addToPlaylist(p.id); onDismiss() }
                    .clip(RoundedCornerShape(10.dp)).background(TColors.Fill).padding(12.dp))
            }
        }
        TTextField(name, { name = it }, "New playlist")
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton("Create", { actions.createPlaylist(name); onDismiss() }, primary = true, enabled = name.isNotBlank())
            TButton("Cancel", onDismiss)
        }
    }
}

/** Versions of a movie or episode, grouped by edition. */
@Composable
private fun VersionPicker(versions: List<Version>, selected: String?, onPick: (String) -> Unit, onDismiss: () -> Unit) {
    val tv = LocalIsTv.current
    val groups = Versions.groupByEdition(versions)
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    TDialog("Version", onDismiss) {
        LazyColumn(Modifier.heightIn(max = 320.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            groups.forEach { g ->
                if (groups.size > 1) item(key = "g-${g.edition}") { Text(g.name, color = TColors.Muted, fontSize = 12.sp, modifier = Modifier.padding(top = 6.dp, start = 4.dp)) }
                items(g.versions, key = { it.fileId }) { v ->
                    val on = v.fileId == selected
                    Text(
                        Versions.text(v) + if (v.preferred) "  ·  default" else "",
                        fontSize = 14.sp,
                        modifier = Modifier.fillMaxWidth().then(if (on) Modifier.focusRequester(first) else Modifier)
                            .tvClickable(10f, tv) { onPick(v.fileId); onDismiss() }
                            .clip(RoundedCornerShape(10.dp)).background(if (on) LocalAccent.current.copy(alpha = 0.2f) else TColors.Fill).padding(12.dp),
                    )
                }
            }
        }
        TButton("Cancel", onDismiss)
    }
}
