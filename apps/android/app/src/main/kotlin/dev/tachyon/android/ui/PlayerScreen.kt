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
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.PlaySession
import dev.tachyon.android.data.PlaybackLogic
import dev.tachyon.android.util.Format
import dev.tachyon.android.util.TrackLabels
import dev.tachyon.android.util.Urls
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

private data class TrackOption(val label: String, val group: Tracks.Group?, val index: Int, val selected: Boolean)

private enum class Menu { None, Audio, Subs }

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
            val src = session.hlsUrl ?: session.url
            val uri = Urls.media(media.base, src, media.token) ?: src
            val subs = session.subtitles.mapNotNull { s ->
                val u = Urls.media(media.base, s.url, media.token) ?: return@mapNotNull null
                val mime = s.mime ?: when (s.format?.lowercase()) {
                    "srt" -> MimeTypes.APPLICATION_SUBRIP
                    "vtt" -> MimeTypes.TEXT_VTT
                    "ass", "ssa" -> MimeTypes.TEXT_SSA
                    else -> MimeTypes.APPLICATION_SUBRIP
                }
                MediaItem.SubtitleConfiguration.Builder(android.net.Uri.parse(u)).setMimeType(mime).setLanguage(s.language).setLabel(s.title ?: s.language)
                    .setSelectionFlags(if (s.default) C.SELECTION_FLAG_DEFAULT else 0).build()
            }
            val item = MediaItem.Builder().setUri(uri).setMediaId(session.id).setSubtitleConfigurations(subs).apply {
                if (session.hlsUrl != null) setMimeType(MimeTypes.APPLICATION_M3U8)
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

    val next = session.next
    val promptNext = next != null && !nextDismissed && (ended || PlaybackLogic.shouldPromptNext(position, duration, true))
    fun playNext() { val n = next ?: return; stopAndLeave { vm.load(n.id) } }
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
    LaunchedEffect(controls, menu) {
        if (menu != Menu.None) return@LaunchedEffect
        runCatching { if (controls) playFocus.requestFocus() else rootFocus.requestFocus() }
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
                Scrubber(position, duration, accent, onSeek = { p -> player.seekTo(p); position = p; poke() }, onNudge = { d -> seekBy(d) })
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text("${Format.clock(position)} / ${Format.clock(duration)}", color = TColors.Muted2, fontSize = 13.sp)
                    Spacer(Modifier.weight(1f))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TButton("Audio", { menu = Menu.Audio; poke() })
                        TButton("Subtitles", { menu = Menu.Subs; poke() })
                        if (next != null) TButton("Next", { playNext() })
                    }
                }
            }
        }

        // ---- next episode card ----
        if (promptNext && next != null && menu == Menu.None) {
            Column(
                Modifier.align(Alignment.BottomEnd).padding(end = 24.dp, bottom = if (controls) 110.dp else 32.dp).width(280.dp)
                    .clip(RoundedCornerShape(14.dp)).background(TColors.Surface.copy(alpha = 0.95f)).padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(if (countdown > 0) "Next episode in $countdown" else "Up next", color = accent, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                Text(listOfNotNull(next.code, next.title).joinToString("  "), fontFamily = SpaceGrotesk, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TButton("Play now", { playNext() }, primary = true)
                    TButton("Dismiss", { nextDismissed = true; countdown = -1 })
                }
            }
        }

        // ---- track menus ----
        if (menu != Menu.None) {
            val opts = remember(tracks, menu) { trackOptions(tracks, menu == Menu.Subs) }
            Box(Modifier.fillMaxSize().background(Color(0x99000000)).pointerInput(Unit) { detectTapGestures { menu = Menu.None } }, contentAlignment = Alignment.CenterEnd) {
                Column(
                    Modifier.padding(24.dp).width(340.dp).heightIn(max = 360.dp).clip(RoundedCornerShape(16.dp)).background(TColors.Surface).padding(12.dp)
                        .pointerInput(Unit) { detectTapGestures { } },
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(if (menu == Menu.Subs) "Subtitles" else "Audio", style = androidx.compose.material3.MaterialTheme.typography.titleMedium, modifier = Modifier.padding(8.dp))
                    val first = remember { FocusRequester() }
                    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        items(opts.size) { i ->
                            val o = opts[i]
                            Row(
                                Modifier.fillMaxWidth().then(if (o.selected || (i == 0 && opts.none { it.selected })) Modifier.focusRequester(first) else Modifier)
                                    .tvClickable(10f, tv) {
                                        selectTrack(player, o, menu == Menu.Subs); menu = Menu.None; poke()
                                    }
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

/** Touch scrub (tap/drag) and D-pad scrub (Left/Right while focused). */
@Composable
private fun Scrubber(position: Long, duration: Long, accent: Color, onSeek: (Long) -> Unit, onNudge: (Long) -> Unit) {
    val tv = LocalIsTv.current
    var width by remember { mutableIntStateOf(1) }
    var focused by remember { mutableStateOf(false) }
    var drag by remember { mutableStateOf<Float?>(null) }
    val frac = drag ?: PlaybackLogic.fraction(position, duration)
    Box(
        Modifier.fillMaxWidth().height(28.dp)
            .onSizeChanged { width = it.width.coerceAtLeast(1) }
            .onFocusChanged { focused = it.isFocused }
            .onPreviewKeyEvent { e ->
                if (e.type == KeyEventType.KeyDown && focused) when (e.key) {
                    Key.DirectionLeft -> { onNudge(-10_000); true }
                    Key.DirectionRight -> { onNudge(10_000); true }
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
        val thumb = if (focused || drag != null) 18.dp else 12.dp
        Box(Modifier.offset(x = with(androidx.compose.ui.platform.LocalDensity.current) { (width * frac).toDp() - thumb / 2 }).size(thumb).clip(CircleShape).background(TColors.Text))
    }
    if (tv && focused) Text("Left / Right to seek 10 s", color = TColors.Dim, fontSize = 11.sp)
}

private fun trackOptions(tracks: Tracks, subs: Boolean): List<TrackOption> {
    val type = if (subs) C.TRACK_TYPE_TEXT else C.TRACK_TYPE_AUDIO
    val out = mutableListOf<TrackOption>()
    var anySelected = false
    tracks.groups.filter { it.type == type }.forEach { g ->
        for (i in 0 until g.length) {
            if (!g.isTrackSupported(i)) continue
            val f = g.getTrackFormat(i)
            val sel = g.isTrackSelected(i)
            anySelected = anySelected || sel
            out += TrackOption(TrackLabels.label(f.language, f.label, if (subs) f.sampleMimeType else f.sampleMimeType, f.channelCount.takeIf { !subs }, if (subs) "Subtitle ${out.size + 1}" else "Track ${out.size + 1}"), g, i, sel)
        }
    }
    if (subs) out.add(0, TrackOption("Off", null, -1, !anySelected))
    return out
}

private fun selectTrack(player: ExoPlayer, o: TrackOption, subs: Boolean) {
    val b = player.trackSelectionParameters.buildUpon()
    if (subs) {
        if (o.group == null) b.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        else b.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false).setOverrideForType(TrackSelectionOverride(o.group.mediaTrackGroup, o.index))
    } else if (o.group != null) {
        b.setOverrideForType(TrackSelectionOverride(o.group.mediaTrackGroup, o.index))
    }
    player.trackSelectionParameters = b.build()
}
