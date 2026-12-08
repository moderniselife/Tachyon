@file:Suppress("UnsafeOptInUsageError")
@file:OptIn(androidx.media3.common.util.UnstableApi::class)

package dev.tachyon.android.ui

import android.app.Activity
import android.content.pm.ActivityInfo
import android.view.KeyEvent as AKeyEvent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import coil3.SingletonImageLoader
import coil3.request.ImageRequest
import coil3.request.SuccessResult
import coil3.request.allowHardware
import coil3.toBitmap
import dev.tachyon.android.data.*
import dev.tachyon.android.util.Format
import dev.tachyon.android.util.TrackLabels
import dev.tachyon.android.util.Urls
import dev.tachyon.android.util.Versions
import kotlinx.coroutines.delay

@Composable
fun PlayerScreen(vm: PlayerVm, onExit: () -> Unit) {
    when (val s = vm.session) {
        is Load.Loading -> Box(Modifier.fillMaxSize().background(Color.Black)) { Spinner() }
        is Load.Err -> Box(Modifier.fillMaxSize().background(Color.Black)) {
            Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Text(s.message, color = TColors.Muted2)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) { TButton("Try again", { vm.load(vm.currentId) }, primary = true); TButton("Back", onExit) }
            }
        }
        is Load.Ok -> key(s.value.id) { PlayerContent(vm, s.value, onExit) }
    }
}

private data class MenuOption(val label: String, val selected: Boolean, val onSelect: () -> Unit)

private enum class Skip { None, Intro, Credits }

private enum class Menu { None, Audio, Subs, Version }

@Composable
private fun PlayerContent(vm: PlayerVm, session: PlaySession, onExit: () -> Unit) {
    val context = LocalContext.current
    val view = LocalView.current
    val media = LocalMedia.current
    val tv = LocalIsTv.current
    val accent = LocalAccent.current

    // ---- system UI: immersive, landscape on phones, keep screen on ----
    DisposableEffect(Unit) {
        val activity = context as? Activity
        val prevOrientation = activity?.requestedOrientation
        if (!tv) activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        val window = activity?.window
        val ctl = window?.let { WindowCompat.getInsetsController(it, view) }
        ctl?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        ctl?.hide(WindowInsetsCompat.Type.systemBars())
        view.keepScreenOn = true
        onDispose {
            view.keepScreenOn = false
            ctl?.show(WindowInsetsCompat.Type.systemBars())
            if (prevOrientation != null) activity.requestedOrientation = prevOrientation
        }
    }

    // ---- the player ----
    val player = remember {
        ExoPlayer.Builder(context, DefaultRenderersFactory(context).setEnableDecoderFallback(true)).build().apply {
            val src = session.playbackUrl
            val uri = Urls.media(media.base, src, media.token) ?: src
            val subs = session.subtitles.mapNotNull { t ->
                val u = Urls.media(media.base, t.url, media.token) ?: return@mapNotNull null
                // The server always serves text subtitles as WebVTT, whatever the source codec was.
                var flags = 0
                if (t.default) flags = flags or C.SELECTION_FLAG_DEFAULT
                if (t.forced) flags = flags or C.SELECTION_FLAG_FORCED
                MediaItem.SubtitleConfiguration.Builder(android.net.Uri.parse(u)).setMimeType(MimeTypes.TEXT_VTT)
                    .setId("sub-${t.index}").setLanguage(t.language).setLabel(subtitleLabel(t)).setSelectionFlags(flags).build()
            }
            val item = MediaItem.Builder().setUri(uri).setMediaId(session.id).setSubtitleConfigurations(subs).apply {
                if (session.isHls) setMimeType(MimeTypes.APPLICATION_M3U8)
                else if (session.mime.startsWith("video/")) setMimeType(session.mime)
            }.build()
            setMediaItem(item, PlaybackLogic.resumeAt(session.startMs, session.durationMs))
            playWhenReady = true
            prepare()
        }
    }

    var position by remember { mutableLongStateOf(0L) }
    var duration by remember { mutableLongStateOf(session.durationMs ?: 0L) }
    var playing by remember { mutableStateOf(false) }
    var buffering by remember { mutableStateOf(true) }
    var ended by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var tracks by remember { mutableStateOf(Tracks.EMPTY) }
    var controls by remember { mutableStateOf(true) }
    var lastInteraction by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var menu by remember { mutableStateOf(Menu.None) }
    var countdown by remember { mutableIntStateOf(-1) }
    var nextDismissed by remember { mutableStateOf(false) }

    fun poke() { lastInteraction = System.currentTimeMillis(); controls = true }
    fun stopAndLeave(after: () -> Unit) { vm.stop(session.id, player.currentPosition); after() }

    DisposableEffect(player) {
        val l = object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) { playing = isPlaying }
            override fun onPlaybackStateChanged(state: Int) {
                buffering = state == Player.STATE_BUFFERING
                ended = state == Player.STATE_ENDED
                if (state == Player.STATE_READY && player.duration > 0) duration = player.duration
            }
            override fun onTracksChanged(t: Tracks) { tracks = t }
            override fun onPlayerError(e: PlaybackException) { error = e.localizedMessage ?: "Playback failed (${e.errorCodeName})" }
        }
        player.addListener(l)
        onDispose {
            // Final position goes to the server even when the screen is torn down.
            vm.stop(session.id, player.currentPosition)
            player.removeListener(l)
            player.release()
        }
    }

    // position poll + auto-hide
    LaunchedEffect(player) {
        while (true) {
            position = player.currentPosition
            if (player.duration > 0) duration = player.duration
            if (controls && playing && menu == Menu.None && System.currentTimeMillis() - lastInteraction > 4000) controls = false
            delay(250)
        }
    }
    // progress every 10 s
    LaunchedEffect(player) {
        while (true) {
            delay(PlaybackLogic.PROGRESS_INTERVAL_MS)
            vm.report(session.id, player.currentPosition, !player.isPlaying)
        }
    }
    // pause also reports immediately so other devices see it
    LaunchedEffect(playing) { if (!playing && position > 0 && !ended) vm.report(session.id, player.currentPosition, true) }

    val next = vm.nextCard
    val markers = session.markers
    val promptNext = next != null && !nextDismissed && (ended || MarkerLogic.promptNext(markers, position, duration, true))
    val skip = when {
        MarkerLogic.introActive(markers, position) -> Skip.Intro
        next == null && MarkerLogic.creditsActive(markers, position, duration) -> Skip.Credits
        else -> Skip.None
    }
    fun playNext() { stopAndLeave { vm.advance() } }
    LaunchedEffect(ended, next?.id) {
        if (ended && next != null && !nextDismissed) {
            for (i in PlaybackLogic.COUNTDOWN_SECONDS downTo 1) { countdown = i; delay(1000) }
            countdown = 0
            playNext()
        } else countdown = -1
    }
    LaunchedEffect(ended) { if (ended && next == null) onExit() }

    val rootFocus = remember { FocusRequester() }
    val playFocus = remember { FocusRequester() }
    val skipFocus = remember { FocusRequester() }
    LaunchedEffect(controls, menu, skip) {
        if (menu != Menu.None) return@LaunchedEffect
        runCatching { if (controls) playFocus.requestFocus() else if (skip != Skip.None) skipFocus.requestFocus() else rootFocus.requestFocus() }
    }

    fun seekBy(d: Long) { player.seekTo(PlaybackLogic.seek(player.currentPosition, d, duration)); position = player.currentPosition; poke() }
    fun togglePlay() { if (player.isPlaying) player.pause() else { if (ended) player.seekTo(0); player.play() }; poke() }

    BackHandler {
        when {
            menu != Menu.None -> menu = Menu.None
            tv && controls && playing -> controls = false
            else -> stopAndLeave(onExit)
        }
    }

    val title = session.title
    val heading = if (title.isEpisode) (title.showTitle ?: title.title) else title.title
    val subheading = if (title.isEpisode) listOfNotNull(title.code, title.title.takeIf { it != heading }).joinToString("  ") else null

    Box(
        Modifier.fillMaxSize().background(Color.Black).focusRequester(rootFocus).focusable()
            .onPreviewKeyEvent { e ->
                if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                when (e.key) {
                    Key.MediaPlayPause, Key.MediaPlay, Key.MediaPause -> { togglePlay(); true }
                    Key.MediaFastForward, Key.MediaStepForward -> { seekBy(30_000); true }
                    Key.MediaRewind, Key.MediaStepBackward -> { seekBy(-10_000); true }
                    else -> {
                        if (menu == Menu.None && !controls) when (e.key) {
                            Key.DirectionCenter, Key.Enter, Key.NumPadEnter -> { togglePlay(); true }
                            Key.DirectionLeft -> { seekBy(-10_000); true }
                            Key.DirectionRight -> { seekBy(10_000); true }
                            Key.DirectionUp, Key.DirectionDown -> { poke(); true }
                            else -> false
                        } else { lastInteraction = System.currentTimeMillis(); false }
                    }
                }
            }
            .pointerInput(Unit) { detectTapGestures(onTap = { if (controls && playing) controls = false else poke() }, onDoubleTap = { o -> seekBy(if (o.x < size.width / 2) -10_000 else 10_000) }) },
    ) {
        AndroidView(
            factory = { ctx ->
                PlayerView(ctx).apply {
                    useController = false
                    resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT
                    setShutterBackgroundColor(android.graphics.Color.BLACK)
                    this.player = player
                    isFocusable = false
                }
            },
            modifier = Modifier.fillMaxSize(),
        )

        if (buffering && error == null) Box(Modifier.fillMaxSize()) { Spinner() }

        error?.let { msg ->
            Column(Modifier.align(Alignment.Center).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Can't play this", fontFamily = SpaceGrotesk, fontWeight = FontWeight.SemiBold, fontSize = 20.sp)
                Text(msg, color = TColors.Muted2, fontSize = 14.sp, maxLines = 4, overflow = TextOverflow.Ellipsis)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TButton("Retry", { error = null; player.prepare(); player.play() }, primary = true)
                    TButton("Back", { stopAndLeave(onExit) })
                }
            }
        }

        // ---- controls ----
        if (controls && error == null) {
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color(0xB3000000), Color.Transparent, Color(0xCC000000)))))
            Column(Modifier.align(Alignment.TopStart).padding(horizontal = if (tv) 40.dp else 24.dp, vertical = 20.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(heading, fontFamily = SpaceGrotesk, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 22.sp else 20.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                subheading?.let { Text(it, color = TColors.Muted2, fontSize = 14.sp) }
            }
            Row(Modifier.align(Alignment.Center), horizontalArrangement = Arrangement.spacedBy(28.dp), verticalAlignment = Alignment.CenterVertically) {
                RoundControl("-10", { seekBy(-10_000) }, 56.dp)
                RoundControl(if (playing) "II" else ">", { togglePlay() }, 72.dp, Modifier.focusRequester(playFocus), primary = true)
                RoundControl("+10", { seekBy(10_000) }, 56.dp)
            }
            Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = if (tv) 40.dp else 24.dp, vertical = 18.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Scrubber(position, duration, accent, session.trickplay, onSeek = { p -> player.seekTo(p); position = p; poke() }, onNudge = { d -> seekBy(d) })
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text("${Format.clock(position)} / ${Format.clock(duration)}", color = TColors.Muted2, fontSize = 13.sp)
                    Spacer(Modifier.weight(1f))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (vm.hasPrevious) TButton("Previous", { stopAndLeave { vm.back() } })
                        TButton("Audio", { menu = Menu.Audio; poke() })
                        TButton("Subtitles", { menu = Menu.Subs; poke() })
                        if (session.versions.size > 1) TButton("Version", { menu = Menu.Version; poke() })
                        if (next != null) TButton("Next", { playNext() })
                    }
                }
            }
        }

        // ---- skip intro / skip credits ----
        if (skip != Skip.None && menu == Menu.None && error == null) {
            TButton(
                if (skip == Skip.Intro) "Skip intro" else "Skip credits",
                {
                    val target = if (skip == Skip.Intro) markers?.introEndMs else MarkerLogic.creditsSkipTarget(duration)
                    if (target != null) { player.seekTo(target); position = target }
                    poke()
                },
                Modifier.align(Alignment.BottomEnd).padding(end = 24.dp, bottom = if (controls) 110.dp else 32.dp).focusRequester(skipFocus),
                primary = true,
            )
        }

        // ---- next episode card ----
        if (promptNext && next != null && menu == Menu.None) {
            Column(
                Modifier.align(Alignment.BottomEnd).padding(end = 24.dp, bottom = if (controls) 110.dp else 32.dp).width(280.dp)
                    .clip(RoundedCornerShape(14.dp)).background(TColors.Surface.copy(alpha = 0.95f)).padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(if (countdown > 0) "Next in $countdown" else if (vm.inQueue) "Up next in queue" else "Next episode", color = accent, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                Text(listOfNotNull(next.code, next.title).joinToString("  "), fontFamily = SpaceGrotesk, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TButton(if (vm.inQueue) "Play next" else "Next episode", { playNext() }, primary = true, modifier = if (skip == Skip.None) Modifier.focusRequester(skipFocus) else Modifier)
                    TButton("Dismiss", { nextDismissed = true; countdown = -1 })
                }
            }
        }

        // ---- track menus ----
        if (menu != Menu.None) {
            val opts = remember(tracks, menu, session.id, vm.audioIndex, vm.subtitleIndex, session.fileId) {
                if (menu == Menu.Subs) subtitleOptions(player, tracks, session, vm) else if (menu == Menu.Version) versionOptions(session, vm, position) else audioOptions(player, tracks, session, vm, position)
            }
            Box(Modifier.fillMaxSize().background(Color(0x99000000)).pointerInput(Unit) { detectTapGestures { menu = Menu.None } }, contentAlignment = Alignment.CenterEnd) {
                Column(
                    Modifier.padding(24.dp).width(340.dp).heightIn(max = 360.dp).clip(RoundedCornerShape(16.dp)).background(TColors.Surface).padding(12.dp)
                        .pointerInput(Unit) { detectTapGestures { } },
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(when (menu) { Menu.Subs -> "Subtitles"; Menu.Version -> "Version"; else -> "Audio" }, style = androidx.compose.material3.MaterialTheme.typography.titleMedium, modifier = Modifier.padding(8.dp))
                    val first = remember { FocusRequester() }
                    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        items(opts.size) { i ->
                            val o = opts[i]
                            Row(
                                Modifier.fillMaxWidth().then(if (o.selected || (i == 0 && opts.none { it.selected })) Modifier.focusRequester(first) else Modifier)
                                    .tvClickable(10f, tv) { menu = Menu.None; o.onSelect(); poke() }
                                    .clip(RoundedCornerShape(10.dp)).background(if (o.selected) accent.copy(alpha = 0.2f) else TColors.Fill).padding(horizontal = 12.dp, vertical = 10.dp),
                                horizontalArrangement = Arrangement.SpaceBetween,
                            ) {
                                Text(o.label, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                                if (o.selected) Text("On", color = accent, fontSize = 12.sp)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun RoundControl(label: String, onClick: () -> Unit, size: androidx.compose.ui.unit.Dp, modifier: Modifier = Modifier, primary: Boolean = false) {
    val tv = LocalIsTv.current
    Box(
        modifier.size(size).tvClickable(size.value, tv, onClick).clip(CircleShape).background(if (primary) TColors.Text else Color(0x33FFFFFF)),
        contentAlignment = Alignment.Center,
    ) { Text(label, color = if (primary) TColors.Ground else TColors.Text, fontWeight = FontWeight.Bold, fontSize = if (primary) 20.sp else 15.sp) }
}

/**
 * Touch scrub (tap/drag) and D-pad scrub (Left/Right while focused). While a scrub is pending the
 * trickplay thumbnail for that time floats above the bar; the seek is committed when the scrub settles.
 */
@Composable
private fun Scrubber(position: Long, duration: Long, accent: Color, trick: TrickplayManifest?, onSeek: (Long) -> Unit, onNudge: (Long) -> Unit) {
    val tv = LocalIsTv.current
    var width by remember { mutableIntStateOf(1) }
    var focused by remember { mutableStateOf(false) }
    var drag by remember { mutableStateOf<Float?>(null) }
    var pending by remember { mutableStateOf<Long?>(null) }
    LaunchedEffect(pending) { pending?.let { p -> delay(700); onSeek(p); pending = null } }
    val scrubMs: Long? = drag?.let { (it * duration).toLong() } ?: pending
    val frac = if (scrubMs != null && duration > 0) PlaybackLogic.fraction(scrubMs, duration) else PlaybackLogic.fraction(position, duration)
    val density = androidx.compose.ui.platform.LocalDensity.current
    Box(
        Modifier.fillMaxWidth().height(28.dp)
            .onSizeChanged { width = it.width.coerceAtLeast(1) }
            .onFocusChanged { focused = it.isFocused }
            .onPreviewKeyEvent { e ->
                if (e.type == KeyEventType.KeyDown && focused) when (e.key) {
                    Key.DirectionLeft -> { pending = PlaybackLogic.seek(pending ?: position, -10_000, duration); true }
                    Key.DirectionRight -> { pending = PlaybackLogic.seek(pending ?: position, 10_000, duration); true }
                    Key.DirectionCenter, Key.Enter -> { pending?.let { p -> onSeek(p); pending = null }; true }
                    else -> false
                } else false
            }
            .focusable()
            .pointerInput(duration) {
                detectTapGestures { o -> if (duration > 0) onSeek((o.x / size.width * duration).toLong().coerceIn(0, duration)) }
            }
            .pointerInput(duration) {
                detectHorizontalDragGestures(
                    onDragStart = { o -> drag = (o.x / size.width).coerceIn(0f, 1f) },
                    onDragEnd = { drag?.let { if (duration > 0) onSeek((it * duration).toLong()) }; drag = null },
                    onDragCancel = { drag = null },
                ) { change, _ -> drag = (change.position.x / size.width).coerceIn(0f, 1f) }
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        val h = if (focused) 8.dp else 4.dp
        Box(Modifier.fillMaxWidth().height(h).clip(CircleShape).background(Color(0x40FFFFFF)))
        Box(Modifier.fillMaxWidth(frac).height(h).clip(CircleShape).background(accent))
        val thumb = if (focused || scrubMs != null) 18.dp else 12.dp
        Box(Modifier.offset(x = with(density) { (width * frac).toDp() - thumb / 2 }).size(thumb).clip(CircleShape).background(TColors.Text))
        if (scrubMs != null) {
            val previewW = 160.dp
            val tile = trick?.let { TrickplayLogic.tile(it, scrubMs) }
            val previewH = if (trick != null && trick.tileWidth > 0) previewW * trick.tileHeight / trick.tileWidth else 0.dp
            val x = with(density) { (width * frac).toDp() - previewW / 2 }.coerceIn(0.dp, with(density) { width.toDp() } - previewW)
            Column(
                Modifier.offset(x = x, y = -(previewH + 34.dp)).width(previewW),
                horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (trick != null && tile != null) TrickThumb(trick, tile, Modifier.size(previewW, previewH))
                Text(Format.clock(scrubMs), fontWeight = FontWeight.SemiBold, fontSize = 13.sp, modifier = Modifier.clip(RoundedCornerShape(6.dp)).background(Color(0xCC000000)).padding(horizontal = 8.dp, vertical = 2.dp))
            }
        }
    }
    if (tv && focused && pending == null) Text("Left / Right to seek 10 s", color = TColors.Dim, fontSize = 11.sp)
}

/** One tile cut from a trickplay sheet; sheets are fetched once through Coil and kept for the session. */
@Composable
private fun TrickThumb(m: TrickplayManifest, tile: TrickTile, modifier: Modifier) {
    val ctx = LocalContext.current
    val media = LocalMedia.current
    val sheets = remember(m.sheetUrl) { mutableStateMapOf<Int, androidx.compose.ui.graphics.ImageBitmap>() }
    LaunchedEffect(tile.sheet, m.sheetUrl) {
        if (tile.sheet in sheets) return@LaunchedEffect
        val url = Urls.media(media.base, TrickplayLogic.sheetUrl(m, tile.sheet), media.token) ?: return@LaunchedEffect
        val res = SingletonImageLoader.get(ctx).execute(ImageRequest.Builder(ctx).data(url).allowHardware(false).build())
        (res as? SuccessResult)?.image?.toBitmap()?.let { sheets[tile.sheet] = it.asImageBitmap() }
    }
    val bmp = sheets[tile.sheet]
    androidx.compose.foundation.Canvas(modifier.clip(RoundedCornerShape(6.dp)).background(Color(0xFF111111))) {
        if (bmp != null) drawImage(bmp, srcOffset = IntOffset(tile.x, tile.y), srcSize = IntSize(tile.w, tile.h), dstSize = IntSize(size.width.toInt(), size.height.toInt()))
    }
}

private fun subtitleLabel(t: SubtitleTrack): String {
    val lang = TrackLabels.label(t.language, null, null, null, "")
    val extras = listOfNotNull(t.title?.takeIf { it.isNotBlank() && !it.equals(lang, true) }, if (t.forced && t.title?.contains("forced", true) != true) "Forced" else null)
    return (listOf(lang.ifBlank { "Subtitle ${t.index}" }) + extras).joinToString(" · ")
}

private fun trackLabel(t: PlayTrack, fallback: String): String =
    TrackLabels.label(t.language, t.title, null, null, fallback).let { l -> if (t.codec.isNotBlank()) "$l · ${t.codec.uppercase()}" else l }

/** Subtitles: Off, every text track ExoPlayer exposes (sideloaded WebVTT and embedded), then image tracks that need burn-in. */
private fun subtitleOptions(player: ExoPlayer, tracks: Tracks, session: PlaySession, vm: PlayerVm): List<MenuOption> {
    val out = mutableListOf<MenuOption>()
    var anySelected = false
    val groups = tracks.groups.filter { it.type == C.TRACK_TYPE_TEXT }
    val textOpts = mutableListOf<MenuOption>()
    groups.forEach { g ->
        for (i in 0 until g.length) {
            if (!g.isTrackSupported(i)) continue
            val f = g.getTrackFormat(i)
            val sel = g.isTrackSelected(i) && vm.subtitleIndex == null
            anySelected = anySelected || sel
            textOpts += MenuOption(TrackLabels.label(f.language, f.label, null, null, "Subtitle ${textOpts.size + 1}"), sel) {
                if (vm.subtitleIndex != null) vm.reload(subtitleIndex = null, startMs = player.currentPosition)
                player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
                    .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false).setOverrideForType(TrackSelectionOverride(g.mediaTrackGroup, i)).build()
            }
        }
    }
    out += MenuOption("Off", !anySelected && vm.subtitleIndex == null) {
        if (vm.subtitleIndex != null) vm.reload(subtitleIndex = null, startMs = player.currentPosition)
        player.trackSelectionParameters = player.trackSelectionParameters.buildUpon().setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true).build()
    }
    out += textOpts
    val textIdx = session.subtitles.map { it.index }.toSet()
    session.tracks.filter { it.type == "subtitle" && it.index !in textIdx }.forEach { t ->
        out += MenuOption(trackLabel(t, "Subtitle ${t.index}") + " (burned in)", vm.subtitleIndex == t.index) {
            vm.reload(subtitleIndex = t.index, startMs = player.currentPosition)
        }
    }
    return out
}

/** Audio: the file's tracks from the server (switching needs a new play call with audioIndex), else ExoPlayer's own. */
private fun audioOptions(player: ExoPlayer, tracks: Tracks, session: PlaySession, vm: PlayerVm, position: Long): List<MenuOption> {
    val audio = session.tracks.filter { it.type == "audio" }
    if (audio.size > 1 || (audio.isNotEmpty() && session.isHls)) {
        val current = vm.audioIndex ?: (audio.firstOrNull { it.default } ?: audio.first()).index
        return audio.mapIndexed { n, t -> MenuOption(trackLabel(t, "Track ${n + 1}"), t.index == current) { if (t.index != current) vm.reload(audioIndex = t.index, startMs = position) } }
    }
    val out = mutableListOf<MenuOption>()
    tracks.groups.filter { it.type == C.TRACK_TYPE_AUDIO }.forEach { g ->
        for (i in 0 until g.length) {
            if (!g.isTrackSupported(i)) continue
            val f = g.getTrackFormat(i)
            out += MenuOption(TrackLabels.label(f.language, f.label, f.sampleMimeType, f.channelCount, "Track ${out.size + 1}"), g.isTrackSelected(i)) {
                player.trackSelectionParameters = player.trackSelectionParameters.buildUpon().setOverrideForType(TrackSelectionOverride(g.mediaTrackGroup, i)).build()
            }
        }
    }
    return out
}

/** Versions grouped by edition (best first), as one flat list; choosing one restarts it at the current position. */
private fun versionOptions(session: PlaySession, vm: PlayerVm, position: Long): List<MenuOption> {
    val groups = Versions.groupByEdition(session.versions)
    val current = session.fileId ?: Versions.default(session.versions)?.fileId
    return groups.flatMap { g ->
        g.versions.map { v ->
            val label = if (groups.size > 1) "${g.name}: ${Versions.text(v)}" else Versions.text(v)
            MenuOption(label, v.fileId == current) { if (v.fileId != current) vm.switchVersion(v.fileId, position) }
        }
    }
}
