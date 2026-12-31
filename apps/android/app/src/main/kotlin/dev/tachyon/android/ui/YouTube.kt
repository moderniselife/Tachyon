package dev.tachyon.android.ui

import android.app.Activity
import androidx.activity.compose.BackHandler
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import coil3.compose.AsyncImage
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import dev.tachyon.android.util.Urls
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// ---- view models ----

/** The YouTube section: home (Continue watching, Subscriptions, Recommended), a feed, or a search. */
class YouTubeVm(private val app: AppContainer) : ViewModel() {
    var status by mutableStateOf<YouTubeStatus?>(null); private set
    var home by mutableStateOf<Load<YouTubeHome>>(Load.Loading); private set
    var list by mutableStateOf<Load<List<YouTubeItem>>>(Load.Loading); private set
    /** null: home. */
    var feed by mutableStateOf<YouTubeFeed?>(null); private set
    var query by mutableStateOf(""); private set
    var problem by mutableStateOf<String?>(null); private set
    var busy by mutableStateOf(false); private set

    init { refresh() }

    fun refresh() {
        viewModelScope.launch {
            status = runCatching { app.api.youtubeStatus() }.getOrDefault(YouTubeStatus())
            load()
        }
    }

    private fun load() {
        if (status?.available != true) return
        viewModelScope.launch {
            when {
                query.isNotBlank() -> { list = Load.Loading; list = loading { app.api.youtubeSearch(query) } }
                feed != null -> { list = Load.Loading; list = loading { app.api.youtubeFeed(feed!!) } }
                else -> home = loading { app.api.youtubeHome() }
            }
        }
    }

    fun show(f: YouTubeFeed?) { feed = f; query = ""; load() }
    fun search(q: String) { query = q.trim(); load() }

    fun signIn(cookies: String, done: () -> Unit) = act({ app.api.youtubeSignIn(cookies) }, done)
    fun signOut() = act({ app.api.youtubeSignOut() })
    fun markWatched(on: Boolean) = act({ app.api.youtubeMarkWatched(on) })

    private fun act(op: suspend () -> YouTubeStatus, done: () -> Unit = {}) {
        busy = true
        problem = null
        viewModelScope.launch {
            runCatching { op() }
                .onSuccess { status = it; done(); load() }
                .onFailure { problem = it.message ?: "That didn't work." }
            busy = false
        }
    }
}

class YouTubeChannelVm(private val app: AppContainer, private val id: String) : ViewModel() {
    var page by mutableStateOf<Load<YouTubeChannelPage>>(Load.Loading); private set
    init { refresh() }
    fun refresh() { viewModelScope.launch { page = loading { app.api.youtubeChannel(id) } } }
}

class YouTubePlayerVm(private val app: AppContainer, val videoId: String, private val restart: Boolean) : ViewModel() {
    val slowClock = dev.tachyon.android.util.SlowStartClock()
    var play by mutableStateOf<Load<YouTubePlay>>(Load.Loading); private set
    /** Where the video was last seen playing, to carry on from after a server restart. */
    var lastPosS = 0.0
    /** The server went away (a restart or an update): "Tachyon is restarting", then the video
     *  starts again where it was. */
    var restarting by mutableStateOf(false); private set
    /** True while the server is only slow to answer (not restarting). */
    var serverSlow by mutableStateOf(false); private set
    var wasLive = false; private set
    private var waitJob: kotlinx.coroutines.Job? = null
    init { start() }
    fun start() {
        play = Load.Loading
        val from = lastPosS.takeIf { it > 0 }
        viewModelScope.launch {
            val r = loading { app.api.youtubePlay(videoId, restart && from == null, startS = from) }
            if (r is Load.Err) { val st = app.api.serverState(); if (st != dev.tachyon.android.util.ServerState.Up) { serverGone(st); return@launch } }
            if (r is Load.Ok) wasLive = r.value.live
            play = r
        }
    }
    fun serverGone(state: dev.tachyon.android.util.ServerState = dev.tachyon.android.util.ServerState.Down) {
        serverSlow = state == dev.tachyon.android.util.ServerState.Slow
        if (restarting) return
        restarting = true
        waitJob?.cancel()
        waitJob = viewModelScope.launch {
            while (true) {
                kotlinx.coroutines.delay(3000)
                val now = app.api.serverState()
                serverSlow = now == dev.tachyon.android.util.ServerState.Slow
                if (now == dev.tachyon.android.util.ServerState.Up) { restarting = false; start(); return@launch }
            }
        }
    }
    /** Something failed: if the server is gone, wait for it; else [orElse] (show the failure). */
    fun checkServer(orElse: () -> Unit) { viewModelScope.launch { val st = app.api.serverState(); if (st == dev.tachyon.android.util.ServerState.Up) orElse() else serverGone(st) } }
    fun stayAway() { waitJob?.cancel(); restarting = false }
    val noticeApi: dev.tachyon.android.data.ApiClient get() = app.api
    fun report(positionS: Double, durationS: Double?) {
        if (positionS > 0) lastPosS = positionS
        app.scope.launch {
            try { app.api.youtubeProgress(videoId, positionS, durationS) }
            catch (e: kotlinx.coroutines.CancellationException) { throw e }
            catch (e: ApiException) { if (e.isStreamStopped) streamStopped(e.message) }
            catch (_: Exception) { }
        }
    }
    /** An admin stopped this stream: the words to show until the viewer leaves. */
    var stoppedMessage by mutableStateOf<String?>(null); private set
    fun streamStopped(message: String?) { if (stoppedMessage == null) stoppedMessage = dev.tachyon.android.util.PlaybackErrors.stopped(message) }
    fun stop(session: String) { app.scope.launch { runCatching { app.api.youtubeStop(session) } } }
}

// ---- cards ----

@Composable
fun YouTubeCard(item: YouTubeItem, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val tv = LocalIsTv.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f).tvClickable(16f, tv, onClick).clip(RoundedCornerShape(16.dp)).background(TColors.Fill)) {
            // Straight from YouTube's image server (never through Urls.media: that adds the Tachyon token)
            AsyncImage(model = item.thumb, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize())
            val len = if (item.live) "LIVE" else YouTubeFormat.duration(item.duration)
            if (len != null) {
                Text(
                    len, color = Color.White, fontSize = 11.sp, fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.align(Alignment.BottomEnd).padding(6.dp).background(if (item.live) Color(0xFFD4252B) else Color(0xC8000000), RoundedCornerShape(5.dp)).padding(horizontal = 5.dp, vertical = 1.dp),
                )
            }
            if (item.progress > 0f) ProgressBar(item.progress, Modifier.align(Alignment.BottomCenter))
        }
        Text(item.title, color = TColors.Text, fontSize = if (tv) 14.sp else 14.sp, lineHeight = 18.sp, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (item.meta.isNotBlank()) Text(item.meta, color = TColors.Ink2, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

// ---- the section ----

@Composable
fun YouTubeScreen(vm: YouTubeVm, header: @Composable () -> Unit, onPlay: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val s = vm.status
    var text by remember { mutableStateOf(vm.query) }
    Column(Modifier.fillMaxSize()) {
    if (!tv) header()
    LazyVerticalGrid(
        columns = GridCells.Adaptive(if (tv) 260.dp else 300.dp), modifier = Modifier.fillMaxSize().holdSides(),
        contentPadding = PaddingValues(start = pad, end = pad, top = 0.dp, bottom = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        fun full(content: @Composable () -> Unit) = item(span = { GridItemSpan(maxLineSpan) }) { content() }
        full { ScreenTitle("YouTube") }
        if (s == null) { full { Box(Modifier.height(200.dp)) { Spinner() } }; return@LazyVerticalGrid }
        if (!s.available) {
            full {
                Column(Modifier.glass(RoundedCornerShape(20.dp), GlassWeight.Thick).padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (s.restricted) Text("YouTube isn't available on this profile.", color = TColors.Muted)
                    else {
                        Text("Sign in to YouTube to watch it here with your own subscriptions, Watch later and history.", color = TColors.Muted)
                        YouTubeSignInRows(vm)
                    }
                }
            }
            return@LazyVerticalGrid
        }
        full {
            TTextField(
                text, { text = it }, "Search YouTube",
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { vm.search(text) }),
            )
        }
        full {
            Row(Modifier.horizontalScroll(rememberScrollState()).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (vm.query.isNotBlank()) Chip("“${vm.query}” ✕", true) { text = ""; vm.show(null) }
                else {
                    Chip("Home", vm.feed == null) { vm.show(null) }
                    if (s.account != null) YouTubeFeed.entries.forEach { f -> Chip(f.label, vm.feed == f) { vm.show(f) } }
                }
            }
        }
        if (vm.query.isBlank() && vm.feed == null) {
            when (val h = vm.home) {
                is Load.Loading -> full { Box(Modifier.height(200.dp)) { Spinner() } }
                is Load.Err -> full { ErrorView(h.message, vm::refresh, Modifier.height(240.dp)) }
                is Load.Ok -> {
                    val d = h.value
                    if (d.`continue`.isNotEmpty()) {
                        full { Text("Continue watching", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 20.sp) }
                        full {
                            LazyRow(Modifier.holdSides(), horizontalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(FocusRoom)) {
                                items(d.`continue`, key = { it.id }) { YouTubeCard(it, { onPlay(it.id) }, Modifier.width(if (tv) 240.dp else 240.dp)) }
                            }
                        }
                    }
                    if (d.account != null) section("Subscriptions", d.subscriptions, 12, onPlay)
                    section("Recommended", d.recommended, 24, onPlay)
                }
            }
        } else {
            when (val l = vm.list) {
                is Load.Loading -> full { Box(Modifier.height(200.dp)) { Spinner() } }
                is Load.Err -> full { ErrorView(l.message, vm::refresh, Modifier.height(240.dp)) }
                is Load.Ok -> {
                    if (l.value.isEmpty()) full { Text(if (vm.query.isNotBlank()) "No YouTube videos found for “${vm.query}”." else "Nothing here yet.", color = TColors.Muted) }
                    items(l.value, key = { it.id }) { YouTubeCard(it, { onPlay(it.id) }) }
                }
            }
        }
    }
    }
}

private fun androidx.compose.foundation.lazy.grid.LazyGridScope.section(title: String, s: YouTubeSection, limit: Int, onPlay: (String) -> Unit) {
    fun full(content: @Composable () -> Unit) = item(span = { GridItemSpan(maxLineSpan) }) { content() }
    full { Text(title, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 20.sp) }
    when {
        s.error != null -> full { Text(s.error, color = Color(0xFFFF8A80), fontSize = 14.sp) }
        s.items.isEmpty() -> full { Text("Nothing here yet.", color = TColors.Muted, fontSize = 14.sp) }
        else -> items(s.items.take(limit), key = { "$title-${it.id}" }) { YouTubeCard(it, { onPlay(it.id) }) }
    }
}

@Composable
fun YouTubeChannelScreen(vm: YouTubeChannelVm, onPlay: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    LoadView(vm.page, vm::refresh) { p ->
        LazyVerticalGrid(
            columns = GridCells.Adaptive(if (tv) 260.dp else 300.dp), modifier = Modifier.fillMaxSize().holdSides(),
            contentPadding = PaddingValues(start = pad, end = pad, top = 16.dp, bottom = 32.dp),
            horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    p.channel?.avatar?.let { AsyncImage(model = it, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.size(64.dp).clip(CircleShape)) }
                    ScreenTitle(p.channel?.name ?: p.title ?: "Channel")
                }
            }
            items(p.items, key = { it.id }) { YouTubeCard(it, { onPlay(it.id) }) }
        }
    }
}

// ---- signing in ----

/** YouTube in Settings (and in the section before signing in). Phones and tablets paste the
 *  cookies; a TV points to a device that can. */
@Composable
fun YouTubeSignInRows(vm: YouTubeVm) {
    val tv = LocalIsTv.current
    val s = vm.status ?: return
    var text by remember { mutableStateOf("") }
    var replacing by remember { mutableStateOf(false) }
    val clipboard = LocalClipboardManager.current
    Text(
        when (s.account) {
            "profile" -> "Signed in to YouTube with your own account."
            "server" -> "Using this server's YouTube account. Sign in with your own to see your subscriptions and history."
            else -> "Not signed in to YouTube."
        },
        color = TColors.Muted, fontSize = 13.sp,
    )
    s.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
    if (s.signedIn && !replacing) {
        Row(Modifier.fillMaxWidth().focusGroup(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("Add what I watch here to my YouTube history", fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
            TButton(if (s.markWatched) "On" else "Off", { vm.markWatched(!s.markWatched) }, selected = s.markWatched)
        }
        Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (!tv) TButton("Replace cookies", { replacing = true })
            TButton("Sign out of YouTube", { vm.signOut() }, enabled = !vm.busy)
        }
    } else if (tv) {
        Text("To sign in, open Tachyon on your phone, computer or the web, go to Settings › YouTube and add your YouTube cookies.", color = TColors.Muted, fontSize = 13.sp)
        TButton("Check again", { vm.refresh() })
    } else {
        Text(
            "1. On a computer, open a private window, go to youtube.com and sign in (a spare Google account is safest: YouTube can flag accounts used this way).\n" +
                "2. Export the youtube.com cookies with a cookies.txt extension, or as JSON with Cookie-Editor.\n" +
                "3. Close the private window without signing out, copy the file's text and paste it here.",
            color = TColors.Muted, fontSize = 12.sp, lineHeight = 17.sp,
        )
        TTextField(text, { text = it }, "YouTube cookies", singleLine = false)
        Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton(if (vm.busy) "Checking with YouTube…" else "Sign in", { vm.signIn(text) { text = ""; replacing = false } }, primary = true, enabled = !vm.busy && text.isNotBlank())
            TButton("Paste", { clipboard.getText()?.text?.let { text = it } })
            if (replacing) TButton("Cancel", { replacing = false; text = "" })
        }
    }
    vm.problem?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
}

// ---- player ----

@Composable
fun YouTubePlayerScreen(vm: YouTubePlayerVm, onExit: () -> Unit) {
    vm.stoppedMessage?.let { msg -> StreamStopped(msg, onLeave = onExit); return }
    if (vm.restarting) {
        ServerRestarting((vm.lastPosS * 1000).toLong(), { vm.stayAway(); onExit() }, live = vm.wasLive, slow = vm.serverSlow, title = (vm.play as? Load.Ok)?.value?.video?.title)
        return
    }
    when (val s = vm.play) {
        is Load.Loading -> Box(Modifier.fillMaxSize().background(Color.Black)) {
            Spinner()
            Text("Getting the video from YouTube", color = TColors.Muted2, modifier = Modifier.align(Alignment.Center).padding(top = 90.dp))
            SlowStartNotice(true, false, vm.slowClock, Modifier.align(Alignment.Center).padding(top = 150.dp, start = 24.dp, end = 24.dp))
        }
        is Load.Err -> Box(Modifier.fillMaxSize().background(Color.Black)) {
            SideEffect { vm.slowClock.stop() }
            Column(Modifier.align(Alignment.Center).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Text(s.message, color = TColors.Muted2)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) { TButton("Try again", vm::start, primary = true); TButton("Back", onExit) }
            }
        }
        is Load.Ok -> key(s.value.id) { YouTubeContent(vm, s.value, onExit) }
    }
}

@Composable
private fun YouTubeContent(vm: YouTubePlayerVm, play: YouTubePlay, onExit: () -> Unit) {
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
    val durationS = play.durationMs?.let { it / 1000.0 }
    val player = remember {
        ExoPlayer.Builder(context, DefaultRenderersFactory(context).setEnableDecoderFallback(true)).build().apply {
            // The session id in the address is its credential: the token stays off YouTube's addresses.
            val uri = Urls.media(media.base, play.hlsUrl, media.token) ?: play.hlsUrl
            setMediaItem(
                MediaItem.Builder().setUri(uri).setMimeType(MimeTypes.APPLICATION_M3U8)
                    .setMediaMetadata(MediaMetadata.Builder().setTitle(play.video.title).setArtist(play.video.channel).build())
                    .build(),
            )
            playWhenReady = true; prepare()
        }
    }
    PipWhilePlaying(player, tv)
    var error by remember { mutableStateOf<String?>(null) }
    var controls by remember { mutableStateOf(true) }
    var started by remember { mutableStateOf(false) }
    LaunchedEffect(started) { if (started) vm.slowClock.stop() }
    fun report(ended: Boolean = false) {
        if (play.live) return
        val pos = if (ended) durationS ?: return else player.currentPosition / 1000.0
        if (pos > 0) vm.report(pos, durationS)
    }
    DisposableEffect(player) {
        val l = object : Player.Listener {
            override fun onPlayerError(e: PlaybackException) {
                if (!play.live && player.currentPosition > 0) vm.lastPosS = player.currentPosition / 1000.0
                val why = e.localizedMessage ?: "Playback failed"
                val http = generateSequence<Throwable>(e) { it.cause }.filterIsInstance<androidx.media3.datasource.HttpDataSource.InvalidResponseCodeException>().firstOrNull()
                val stopped = dev.tachyon.android.util.PlaybackErrors.stoppedFromResponse(http?.responseCode ?: 0, http?.responseBody)
                vm.checkServer { if (stopped != null) vm.streamStopped(stopped) else error = why }
            }
            override fun onIsPlayingChanged(isPlaying: Boolean) { if (!isPlaying) report() }
            override fun onPlaybackStateChanged(state: Int) {
                if (state == Player.STATE_READY) started = true
                if (state == Player.STATE_ENDED) report(ended = true)
            }
        }
        player.addListener(l)
        onDispose { report(); vm.stop(play.id); player.removeListener(l); player.release() }
    }
    LaunchedEffect(player) {
        var stuck = 0
        while (true) {
            delay(5_000)
            if (player.isPlaying && !play.live && player.currentPosition > 0) vm.lastPosS = player.currentPosition / 1000.0
            // stuck buffering for a while: maybe the server went away
            stuck = if (player.playbackState == Player.STATE_BUFFERING && vm.lastPosS > 0) stuck + 1 else 0
            if (stuck == 2) vm.checkServer { }
            if (player.isPlaying && (System.currentTimeMillis() / 5000) % 3 == 0L) report()
        }
    }
    val updateBanner = rememberUpdateBanner(vm.noticeApi)
    val ytRoot = remember { FocusRequester() }
    BackHandler { if (updateBanner.focused) { runCatching { ytRoot.requestFocus() } } else onExit() }
    Box(
        Modifier.fillMaxSize().background(Color.Black).focusRequester(ytRoot)
            // an update vote is open: Up lands on its choices (Back goes back to the video)
            .onPreviewKeyEvent { e -> e.type == KeyEventType.KeyDown && e.key == Key.DirectionUp && !updateBanner.focused && updateBanner.votable && runCatching { updateBanner.focus.requestFocus() }.isSuccess },
    ) {
        AndroidView(
            factory = { ctx ->
                PlayerView(ctx).apply {
                    useController = true
                    resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT
                    this.player = player
                    setShowNextButton(false); setShowPreviousButton(false)
                    setControllerVisibilityListener(PlayerView.ControllerVisibilityListener { v -> controls = v == android.view.View.VISIBLE })
                    if (tv) requestFocus()
                }
            },
            modifier = Modifier.fillMaxSize(),
        )
        if (controls && error == null) {
            Column(
                Modifier.align(Alignment.TopStart).fillMaxWidth().background(androidx.compose.ui.graphics.Brush.verticalGradient(listOf(Color(0xCC000000), Color.Transparent))).padding(horizontal = if (tv) 48.dp else 20.dp, vertical = 18.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(play.video.title, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 20.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                play.video.channel?.let { Text(it, color = TColors.Muted2, fontSize = 14.sp) }
            }
        }
        if (error == null) SlowStartNotice(!started, false, vm.slowClock, Modifier.align(Alignment.Center).padding(top = 80.dp, start = 24.dp, end = 24.dp))
        error?.let { msg ->
            Column(Modifier.align(Alignment.Center).padding(24.dp).background(Color(0xCC000000), RoundedCornerShape(20.dp)).padding(20.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Can't play this video", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 20.sp)
                Text(msg, color = TColors.Muted2, fontSize = 14.sp, maxLines = 4)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) { TButton("Retry", vm::start, primary = true); TButton("Back", onExit) }
            }
        }
        RestartNoticeBanner(vm.noticeApi, updateBanner)
    }
}
