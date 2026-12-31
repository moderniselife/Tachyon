@file:OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class, androidx.media3.common.util.UnstableApi::class)

package dev.tachyon.android.ui

import android.app.Activity
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.ui.draw.drawBehind
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.key.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import coil3.compose.AsyncImage
import dev.tachyon.android.data.*
import dev.tachyon.android.util.PlaybackErrors
import dev.tachyon.android.util.Urls
import kotlinx.coroutines.delay
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

private val timeFmt = DateTimeFormatter.ofPattern("h:mm a", Locale.getDefault())
private val dayFmt = DateTimeFormatter.ofPattern("EEE d MMM, h:mm a", Locale.getDefault())
private fun clock(ms: Long) = timeFmt.format(Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()))
private fun dayClock(ms: Long) = dayFmt.format(Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()))
private fun span(p: Programme): String = listOfNotNull(Iso.ms(p.start)?.let(::clock), Iso.ms(p.stop)?.let(::clock)).joinToString(" - ")

enum class LiveTab(val label: String) { Networks("Networks"), Guide("Guide"), Channels("Channels"), Recordings("Recordings") }

@Composable
fun LiveTvScreen(
    initial: LiveTab,
    networksVm: NetworksVm,
    channelsVm: ChannelsVm,
    guideVm: GuideVm,
    recordingsVm: RecordingsVm,
    onWatch: (String) -> Unit,
    onPlayRecording: (String) -> Unit,
    onOpenNetwork: (String) -> Unit,
) {
    var tab by rememberSaveable { mutableStateOf(initial) }
    val pad = screenPad()
    Column(Modifier.fillMaxSize().padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        val tv = LocalIsTv.current
        val tabs: @Composable () -> Unit = { LiveTab.entries.forEach { t -> Chip(t.label, tab == t) { tab = t } } }
        if (tv) Row(Modifier.padding(horizontal = pad).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            ScreenTitle("Live TV", Modifier.padding(end = 12.dp))
            tabs()
        } else {
            // four tabs do not fit beside the title on a phone: the title, then the tabs under it
            ScreenTitle("Live TV", Modifier.padding(horizontal = pad))
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = pad).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) { tabs() }
        }
        Box(Modifier.weight(1f)) {
            when (tab) {
                LiveTab.Networks -> NetworksTab(networksVm, channelsVm, onWatch, onOpenNetwork)
                LiveTab.Channels -> ChannelsTab(channelsVm, onWatch)
                LiveTab.Guide -> GuideTab(guideVm, onWatch)
                LiveTab.Recordings -> RecordingsTab(recordingsVm, onPlayRecording)
            }
        }
    }
}

@Composable
private fun ChannelLogo(c: Channel, modifier: Modifier = Modifier) {
    val media = LocalMedia.current
    val url = Urls.media(media.base, c.logo, media.token)
    Box(modifier.clip(RoundedCornerShape(8.dp)).background(TColors.Surface2), contentAlignment = Alignment.Center) {
        if (url != null) AsyncImage(url, null, Modifier.fillMaxSize().padding(4.dp))
        else Text(c.number, color = TColors.Muted2, fontWeight = FontWeight.Bold, fontSize = 13.sp)
    }
}

/** One channel: logo, number and name, what's on now and next. */
@Composable
fun ChannelCard(c: Channel, onWatch: (String) -> Unit, modifier: Modifier = Modifier) {
    val tv = LocalIsTv.current
    val now = System.currentTimeMillis()
    Row(
        modifier.tvClickable(12f, tv) { onWatch(c.id) }.clip(RoundedCornerShape(12.dp)).background(TColors.Surface).padding(10.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        ChannelLogo(c, Modifier.size(if (tv) 52.dp else 56.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                HealthDot(c.health)
                Text("${c.number}  ${c.name}" + (if (c.hd) "  HD" else "") + (c.region?.let { "  ·  $it" } ?: "") + (if (c.tunerName.isNotEmpty()) "  ·  ${c.tunerName}" else ""), fontWeight = FontWeight.SemiBold, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            c.now?.let { n ->
                Text("Now: ${n.title}", fontSize = 13.sp, color = TColors.Muted2, maxLines = 1, overflow = TextOverflow.Ellipsis)
                ProgressBar(GuideLayout.progress(n, now), Modifier.padding(vertical = 2.dp).clip(RoundedCornerShape(2.dp)), 3.dp)
            } ?: Text(c.tunerName.ifEmpty { "No guide data" }, fontSize = 13.sp, color = TColors.Dim)
            c.next?.let { n -> Text("Next: ${n.title}  ${Iso.ms(n.start)?.let(::clock) ?: ""}", fontSize = 12.sp, color = TColors.Muted, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        }
    }
}

@Composable
private fun ChannelsTab(vm: ChannelsVm, onWatch: (String) -> Unit) {
    val pad = screenPad()
    // keep now/next fresh while the list is open
    LaunchedEffect(Unit) { while (true) { delay(60_000); vm.refresh() } }
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        TTextField(vm.query, vm::onQuery, "Find a channel by name or number", Modifier.padding(horizontal = pad).widthIn(max = 640.dp))
        if (vm.networks.size > 1) {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = pad).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Chip("All", vm.network == null) { vm.chooseNetwork(null) }
                vm.networks.forEach { n -> Chip(n.name, vm.network == n.id) { vm.chooseNetwork(n.id) } }
            }
        }
        ChannelResults(vm, onWatch)
    }
}

/** The channels matching the search and network, a page at a time. */
@Composable
fun ChannelResults(vm: ChannelsVm, onWatch: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val focus = remember { FocusRequester() }
    LaunchedEffect(vm.state is Load.Ok) { if (tv) runCatching { focus.requestFocus() } }
    LoadView(vm.state, vm::refresh) { list ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            channelRows(vm, list, onWatch, tv, focus)
        }
    }
}

/** The rows of a channel list: a message when empty, each channel with its favourite pill, the next page near the end. */
fun androidx.compose.foundation.lazy.LazyListScope.channelRows(vm: ChannelsVm, list: List<Channel>, onWatch: (String) -> Unit, tv: Boolean, focus: FocusRequester?, pad: androidx.compose.ui.unit.Dp = 0.dp) {
    if (list.isEmpty()) item {
        Text(
            if (vm.query.isNotBlank()) "No channel matches \"${vm.query.trim()}\"." else "No channels yet. Add a tuner on your server.",
            color = TColors.Muted, modifier = Modifier.padding(horizontal = pad),
        )
    }
    itemsIndexed(list, key = { _, c -> c.id }) { i, c ->
        // near the end of what came: the next page
        if (i >= list.size - 10) LaunchedEffect(list.size) { vm.loadMore() }
        Row(Modifier.fillMaxWidth().padding(horizontal = pad), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            ChannelCard(c, onWatch, Modifier.weight(1f).then(if (i == 0 && focus != null) Modifier.focusRequester(focus) else Modifier))
            Text(if (c.favourite) "Fav" else "+Fav", color = if (c.favourite) LocalAccent.current else TColors.Muted, fontSize = 12.sp,
                modifier = Modifier.tvClickable(999f, tv) { vm.toggleFavourite(c) }.clip(RoundedCornerShape(999.dp)).background(TColors.Fill).padding(horizontal = 10.dp, vertical = 8.dp))
        }
    }
    if (vm.loadingMore) item { Spinner(Modifier.height(80.dp)) }
}

// ---- guide grid ----

private val LABEL_W = 112.dp
private val ROW_H = 58.dp

@Composable
private fun GuideTab(vm: GuideVm, onWatch: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    var selected by remember { mutableStateOf<Pair<Channel, Programme>?>(null) }
    selected?.let { (ch, p) -> ProgrammeDialog(ch, p, vm, onWatch) { selected = null } }
    val chs = vm.channels
    val g = vm.guide
    when {
        chs is Load.Err -> ErrorView(chs.message, vm::refresh)
        g is Load.Err -> ErrorView(g.message, vm::refresh)
        chs !is Load.Ok || g !is Load.Ok -> Spinner()
        else -> {
            val layout = vm.layout
            val byChannel = remember(g.value) { g.value.channels.associate { it.channelId to it.programmes } }
            val scroll = rememberScrollState()
            val density = LocalDensity.current
            val dpm = if (tv) 5f else 4f
            val l = remember(layout, dpm) { GuideLayout(layout.startMs, layout.endMs, dpm) }
            val now = System.currentTimeMillis()
            LaunchedEffect(l) { l.nowX(now)?.let { x -> scroll.scrollTo(with(density) { (x - 20f).coerceAtLeast(0f).dp.roundToPx() }) } }
            val first = remember { FocusRequester() }
            LaunchedEffect(Unit) { if (tv) runCatching { first.requestFocus() } }
            if (chs.value.isEmpty()) Text("No channels yet.", color = TColors.Muted, modifier = Modifier.padding(pad))
            LazyColumn(Modifier.fillMaxSize().padding(start = pad.coerceAtMost(24.dp))) {
                stickyHeader {
                    Row(Modifier.background(TColors.Ground)) {
                        Spacer(Modifier.width(LABEL_W))
                        Box(Modifier.horizontalScroll(scroll).width(l.totalWidth.dp).height(28.dp)) {
                            l.ticks().forEach { (t, x) -> Text(clock(t), color = TColors.Muted, fontSize = 12.sp, modifier = Modifier.offset(x = x.dp).padding(start = 4.dp, top = 6.dp)) }
                        }
                    }
                }
                itemsIndexed(chs.value, key = { _, c -> c.id }) { idx, ch ->
                    if (idx >= chs.value.size - 10) LaunchedEffect(chs.value.size) { vm.loadMore() }
                    val cells = remember(byChannel[ch.id], l) { l.cells(byChannel[ch.id].orEmpty()) }
                    Row(Modifier.fillMaxWidth().height(ROW_H).padding(vertical = 2.dp)) {
                        Row(
                            Modifier.width(LABEL_W - 4.dp).fillMaxHeight().tvClickable(8f, tv) { onWatch(ch.id) }.clip(RoundedCornerShape(8.dp)).background(TColors.Surface).padding(horizontal = 8.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Text(ch.number, color = LocalAccent.current, fontWeight = FontWeight.Bold, fontSize = 12.sp)
                            Text(ch.name, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        }
                        val accent = LocalAccent.current
                        Box(
                            Modifier.horizontalScroll(scroll).width(l.totalWidth.dp).fillMaxHeight().focusGroup().drawBehind {
                                l.nowX(now)?.let { x -> val px = x.dp.toPx(); drawLine(accent, Offset(px, 0f), Offset(px, size.height), strokeWidth = 2.dp.toPx()) }
                            },
                        ) {
                            cells.forEachIndexed { i, cell ->
                                val p = cell.programme
                                val airing = Iso.ms(p.start)?.let { it <= now } == true && Iso.ms(p.stop)?.let { it > now } == true
                                Column(
                                    Modifier.offset(x = cell.x.dp).width(cell.width.dp).fillMaxHeight()
                                        .then(if (ch.id == chs.value.first().id && i == 0) Modifier.focusRequester(first) else Modifier)
                                        .tvClickable(8f, tv) { selected = ch to p }
                                        .clip(RoundedCornerShape(8.dp)).background(if (airing) accent.copy(alpha = 0.18f) else TColors.Surface2).padding(horizontal = 8.dp, vertical = 6.dp),
                                    verticalArrangement = Arrangement.Center,
                                ) {
                                    Text((if (p.recordingId != null) "REC  " else "") + p.title, fontSize = 13.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(span(p), fontSize = 11.sp, color = TColors.Muted, maxLines = 1)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ProgrammeDialog(ch: Channel, p: Programme, vm: GuideVm, onWatch: (String) -> Unit, onDismiss: () -> Unit) {
    val now = System.currentTimeMillis()
    val airing = Iso.ms(p.start)?.let { it <= now } == true && Iso.ms(p.stop)?.let { it > now } == true
    TDialog(p.title, onDismiss) {
        Text("${ch.number} ${ch.name}  ·  ${Iso.ms(p.start)?.let(::dayClock) ?: ""} - ${Iso.ms(p.stop)?.let(::clock) ?: ""}", color = TColors.Muted, fontSize = 13.sp)
        listOfNotNull(p.episodeNum, p.subtitle).takeIf { it.isNotEmpty() }?.let { Text(it.joinToString("  "), color = TColors.Muted2, fontSize = 14.sp) }
        p.description?.let { Text(it, color = TColors.Muted2, fontSize = 13.sp, maxLines = 6, overflow = TextOverflow.Ellipsis) }
        p.recordingState?.let { Text("Recording: $it", color = LocalAccent.current, fontSize = 13.sp) }
        vm.message?.let { Text(it, color = LocalAccent.current, fontSize = 13.sp) }
        val first = remember { FocusRequester() }
        LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
        Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TButton(if (airing) "Watch live" else "Watch channel", { onDismiss(); onWatch(ch.id) }, Modifier.focusRequester(first), primary = true)
        }
        if (p.recordingId == null && Iso.ms(p.stop)?.let { it > now } == true) Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TButton("Record", { vm.record(p, false) })
            TButton("Record series", { vm.record(p, true) })
        }
        TButton("Close", onDismiss)
    }
}

// ---- recordings ----

@Composable
private fun RecordingsTab(vm: RecordingsVm, onPlay: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    LoadView(vm.recordings, vm::refresh) { list ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (list.isEmpty()) item { Text("No recordings. Pick a programme in the guide and choose Record or Record series.", color = TColors.Muted) }
            items(list, key = { it.id }) { r ->
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(
                        Modifier.weight(1f).then(if (r.state == "recorded" && r.titleId != null) Modifier.tvClickable(12f, tv) { onPlay(r.titleId) } else Modifier.focusable())
                            .clip(RoundedCornerShape(12.dp)).background(TColors.Surface).padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Text(listOfNotNull(r.title, r.episodeNum).joinToString("  "), fontWeight = FontWeight.SemiBold, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text("${r.channelName}  ·  ${Iso.ms(r.start)?.let(::dayClock) ?: ""}", color = TColors.Muted, fontSize = 12.sp)
                        val stateColor = when (r.state) { "recording" -> Color(0xFFFF6B6B); "conflict", "failed" -> Color(0xFFFFB454); "recorded" -> LocalAccent.current; else -> TColors.Muted2 }
                        Text(r.state.replaceFirstChar { it.uppercase() } + (r.detail?.let { " - $it" } ?: "") + if (r.state == "recorded" && r.titleId != null) "  ·  tap to play" else "", color = stateColor, fontSize = 12.sp)
                    }
                    Text(if (r.state == "recorded") "Delete" else "Cancel", color = TColors.Muted, fontSize = 12.sp,
                        modifier = Modifier.tvClickable(999f, tv) { vm.delete(r) }.clip(RoundedCornerShape(999.dp)).background(TColors.Fill).padding(horizontal = 10.dp, vertical = 8.dp))
                }
            }
            if (vm.rules.isNotEmpty()) {
                item { Text("Series rules", style = androidx.compose.material3.MaterialTheme.typography.headlineMedium, modifier = Modifier.padding(top = 12.dp)) }
                items(vm.rules, key = { "rule-${it.id}" }) { r ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text((r.title ?: r.keyword ?: "Rule") + if (r.newOnly) "  (new only)" else "", Modifier.weight(1f).clip(RoundedCornerShape(12.dp)).background(TColors.Surface).padding(12.dp), fontSize = 14.sp)
                        Text("Remove", color = TColors.Muted, fontSize = 12.sp, modifier = Modifier.tvClickable(999f, tv) { vm.deleteRule(r) }.clip(RoundedCornerShape(999.dp)).background(TColors.Fill).padding(horizontal = 10.dp, vertical = 8.dp))
                    }
                }
            }
        }
    }
}

// ---- live player ----

@Composable
fun LivePlayerScreen(vm: LivePlayerVm, channels: List<Channel>, onExit: () -> Unit) {
    if (vm.restarting) {
        val name = (vm.session as? Load.Ok)?.value?.channel?.name ?: channels.firstOrNull { it.id == vm.channelId }?.name
        ServerRestarting(0L, { vm.stayAway(); onExit() }, live = true, title = name, slow = vm.serverSlow)
        return
    }
    vm.stoppedMessage?.let { msg -> StreamStopped(msg, onLeave = onExit); return }
    when (val s = vm.session) {
        is Load.Loading -> Box(Modifier.fillMaxSize().background(Color.Black)) {
            BackHandler { onExit() }
            // always a way out while it tunes
            Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Box(Modifier.size(56.dp)) { CircularProgressIndicator(color = LocalAccent.current, strokeWidth = 3.dp) }
                Text("Tuning in…", color = TColors.Muted2)
                SlowStartNotice(true, false, vm.slowClock, Modifier.padding(horizontal = 24.dp), 14.sp)
                Text("Some channels take up to 45 seconds to start.", color = TColors.Dim, fontSize = 12.sp)
                TButton("Cancel", onExit)
            }
        }
        is Load.Err -> Box(Modifier.fillMaxSize().background(Color.Black)) {
            SideEffect { vm.slowClock.stop() }
            Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Text(s.message, color = TColors.Muted2)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (PlaybackErrors.retryable(s.code)) TButton("Try again", { vm.start(vm.channelId) }, primary = true)
                    TButton("Back", onExit, primary = !PlaybackErrors.retryable(s.code))
                }
            }
        }
        is Load.Ok -> key(s.value.id) { LiveContent(vm, s.value, channels, onExit) }
    }
}

@Composable
private fun LiveContent(vm: LivePlayerVm, session: LivePlaySession, channels: List<Channel>, onExit: () -> Unit) {
    val context = LocalContext.current
    val view = LocalView.current
    val media = LocalMedia.current
    val tv = LocalIsTv.current
    DisposableEffect(Unit) {
        val activity = context as? Activity
        val ctl = activity?.window?.let { WindowCompat.getInsetsController(it, view) }
        ctl?.hide(WindowInsetsCompat.Type.systemBars())
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false; ctl?.show(WindowInsetsCompat.Type.systemBars()) }
    }
    val player = remember {
        ExoPlayer.Builder(context, DefaultRenderersFactory(context).setEnableDecoderFallback(true)).build().apply {
            val uri = Urls.media(media.base, session.hlsUrl, media.token) ?: session.hlsUrl
            setMediaItem(MediaItem.Builder().setUri(uri).setMimeType(MimeTypes.APPLICATION_M3U8).build())
            playWhenReady = true; prepare()
        }
    }
    PipWhilePlaying(player, tv)
    val inPip = LocalInPip.current
    var error by remember { mutableStateOf<String?>(null) }
    var buffering by remember { mutableStateOf(true) }
    var started by remember { mutableStateOf(false) }
    LaunchedEffect(started) { if (started) vm.slowClock.stop() }
    // started on the server but no picture arrives: say so after 25 s instead of a spinner forever
    LaunchedEffect(player) { delay(25_000); if (!started && error == null) error = PlaybackErrors.CHANNEL_UNAVAILABLE }
    var overlay by remember { mutableStateOf(true) }
    var last by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var partyOpen by remember { mutableStateOf(false) }
    DisposableEffect(player) {
        val l = object : Player.Listener {
            override fun onPlaybackStateChanged(state: Int) { buffering = state == Player.STATE_BUFFERING; if (state == Player.STATE_READY) started = true }
            override fun onPlayerError(e: PlaybackException) {
                val http = generateSequence<Throwable>(e) { it.cause }.filterIsInstance<androidx.media3.datasource.HttpDataSource.InvalidResponseCodeException>().firstOrNull()
                val stopped = PlaybackErrors.stoppedFromResponse(http?.responseCode ?: 0, http?.responseBody)
                // a stopped stream says so; any other failure is a channel that isn't giving us anything
                vm.checkServer { if (stopped != null) vm.streamStopped(stopped) else error = PlaybackErrors.CHANNEL_UNAVAILABLE }
            }
        }
        player.addListener(l)
        onDispose { vm.stop(session.id); player.removeListener(l); player.release() }
    }
    // stuck buffering after it had started: maybe the server went away
    LaunchedEffect(buffering, started) { if (buffering && started) { delay(10_000); vm.checkServer { } } }
    LaunchedEffect(overlay, last) { if (overlay) { delay(5000); if (System.currentTimeMillis() - last >= 4900) overlay = false } }
    val idx = channels.indexOfFirst { it.id == session.channel.id }
    fun zap(d: Int) {
        if (channels.isEmpty()) return
        val n = channels[((if (idx < 0) 0 else idx) + d).mod(channels.size)]
        vm.start(n.id)
    }
    val root = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { root.requestFocus() } }
    val updateBanner = rememberUpdateBanner(vm.noticeApi)
    BackHandler { if (updateBanner.focused) runCatching { root.requestFocus() } else if (overlay && tv) overlay = false else onExit() }
    Box(
        Modifier.fillMaxSize().background(Color.Black).focusRequester(root).focusable().onPreviewKeyEvent { e ->
            if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
            last = System.currentTimeMillis()
            when (e.key) {
                // an update vote is open: Up lands on its choices (Back comes back here)
                Key.DirectionUp -> if (!overlay && updateBanner.votable && !updateBanner.focused && runCatching { updateBanner.focus.requestFocus() }.isSuccess) true else { if (overlay) zap(-1) else overlay = true; true }
                Key.ChannelUp -> { if (overlay || e.key == Key.ChannelUp) zap(-1) else overlay = true; true }
                Key.ChannelDown, Key.DirectionDown -> { if (overlay || e.key == Key.ChannelDown) zap(1) else overlay = true; true }
                Key.DirectionCenter, Key.Enter, Key.NumPadEnter -> { overlay = !overlay; true }
                Key.MediaPlayPause -> { if (player.isPlaying) player.pause() else player.play(); true }
                else -> false
            }
        }.androidTap { overlay = !overlay; last = System.currentTimeMillis() },
    ) {
        AndroidView(factory = { ctx -> PlayerView(ctx).apply { useController = false; resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT; this.player = player; isFocusable = false } }, modifier = Modifier.fillMaxSize())
        if (buffering && error == null) SlowSourceSpinner(!started, vm.slowClock)
        error?.let { msg ->
            Column(Modifier.align(Alignment.Center).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Can't play this channel", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 20.sp)
                Text(msg, color = TColors.Muted2, fontSize = 14.sp, maxLines = 4)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) { TButton("Retry", { vm.start(session.channel.id) }, primary = true); TButton("Back", onExit) }
            }
        }
        if (overlay && error == null && !inPip) {
            Column(
                Modifier.align(Alignment.BottomStart).fillMaxWidth().background(androidx.compose.ui.graphics.Brush.verticalGradient(listOf(Color.Transparent, Color(0xDD000000)))).padding(horizontal = if (tv) 48.dp else 24.dp, vertical = 20.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text("${session.channel.number}  ${session.channel.name}", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 22.sp)
                session.now?.let { Text("${it.title}  ·  ${span(it)}", fontSize = 15.sp) }
                session.next?.let { Text("Next: ${it.title}  ${Iso.ms(it.start)?.let(::clock) ?: ""}", color = TColors.Muted2, fontSize = 13.sp) }
                if (session.method == "transcode") Text("Transcoding", color = TColors.Dim, fontSize = 11.sp)
                Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TButton("Channel -", { zap(-1) }); TButton("Channel +", { zap(1) })
                    TButton("Share", {
                        val url = media.base.trimEnd('/') + "/live/" + session.channel.id
                        val send = android.content.Intent(android.content.Intent.ACTION_SEND).setType("text/plain")
                            .putExtra(android.content.Intent.EXTRA_TEXT, "Watch ${session.channel.name} live on Tachyon: $url")
                        runCatching { context.startActivity(android.content.Intent.createChooser(send, "Share ${session.channel.name}")) }
                    })
                    TButton(vm.party?.let { p -> "Together · ${p.members.size}" } ?: "Watch together", { partyOpen = true })
                    TButton("Back", onExit)
                }
                if (tv) Text("Up / Down changes channel", color = TColors.Dim, fontSize = 11.sp)
            }
        }
        if (partyOpen) Box(Modifier.fillMaxSize().background(Color(0x99000000)), contentAlignment = Alignment.CenterEnd) {
            LivePartyPanel(vm, media.base) { partyOpen = false }
        }
        RestartNoticeBanner(vm.noticeApi, updateBanner)
    }
}

private fun Modifier.androidTap(onTap: () -> Unit): Modifier = this.pointerInput(Unit) { detectTapGestures { onTap() } }

/**
 * A channel's health: a tiny bar from red (never starts) to green (always does), with a dot where
 * this channel sits. Easier to read than a colour alone, the same width on every row, and an
 * empty grey bar for a channel not checked yet.
 */
@Composable
fun HealthDot(h: ChannelHealth?) {
    val tv = LocalIsTv.current
    val w = if (tv) 36.dp else 24.dp
    val barH = if (tv) 6.dp else 4.dp
    val dot = if (tv) 14.dp else 9.dp
    val checked = h != null && h.samples > 0
    Box(
        Modifier.width(w).height(dot).semantics { contentDescription = if (checked) h!!.text else "Not checked yet" },
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(
            Modifier.fillMaxWidth().height(barH).clip(RoundedCornerShape(50))
                .background(
                    if (checked) Brush.horizontalGradient(listOf(Color(0x99FF5A4E), Color(0x99E9C46A), Color(0x997BD8A4)))
                    else SolidColor(Color.White.copy(alpha = 0.16f)),
                ),
        )
        if (checked) {
            Box(
                Modifier.offset(x = w * h!!.position - dot / 2).size(dot).clip(CircleShape)
                    .background(Color(0xFF0B0C10)).padding(2.dp).clip(CircleShape).background(Color.hsv(h!!.hue, 0.72f, 0.85f)),
            )
        }
    }
}

/** Watch together on Live TV: start a party, invite friends, see who's here, leave. */
@Composable
private fun LivePartyPanel(vm: LivePlayerVm, serverBase: String, onClose: () -> Unit) {
    val context = LocalContext.current
    val p = vm.party
    val first = remember { FocusRequester() }
    LaunchedEffect(p?.code) { runCatching { first.requestFocus() } }
    BackHandler { onClose() }
    Column(
        Modifier.padding(24.dp).width(360.dp).background(Color(0xF014161E), RoundedCornerShape(24.dp)).padding(18.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (p == null) {
            Text("Watch together", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
            Text("Start a watch party and send the link to friends on this server. Everyone watches this channel together, and changing channel moves everyone.", color = TColors.Ink2, fontSize = 14.sp)
            vm.partyNote?.let { Text(it, fontSize = 14.sp) }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TButton("Start a watch party", vm::startParty, Modifier.focusRequester(first), primary = true)
                TButton("Close", onClose)
            }
        } else {
            Text("Watch party", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
            Text(p.code, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = 34.sp, letterSpacing = 6.sp,
                modifier = Modifier.semantics { contentDescription = "Code " + p.code.toList().joinToString(" ") })
            Text("Friends open the link, or choose Join a watch party (in My Stuff, or Browse on a TV) and type the code. Changing channel moves everyone.", color = TColors.Ink2, fontSize = 14.sp)
            p.members.forEach { m ->
                Text(m.name + (if (m.you) " (you)" else "") + (if (m.host) " · started it" else ""),
                    fontSize = 14.sp, modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(TColors.Fill).padding(horizontal = 10.dp, vertical = 6.dp))
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TButton("Invite", {
                    val url = serverBase.trimEnd('/') + "/party/" + p.code
                    val send = android.content.Intent(android.content.Intent.ACTION_SEND).setType("text/plain")
                        .putExtra(android.content.Intent.EXTRA_TEXT, "Watch ${p.title} live with me on Tachyon: $url (code ${p.code})")
                    runCatching { context.startActivity(android.content.Intent.createChooser(send, "Invite to watch together")) }
                }, Modifier.focusRequester(first), primary = true)
                TButton("Leave", { vm.leaveParty(); onClose() })
                TButton("Close", onClose)
            }
        }
    }
}
