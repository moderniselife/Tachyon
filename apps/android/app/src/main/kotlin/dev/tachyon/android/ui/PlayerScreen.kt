@file:Suppress("UnsafeOptInUsageError")
@file:OptIn(androidx.media3.common.util.UnstableApi::class)

package dev.tachyon.android.ui

import android.app.Activity
import android.content.pm.ActivityInfo
import android.view.KeyEvent as AKeyEvent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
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
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.animation.core.animateFloat
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import dev.tachyon.android.util.SleepChoice
import dev.tachyon.android.util.StillWatching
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
import dev.tachyon.android.util.PlaybackErrors
import dev.tachyon.android.util.SlowStart
import dev.tachyon.android.util.SlowStartClock
import dev.tachyon.android.util.SubtitleTiming
import dev.tachyon.android.util.TrackLabels
import dev.tachyon.android.util.Urls
import dev.tachyon.android.util.StreamRecovery
import dev.tachyon.android.util.Versions
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun PlayerScreen(vm: PlayerVm, onExit: () -> Unit, onMinimise: (() -> Unit)? = null) {
    // Over video there is no ambient art to blur, so glass uses its darker fallback fill.
    CompositionLocalProvider(LocalHaze provides null) { PlayerBody(vm, onExit, onMinimise) }
}

@Composable
private fun PlayerBody(vm: PlayerVm, onExit: () -> Unit, onMinimise: (() -> Unit)?) {
    vm.stoppedMessage?.let { msg -> StreamStopped(msg, onLeave = onExit); return }
    vm.restartingAt?.let { at -> ServerRestarting(at, onLeave = { vm.stayAway(); onExit() }); return }
    when (val s = vm.session) {
        is Load.Loading -> Box(Modifier.fillMaxSize().background(Color.Black)) { SlowSourceSpinner(true, vm.slowClock, resumed = vm.resumed) }
        is Load.Err -> Box(Modifier.fillMaxSize().background(Color.Black)) {
            SideEffect { vm.slowClock.stop() }
            Column(Modifier.align(Alignment.Center).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Text(s.message, color = TColors.Muted2)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (PlaybackErrors.retryable(s.code)) TButton("Try again", { vm.load(vm.currentId) }, primary = true)
                    TButton("Back", onExit, primary = !PlaybackErrors.retryable(s.code))
                }
            }
        }
        is Load.Ok -> key(s.value.id) { PlayerContent(vm, s.value, onExit, onMinimise) }
    }
}

private data class MenuOption(val label: String, val selected: Boolean, val keepOpen: Boolean = false, val onSelect: () -> Unit)

private enum class Skip { None, Intro, Credits }

internal enum class Menu { None, Audio, Subs, Version, Chapters, Cast, Find, Party, Dub, Connection, Stats, Quality, Sleep }

@Composable
private fun PlayerContent(vm: PlayerVm, session: PlaySession, onExit: () -> Unit, onMinimise: (() -> Unit)?) {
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
    // The stream and its WebVTT subtitles; `subOffsetMs` moves the cues (the server shifts them).
    fun mediaItem(subOffsetMs: Int): MediaItem {
        val src = session.playbackUrl
        val uri = Urls.media(media.base, src, media.token) ?: src
        val subs = session.subtitles.mapNotNull { t ->
            val base = Urls.media(media.base, t.url, media.token) ?: return@mapNotNull null
            val u = if (subOffsetMs == 0) base else base + (if ('?' in base) "&" else "?") + "offset=$subOffsetMs"
            // The server always serves text subtitles as WebVTT, whatever the source codec was.
            var flags = 0
            if (t.default) flags = flags or C.SELECTION_FLAG_DEFAULT
            if (t.forced) flags = flags or C.SELECTION_FLAG_FORCED
            MediaItem.SubtitleConfiguration.Builder(android.net.Uri.parse(u)).setMimeType(MimeTypes.TEXT_VTT)
                .setId("sub-${t.index}").setLanguage(t.language).setLabel(subtitleLabel(t)).setSelectionFlags(flags).build()
        }
        return MediaItem.Builder().setUri(uri).setMediaId(session.id).setSubtitleConfigurations(subs).apply {
            if (session.isHls) setMimeType(MimeTypes.APPLICATION_M3U8)
            else if (session.mime.startsWith("video/")) setMimeType(session.mime)
        }.build()
    }
    val player = remember {
      // the window kept it playing: the same player (and its session) carries on
      vm.hold.playerFor(session.id) {
        // A TV sends Dolby audio as-is to the TV or soundbar (passthrough), and passthrough can't
        // change speed: at any speed but normal, decode it here instead so faster / slower works.
        val decodeAudio = tv && vm.speed != 1f
        val renderers = object : DefaultRenderersFactory(context) {
            override fun buildAudioSink(ctx: android.content.Context, enableFloatOutput: Boolean, enableAudioTrackPlaybackParams: Boolean): androidx.media3.exoplayer.audio.AudioSink? =
                if (decodeAudio) {
                    @Suppress("DEPRECATION")
                    androidx.media3.exoplayer.audio.DefaultAudioSink.Builder(ctx)
                        .setAudioCapabilities(androidx.media3.exoplayer.audio.AudioCapabilities.DEFAULT_AUDIO_CAPABILITIES)
                        .build()
                } else super.buildAudioSink(ctx, enableFloatOutput, enableAudioTrackPlaybackParams)
        }.setEnableDecoderFallback(true)
        // Our own data source and buffer settings: a slow or flaky link is retried for longer before
        // giving up, and playback starts after 1.5 s of picture instead of the default 2.5 s.
        val http = androidx.media3.datasource.DefaultHttpDataSource.Factory()
            .setConnectTimeoutMs(10_000).setReadTimeoutMs(20_000).setAllowCrossProtocolRedirects(true)
        val sources = androidx.media3.exoplayer.source.DefaultMediaSourceFactory(context)
            .setDataSourceFactory(androidx.media3.datasource.DefaultDataSource.Factory(context, http))
            .setLoadErrorHandlingPolicy(dev.tachyon.android.util.SessionAwareLoadErrorPolicy(6))
        val load = androidx.media3.exoplayer.DefaultLoadControl.Builder()
            .setBufferDurationsMs(androidx.media3.exoplayer.DefaultLoadControl.DEFAULT_MIN_BUFFER_MS, androidx.media3.exoplayer.DefaultLoadControl.DEFAULT_MAX_BUFFER_MS, 1_500, 3_000)
            .build()
        ExoPlayer.Builder(context, renderers).setMediaSourceFactory(sources).setLoadControl(load).build().apply {
            val item = mediaItem(0)
            setMediaItem(item, PlaybackLogic.resumeAt(session.startMs, session.durationMs))
            setPlaybackSpeed(vm.speed)
            volume = LoudnessLogic.factor(session.loudness, vm.evenOutVolume)
            playWhenReady = true
            prepare()
        }
      }
    }

    // Subtitles out of step with the picture. For our own WebVTT tracks the cues are read once and
    // shown moved in the player's own subtitle view, so nudging never touches the stream (it used to
    // reload it, and the picture buffered on every press). Any other track: reload it moved.
    var subOffset by remember { mutableIntStateOf(0) }
    var shifted by remember { mutableStateOf<List<dev.tachyon.android.util.WebVtt.Cue>?>(null) }
    var shiftedLang by remember { mutableStateOf<String?>(null) }
    val playerView = remember { mutableStateOf<PlayerView?>(null) }
    val subScope = androidx.compose.runtime.rememberCoroutineScope()
    fun dropShift() {
        if (shifted == null) return
        shifted = null
        subOffset = 0
        playerView.value?.subtitleView?.setCues(emptyList())
    }
    fun nudgeSubtitles(by: Int) {
        val next = SubtitleTiming.nudge(subOffset, by)
        if (next == subOffset) return
        if (shifted != null) {
            subOffset = next
            if (next == 0) {
                // back in sync: the player's own subtitles again
                shifted = null
                playerView.value?.subtitleView?.setCues(emptyList())
                player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
                    .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false).setPreferredTextLanguage(shiftedLang).build()
            }
            return
        }
        val on = player.currentTracks.groups.firstOrNull { it.type == C.TRACK_TYPE_TEXT && it.isSelected }
            ?.let { g -> (0 until g.length).firstOrNull { g.isTrackSelected(it) }?.let { g.getTrackFormat(it) } }
        val track = on?.id?.let { id -> session.subtitles.firstOrNull { id.endsWith("sub-${it.index}") } }
        val url = track?.let { Urls.media(media.base, it.url, media.token) }
        if (url != null) {
            subOffset = next
            shiftedLang = on.language
            subScope.launch {
                val cues = runCatching {
                    kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { dev.tachyon.android.util.WebVtt.parse(java.net.URL(url).readText()) }
                }.getOrNull()
                if (cues.isNullOrEmpty() || subOffset == 0) return@launch
                shifted = cues
                player.trackSelectionParameters = player.trackSelectionParameters.buildUpon().setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true).build()
            }
            return
        }
        subOffset = next
        val chosen = player.currentTracks.groups.firstOrNull { it.type == C.TRACK_TYPE_TEXT && it.isSelected }
            ?.let { g -> (0 until g.length).firstOrNull { g.isTrackSelected(it) }?.let { g.getTrackFormat(it) } }
        val pos = player.currentPosition
        player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
            .clearOverridesOfType(C.TRACK_TYPE_TEXT).setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
            .setPreferredTextLanguage(chosen?.language).build()
        player.setMediaItem(mediaItem(next), pos)
        player.prepare()
    }

    // moved subtitles: the cue for (picture time − offset), into the player's own subtitle view
    LaunchedEffect(shifted, subOffset) {
        val cues = shifted ?: return@LaunchedEffect
        var shown: List<dev.tachyon.android.util.WebVtt.Cue>? = null
        while (true) {
            val now = dev.tachyon.android.util.WebVtt.at(cues, player.currentPosition - subOffset)
            if (now != shown) {
                shown = now
                playerView.value?.subtitleView?.setCues(now.map { androidx.media3.common.text.Cue.Builder().setText(it.text).build() })
            }
            delay(100)
        }
    }

    // swiping home while it plays shrinks it into Picture in Picture
    PipWhilePlaying(player, tv)
    // A quiet title (the server measured it below the target, with peak room to spare) is turned up
    // with a LoudnessEnhancer: the player's own volume cannot go above 100%.
    val boostMb = LoudnessLogic.boostMillibels(session.loudness, vm.evenOutVolume)
    if (boostMb > 0) {
        DisposableEffect(player, boostMb) {
            var fx: android.media.audiofx.LoudnessEnhancer? = null
            fun attach(id: Int) {
                runCatching { fx?.release() }
                fx = if (id == 0) null else runCatching {
                    android.media.audiofx.LoudnessEnhancer(id).also { it.setTargetGain(boostMb); it.enabled = true }
                }.getOrNull()
            }
            val l = object : Player.Listener {
                override fun onAudioSessionIdChanged(audioSessionId: Int) = attach(audioSessionId)
            }
            player.addListener(l)
            attach(player.audioSessionId)
            onDispose { player.removeListener(l); runCatching { fx?.release() } }
        }
    }
    // On a TV, leaving for another app lets that app take the hardware video decoder; holding on to ours
    // left a frozen picture on return. Let go when the app is left, and reopen at the same spot after.
    if (tv) {
        val lifecycle = androidx.compose.ui.platform.LocalLifecycleOwner.current.lifecycle
        DisposableEffect(player, lifecycle) {
            var resumeAt = -1L
            var wasPlaying = false
            val obs = androidx.lifecycle.LifecycleEventObserver { _, e ->
                when (e) {
                    androidx.lifecycle.Lifecycle.Event.ON_STOP -> if (player.playbackState != Player.STATE_IDLE) {
                        resumeAt = player.currentPosition
                        wasPlaying = player.playWhenReady
                        player.pause()
                        player.stop()
                    }
                    androidx.lifecycle.Lifecycle.Event.ON_START -> if (resumeAt >= 0) {
                        player.seekTo(resumeAt)
                        player.prepare()
                        player.playWhenReady = wasPlaying
                        resumeAt = -1
                    }
                    else -> {}
                }
            }
            lifecycle.addObserver(obs)
            onDispose { lifecycle.removeObserver(obs) }
        }
    }
    val inPip = LocalInPip.current

    var position by remember { mutableLongStateOf(player.currentPosition) }
    var duration by remember { mutableLongStateOf(session.durationMs ?: 0L) }
    var playing by remember { mutableStateOf(player.isPlaying) }
    var buffering by remember { mutableStateOf(player.playbackState != Player.STATE_READY && player.playbackState != Player.STATE_ENDED) }
    val errScope = androidx.compose.runtime.rememberCoroutineScope()
    // true once a picture has played: after that, buffering is a stall, not a slow start
    var started by remember { mutableStateOf(player.playbackState == Player.STATE_READY || player.playbackState == Player.STATE_ENDED) }
    // stuck loading mid-play for a while: if the server has gone, that's why
    LaunchedEffect(buffering) {
        if (!buffering || !player.playWhenReady || player.currentPosition <= 0) return@LaunchedEffect
        delay(10_000)
        if (!buffering) return@LaunchedEffect
        if (!vm.serverUp()) { vm.serverGone(player.currentPosition); return@LaunchedEffect }
        // a restart was announced and 10 s passed with nothing: the old session died with the server
        vm.resumeSession(player.currentPosition, false, dev.tachyon.android.util.ResumeAfterRestart.SILENCE_MS)?.let { vm.resumeError = it; return@LaunchedEffect }
        if (vm.resumed) return@LaunchedEffect
        // the server is fine but the stream stopped coming: after 25 s, open it again from here
        delay(15_000)
        // never during the first load: a slow source isn't a stall, and each reopen is another play session
        if (buffering && player.playWhenReady && dev.tachyon.android.util.ResumeWatch.arms(started, player.currentPosition)) vm.reopenAfterStall(player.currentPosition)
    }
    // play pressed after a pause and nothing starts (dead connections after a long pause): see ResumeWatch
    var wantsPlay by remember { mutableStateOf(player.playWhenReady) }
    LaunchedEffect(wantsPlay) {
        if (!wantsPlay || !dev.tachyon.android.util.ResumeWatch.arms(started, player.currentPosition) || player.isPlaying) return@LaunchedEffect
        val from = player.currentPosition
        var nudged = false
        var elapsed = 0
        while (elapsed < 40) {
            delay(1_000)
            elapsed++
            if (!player.playWhenReady) return@LaunchedEffect
            val moved = player.isPlaying && kotlin.math.abs(player.currentPosition - from) > 400
            when (dev.tachyon.android.util.ResumeWatch.next(elapsed, moved, nudged)) {
                dev.tachyon.android.util.ResumeWatch.Action.WAIT -> if (moved) return@LaunchedEffect
                dev.tachyon.android.util.ResumeWatch.Action.NUDGE -> {
                    nudged = true
                    player.prepare()
                    player.seekTo(player.currentPosition)
                }
                dev.tachyon.android.util.ResumeWatch.Action.REOPEN -> { vm.reopenAfterStall(player.currentPosition); return@LaunchedEffect }
            }
        }
    }
    var ended by remember { mutableStateOf(player.playbackState == Player.STATE_ENDED) }
    val stats = remember(player) { PlayerStatsCollector(player) }
    DisposableEffect(stats) { stats.attach(); onDispose { stats.detach() } }
    var error by remember { mutableStateOf(player.playerError?.let { it.localizedMessage ?: "Playback failed (${it.errorCodeName})" }) }
    LaunchedEffect(vm.resumeError) { vm.resumeError?.let { error = it } }
    LaunchedEffect(started) { if (started) vm.slowClock.stop() }
    var tracks by remember { mutableStateOf(player.currentTracks) }
    var controls by remember { mutableStateOf(true) }
    var lastInteraction by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var seekBurstAt by remember { mutableLongStateOf(0L) } // last Left/Right skip on a TV remote; 0 = not winding
    var menu by remember { mutableStateOf(Menu.None) }
    var countdown by remember { mutableIntStateOf(-1) }
    var nextDismissed by remember { mutableStateOf(false) }
    // "Are you still watching?" is waiting for an answer / playback was stopped by the sleep timer or an unanswered question
    var asking by remember { mutableStateOf(false) }
    var haltMessage by remember { mutableStateOf<String?>(null) }
    val overlayUp = asking || haltMessage != null
    val overlayFocus = remember { FocusRequester() }

    // ---- Google Cast (phone only, behind the "Show cast button" setting) ----
    val castEnabled = vm.showCast
    val cast = vm.cast
    val scope = rememberCoroutineScope()
    var castSession by remember { mutableStateOf<PlaySession?>(null) }
    var castTracks by remember { mutableStateOf<List<CastLogic.TextTrack>>(emptyList()) }
    var castActive by remember { mutableStateOf<Int?>(null) }
    var castError by remember { mutableStateOf<String?>(null) }
    var lastCastPos by remember { mutableLongStateOf(0L) }
    val casting = castSession != null

    fun curPos(): Long = if (castSession != null) lastCastPos else player.currentPosition
    fun poke() { lastInteraction = System.currentTimeMillis(); controls = true }
    var leaving by remember { mutableStateOf(false) }
    // once: Back can arrive both as a key and as the system's back gesture, and must not pop two screens
    fun stopAndLeave(after: () -> Unit) { if (leaving) return; leaving = true; vm.stop(session.id, curPos()); after() }
    // Pause, save the place and end the play session on the server (nothing keeps running); the screen says why and offers to carry on.
    fun haltPlayback(message: String) {
        if (overlayUp || leaving) return
        if (castSession != null) { if (cast.playing) cast.togglePlay() } else player.pause()
        vm.stop(session.id, curPos())
        vm.sleep.clear()
        asking = false
        haltMessage = message
    }
    fun seekTo(ms: Long) {
        if (castSession != null) { cast.seek(ms); lastCastPos = ms } else player.seekTo(ms)
        position = ms
    }

    var autoRetries by remember { mutableIntStateOf(0) }
    // what the server needs to judge the whole path: the stalls, the player's own line estimate and the buffer ahead
    val appContext = androidx.compose.ui.platform.LocalContext.current.applicationContext
    fun reportQuality() = vm.reportQuality(
        player.currentPosition,
        androidx.media3.exoplayer.upstream.DefaultBandwidthMeter.getSingletonInstance(appContext).bitrateEstimate / 1000,
        (player.bufferedPosition - player.currentPosition).coerceAtLeast(0),
    )
    // while playing, every 15 s: a line too slow for the original is noticed before the picture freezes
    LaunchedEffect(playing, started) { while (playing && started && castSession == null) { delay(15_000); reportQuality() } }
    // stuck for 10 s: tell the server now, without waiting for the picture to come back
    LaunchedEffect(buffering, started) { if (buffering && started && castSession == null) { delay(QualityLogic.SLOW_REPORT_MS); reportQuality() } }
    DisposableEffect(player) {
        // a freeze after a seek is the seek, not a stall
        var seekPending = false
        val l = object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) { playing = isPlaying }
            override fun onPlaybackStateChanged(state: Int) {
                buffering = state == Player.STATE_BUFFERING
                ended = state == Player.STATE_ENDED
                if (state == Player.STATE_READY && player.duration > 0) duration = player.duration
                if (state == Player.STATE_READY) { started = true; autoRetries = 0; vm.resumeDone() }
                // stalls, for the server to judge the whole path from the storage to this screen
                val now = System.currentTimeMillis()
                when {
                    state == Player.STATE_BUFFERING && started && player.playWhenReady && !seekPending && castSession == null -> vm.stalls.begin(now)
                    state == Player.STATE_READY -> { seekPending = false; if (vm.stalls.end(now) && castSession == null) reportQuality() }
                    state != Player.STATE_BUFFERING -> vm.stalls.cancel()
                }
            }
            override fun onTracksChanged(t: Tracks) { tracks = t }
            override fun onPlayerError(e: PlaybackException) {
                // the server refused the stream because an admin stopped it
                val http = generateSequence<Throwable>(e) { it.cause }.filterIsInstance<androidx.media3.datasource.HttpDataSource.InvalidResponseCodeException>().firstOrNull()
                PlaybackErrors.stoppedFromResponse(http?.responseCode ?: 0, http?.responseBody)?.let { vm.streamStopped(it); return }
                // the session is gone (the server restarted): a new one at the same place
                if (PlaybackErrors.sessionEndedFromResponse(http?.responseCode ?: 0, http?.responseBody)) {
                    vm.resumeSession(player.currentPosition, true, 0)?.let { error = it }
                    return
                }
                // a dropped connection: try again by itself (2, 4, then 8 s) before showing an error
                if (castSession == null && autoRetries < PlaybackErrors.AUTO_RETRIES && PlaybackErrors.worthRetrying(e.errorCode, http?.responseCode ?: 0)) {
                    autoRetries++
                    val wait = PlaybackErrors.retryDelayMs(autoRetries)
                    errScope.launch { delay(wait); player.prepare(); player.play() }
                    return
                }
                val msg = e.localizedMessage ?: "Playback failed (${e.errorCodeName})"
                val at = player.currentPosition
                // the server going away (a restart) isn't a broken stream: wait for it and carry on
                errScope.launch {
                    if (!vm.serverUp()) { vm.serverGone(at); return@launch }
                    // a version that won't open: once, move to another one by itself before showing an error
                    if (vm.failedVersion(session, retryWithOther = true, at)) return@launch
                    error = msg
                }
            }
            // watch together: the viewer's own play / pause / seek go to the party
            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                wantsPlay = playWhenReady
                if (!playWhenReady) vm.stalls.cancel()
                if (reason == Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST && castSession == null) vm.party.local(if (playWhenReady) "play" else "pause", playWhenReady, player.currentPosition)
            }
            override fun onPositionDiscontinuity(oldPosition: Player.PositionInfo, newPosition: Player.PositionInfo, reason: Int) {
                if (reason == Player.DISCONTINUITY_REASON_SEEK) { seekPending = true; vm.stalls.cancel() }
                if (reason == Player.DISCONTINUITY_REASON_SEEK && castSession == null) vm.party.local("seek", player.playWhenReady, newPosition.positionMs)
            }
        }
        player.addListener(l)
        vm.party.player = object : PartyPlayer {
            override fun ready() = player.playbackState == Player.STATE_READY || (player.playbackState == Player.STATE_BUFFERING && player.duration > 0)
            override fun positionMs() = player.currentPosition
            override fun paused() = !player.playWhenReady
            override fun buffering() = player.playbackState == Player.STATE_BUFFERING
            override fun seek(ms: Long) = player.seekTo(ms)
            override fun play() = player.play()
            override fun pause() = player.pause()
        }
        vm.party.resume()
        onDispose {
            // minimised: the window keeps this player going (and the party, session and progress with it)
            if (vm.hold.parked && vm.hold.player === player) { player.removeListener(l); return@onDispose }
            vm.party.player = null
            // Final position goes to the server even when the screen is torn down.
            val cs = castSession
            if (cs != null) vm.stop(cs.id, lastCastPos)
            vm.stop(session.id, if (cs != null) lastCastPos else player.currentPosition)
            player.removeListener(l)
            player.release()
            vm.hold.released(player)
        }
    }

    DisposableEffect(castEnabled) {
        if (castEnabled) cast.start()
        onDispose { if (castEnabled) cast.stop(endSession = castSession != null) }
    }

    fun startCast() {
        val origin = vm.serverUrl
        if (CastLogic.isLocalOrigin(origin)) {
            castError = "The Chromecast can't reach this server address. Use the server's network address instead of localhost."
            cast.disconnect(); return
        }
        val pos = player.currentPosition
        scope.launch {
            try {
                val cs = vm.castSession(pos, CastLogic.deviceSupportsUhd(cast.deviceModel))
                val tracks = CastLogic.tracks(cs.subtitles, origin)
                val poster = Urls.media(media.base, session.title.art.poster, media.token)
                val ok = cast.load(CastLogic.source(cs, origin, media.token), tracks, emptyList(), titleHeading(session), titleSubheading(session, vm.courseId != null), poster, pos)
                if (ok) { player.pause(); lastCastPos = pos; castActive = null; castTracks = tracks; castSession = cs } else cast.disconnect()
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Throwable) {
                castError = e.message ?: "Could not start casting."
                cast.disconnect()
            }
        }
    }
    fun endCast() {
        val cs = castSession ?: return
        val p = lastCastPos
        castSession = null; castTracks = emptyList(); castActive = null
        vm.stop(cs.id, p)
        player.seekTo(p); position = p; player.play()
    }
    LaunchedEffect(cast.connected, castEnabled) {
        if (!castEnabled) return@LaunchedEffect
        if (cast.connected && castSession == null) startCast() else if (!cast.connected && castSession != null) endCast()
    }

    // ---- AI dub: switched on the HLS audio group, no reload (a reload only when this play session does not list the dub yet) ----
    fun pickDub(lang: String, mix: String) {
        vm.dubHandled = session.id
        if (DubLogic.offers(session, lang)) {
            vm.chooseDub(lang, mix, null)
            if (selectDub(player, tracks, lang, mix)) vm.dubStart(session.id, lang, mix, player.currentPosition)
            else vm.dubNote = "That dub isn't ready to play yet. Try again in a moment."
        } else {
            vm.chooseDub(lang, mix, player.currentPosition, session.id)
        }
    }
    fun dubOff() {
        vm.dubHandled = session.id
        vm.dubStatus = null
        selectOriginalAudio(player)
    }
    // the dub the profile wants, picked as soon as the stream lists it
    LaunchedEffect(tracks, session.id, vm.dubAvailable, vm.dubPrefs) {
        if (vm.dubHandled == session.id || !vm.dubAvailable) return@LaunchedEffect
        val prefs = vm.dubPrefs ?: return@LaunchedEffect
        val lang = prefs.dubLanguage ?: return@LaunchedEffect
        if (!DubLogic.offers(session, lang)) {
            val from = vm.dubRequestedFrom
            if (from != null && from != session.id) {
                vm.dubNote = "Dubbing isn't available for this video."
                vm.dubRequestedFrom = null
                vm.dubHandled = session.id
            }
            return@LaunchedEffect
        }
        if (selectDub(player, tracks, lang, prefs.dubMix)) {
            vm.dubHandled = session.id
            vm.dubRequestedFrom = null
            vm.dubStart(session.id, lang, prefs.dubMix, player.currentPosition)
        }
    }
    // how far the dub is, while one is playing
    val dubPlaying = activeDub(tracks) != null
    LaunchedEffect(dubPlaying, session.id) {
        if (!dubPlaying) { vm.dubStatus = null; return@LaunchedEffect }
        while (true) {
            delay(if (vm.dubStatus?.state == "ready") 10_000 else 2_000)
            vm.refreshDubStatus(session.id)
        }
    }

    // a subtitle just downloaded: select it as soon as the restarted session exposes its tracks
    LaunchedEffect(tracks) {
        val want = vm.pendingSubtitle ?: return@LaunchedEffect
        for (g in tracks.groups) {
            if (g.type != C.TRACK_TYPE_TEXT) continue
            for (i in 0 until g.length) {
                if (g.getTrackFormat(i).id?.endsWith("sub-$want") == true) {
                    player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
                        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false).setOverrideForType(TrackSelectionOverride(g.mediaTrackGroup, i)).build()
                    vm.pendingSubtitle = null
                    return@LaunchedEffect
                }
            }
        }
    }

    // position poll + auto-hide
    LaunchedEffect(player) {
        while (true) {
            if (castSession != null) {
                lastCastPos = cast.position; position = lastCastPos; playing = cast.playing; ended = cast.ended
            } else position = player.currentPosition
            if (player.duration > 0) duration = player.duration
            if (controls && playing && menu == Menu.None && System.currentTimeMillis() - lastInteraction > 3000) controls = false
            delay(250)
        }
    }
    // progress every 10 s
    LaunchedEffect(player) {
        while (true) {
            delay(PlaybackLogic.PROGRESS_INTERVAL_MS)
            val cs = castSession
            if (haltMessage != null) continue
            if (cs != null) vm.report(cs.id, lastCastPos, !cast.playing) else vm.report(session.id, player.currentPosition, !player.isPlaying)
        }
    }
    // pause also reports immediately so other devices see it
    LaunchedEffect(playing) { if (!playing && position > 0 && !ended && castSession == null && haltMessage == null) vm.report(session.id, player.currentPosition, true) }

    val next = vm.nextCard
    val markers = session.markers
    val promptNext = next != null && !nextDismissed && (ended || MarkerLogic.promptNext(markers, position, duration, true))
    val rawSkip = when {
        MarkerLogic.introActive(markers, position) -> Skip.Intro
        next == null && MarkerLogic.creditsActive(markers, position, duration) -> Skip.Credits
        else -> Skip.None
    }
    // Back on a TV dismisses the Skip button; it stays gone until that intro or credits stretch is over
    var skipDismissed by remember { mutableStateOf<Skip?>(null) }
    LaunchedEffect(rawSkip) { if (rawSkip == Skip.None) skipDismissed = null }
    val skip = if (rawSkip == skipDismissed) Skip.None else rawSkip
    val nextShown = promptNext && next != null
    val promptAlone = PromptLogic.showsAlone(tv, inPip, menu != Menu.None, error != null, controls, skip != Skip.None, nextShown)
    fun playNext() { stopAndLeave { vm.advance() } }
    LaunchedEffect(ended, next?.id, haltMessage) {
        if (ended && next != null && !nextDismissed && haltMessage == null) {
            if (vm.sleep.stopsAtEnd()) { haltPlayback(SLEEP_ENDED); return@LaunchedEffect }
            for (i in PlaybackLogic.COUNTDOWN_SECONDS downTo 1) { countdown = i; delay(1000) }
            countdown = 0
            vm.syncWatch()
            if (vm.watch.shouldAsk()) asking = true
            else { vm.watch.autoplayStarted(); playNext() }
        } else countdown = -1
    }
    LaunchedEffect(ended) { if (ended && next == null) { if (vm.sleep.stopsAtEnd()) haltPlayback(SLEEP_ENDED) else onExit() } }
    // the sleep timer: checked every few seconds while playing
    LaunchedEffect(Unit) { while (true) { delay(5_000); if (vm.sleep.due() && !ended) haltPlayback(SLEEP_ENDED) } }
    // nobody answered "Are you still watching?" in a minute
    LaunchedEffect(asking) { if (asking) { delay(StillWatching.ANSWER_SECONDS * 1000L); if (asking) haltPlayback(NO_ANSWER) } }

    val rootFocus = remember { FocusRequester() }
    val playFocus = remember { FocusRequester() }
    val skipFocus = remember { FocusRequester() }
    var selectTaken by remember { mutableStateOf(false) } // a Select press the player itself handled is still down
    var rootFocused by remember { mutableStateOf(true) } // the player itself has focus, not a button on top of it
    val retryFocus = remember { FocusRequester() }
    LaunchedEffect(controls, menu, skip, nextShown, error != null, overlayUp) {
        // the error's buttons take the focus (Retry first) so the D-pad moves between them; on a TV a Skip or
        // Next episode prompt takes it too (one OK triggers it), and gives it back to the player when it is gone
        runCatching {
            if (overlayUp) { overlayFocus.requestFocus(); return@runCatching }
            when (PromptLogic.focusTarget(tv, menu != Menu.None, error != null, controls, skip != Skip.None, nextShown)) {
                PlayerFocus.Menu -> Unit
                PlayerFocus.Error -> retryFocus.requestFocus()
                PlayerFocus.Controls -> playFocus.requestFocus()
                PlayerFocus.Prompt -> skipFocus.requestFocus()
                PlayerFocus.Root -> rootFocus.requestFocus()
            }
        }
    }

    fun seekBy(d: Long) { seekTo(PlaybackLogic.seek(curPos(), d, duration)); poke() }
    fun togglePlay() {
        if (castSession != null) cast.togglePlay()
        else if (PlaybackLogic.pauseOnToggle(player.playWhenReady, player.isPlaying, ended)) player.pause() else { if (ended) player.seekTo(0); player.play() }
        poke()
    }

    // On a phone or tablet, leaving the player (Back) shrinks it into the floating window instead of stopping it.
    val canMinimise = !tv && onMinimise != null && !casting && error == null
    fun minimise() {
        // moved subtitles are this screen's own; hand the player's own back so the window shows the right ones
        if (shifted != null) { dropShift(); player.trackSelectionParameters = player.trackSelectionParameters.buildUpon().setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false).build() }
        vm.slowClock.stop() // the window shows no slow-start notice; a later full player counts afresh
        vm.hold.park()
        onMinimise?.invoke()
    }
    val updateBanner = rememberUpdateBanner(vm.noticeApi)
    // a restart was announced: from now on, silence from the player means the session may be gone
    LaunchedEffect(updateBanner.restartAt) { if (updateBanner.restartAt != null) vm.warned = true }
    fun back() { if (canMinimise) minimise() else stopAndLeave(onExit) }
    var topMoreOpen by remember { mutableStateOf(false) }
    val topMoreFocus = remember { FocusRequester() }
    LaunchedEffect(controls) { if (!controls) topMoreOpen = false }
    // One place for Back: the system's Back (gesture, button) and the remote's Back key (below) both come here
    fun handleBack() {
        vm.watch.interact()
        // the top bar's "More" list is open: Back closes it and puts focus back on More
        if (topMoreOpen && controls) { topMoreOpen = false; runCatching { topMoreFocus.requestFocus() }; return }
        if (asking) { stopAndLeave(onExit); return }
        if (haltMessage != null) { onExit(); return }
        when (BackLogic.step(menu != Menu.None, updateBanner.focused, promptAlone, tv, controls, playing)) {
            BackStep.CloseMenu -> menu = Menu.None
            // Back inside the update vote gives focus back to the player, it doesn't leave
            BackStep.LeaveUpdateVote -> runCatching { rootFocus.requestFocus() }
            // Back on the lone prompt dismisses it and hands the player back (it stays dismissed)
            BackStep.DismissPrompt -> if (skip != Skip.None) skipDismissed = skip else { nextDismissed = true; countdown = -1 }
            BackStep.HideControls -> controls = false
            BackStep.Leave -> back()
        }
    }
    BackHandler { handleBack() }

    val heading = titleHeading(session)
    val subheading = titleSubheading(session, vm.courseId != null)

    Box(
        Modifier.fillMaxSize().background(Color.Black).focusRequester(rootFocus).onFocusChanged { rootFocused = it.isFocused }.focusable()
            .onPreviewKeyEvent { e ->
                // A Select that paused from here moves focus to the Play button (the controls appear). Its repeats and
                // its release must not reach that button, which would count them as its own press and flip it back.
                val select = e.key == Key.DirectionCenter || e.key == Key.Enter || e.key == Key.NumPadEnter
                if (select && selectTaken) {
                    if (e.type == KeyEventType.KeyUp) selectTaken = false
                    return@onPreviewKeyEvent true
                }
                // The remote's Back is handled here, not left to travel up to the system's Back handler: with a button or
                // a menu row focused it was swallowed on the way, so Back did nothing and a menu could not be closed.
                if (error == null && (e.key == Key.Back || e.key == Key.Escape)) {
                    if (e.type == KeyEventType.KeyDown && e.nativeKeyEvent.repeatCount == 0) handleBack()
                    return@onPreviewKeyEvent true
                }
                if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                vm.watch.interact()
                // the question's and the sleep message's buttons need every key too
                if (overlayUp) return@onPreviewKeyEvent false
                // the error's buttons need every key (arrows move between them, OK presses one)
                if (error != null) {
                    // Back leaves straight away (the first Back used to only drop the focus from the buttons)
                    if (e.key == Key.Back || e.key == Key.Escape) { stopAndLeave(onExit); return@onPreviewKeyEvent true }
                    return@onPreviewKeyEvent false
                }
                // a held key repeats its KeyDown: only the first may pause or play, or it flips straight back
                val fresh = PlaybackLogic.isFreshPress(e.nativeKeyEvent.repeatCount)
                when (e.key) {
                    Key.MediaPlayPause, Key.MediaPlay, Key.MediaPause -> { if (fresh) togglePlay(); true }
                    Key.MediaNext -> { if (next != null && fresh) playNext(); next != null }
                    Key.MediaFastForward, Key.MediaStepForward -> { seekBy(30_000); true }
                    Key.MediaRewind, Key.MediaStepBackward -> { seekBy(-10_000); true }
                    else -> {
                        val now = System.currentTimeMillis()
                        val dir = when (e.key) { Key.DirectionLeft -> -1; Key.DirectionRight -> 1; else -> 0 }
                        if (promptAlone && !rootFocused && (e.key == Key.DirectionUp || e.key == Key.DirectionDown)) {
                            // the prompt is the only thing on screen: Up/Down bring the normal controls back (focus moves to them)
                            poke(); true
                        } else if (menu == Menu.None && dir != 0 && PlaybackLogic.keepSeeking(controls, seekBurstAt, now)) {
                            // winding back and forth: every Left/Right keeps skipping while the bar shows
                            seekBurstAt = now; seekBy(dir * 10_000L); true
                        } else {
                            if (dir == 0 || !controls) seekBurstAt = 0L
                            // with a button focused (Skip intro, Next episode) its own Select must reach it
                            if (menu == Menu.None && !controls && rootFocused) when (e.key) {
                                Key.DirectionCenter, Key.Enter, Key.NumPadEnter -> { if (fresh) { togglePlay(); selectTaken = true }; true }
                                Key.DirectionLeft -> { seekBurstAt = now; seekBy(-10_000); true }
                                Key.DirectionRight -> { seekBurstAt = now; seekBy(10_000); true }
                                // the Next episode card is showing: Up lands on it, one Select plays it
                                // an update vote is open: Up lands on its choices (Back comes back here)
                                Key.DirectionUp -> { if (updateBanner.votable && runCatching { updateBanner.focus.requestFocus() }.isSuccess) true else if (promptNext && next != null && skip == Skip.None && runCatching { skipFocus.requestFocus() }.isSuccess) true else { poke(); true } }
                                Key.DirectionDown -> { poke(); true }
                                else -> false
                            } else { lastInteraction = now; false }
                        }
                    }
                }
            }
            .pointerInput(Unit) { awaitEachGesture { awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial); vm.watch.interact() } }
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
                    playerView.value = this
                }
            },
            modifier = Modifier.fillMaxSize(),
        )

        if (buffering && error == null) Box(Modifier.fillMaxSize()) {
            SlowSourceSpinner(!started, vm.slowClock, SlowStart.isHeavy(session), vm.resumed)
            if (!started) StartStepLine(session.id, vm)
        }

        error?.let { msg ->
            val others = session.versions.size > 1
            val failedId = session.fileId ?: Versions.default(session.versions)?.fileId
            val canOther = others && vm.recovery.next(session.versions, failedId) != null
            Column(Modifier.align(Alignment.Center).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Can't play this", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 20.sp)
                Text(StreamRecovery.explain(others), fontSize = 15.sp, maxLines = 3, overflow = TextOverflow.Ellipsis, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                Text(msg, color = TColors.Muted2, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = androidx.compose.ui.text.style.TextAlign.Center, modifier = Modifier.widthIn(max = 720.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TButton("Retry", { error = null; player.prepare(); player.play() }, Modifier.focusRequester(retryFocus), primary = true)
                    if (canOther) TButton("Try another version", { vm.failedVersion(session, retryWithOther = false, player.currentPosition); error = null })
                    TButton("Back", { stopAndLeave(onExit) })
                }
            }
        }

        if (!inPip) castError?.let { msg ->
            Text(
                msg, color = TColors.Text, fontSize = 13.sp,
                modifier = Modifier.align(Alignment.TopCenter).padding(top = 16.dp, start = 24.dp, end = 24.dp).clip(RoundedCornerShape(10.dp)).background(Color(0xE6000000)).padding(12.dp)
                    .pointerInput(Unit) { detectTapGestures { castError = null } },
            )
            LaunchedEffect(msg) { delay(6000); castError = null }
        }
        if (casting) Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Text("Casting to ${cast.deviceName ?: "your Chromecast"}", color = TColors.Muted2, fontFamily = Display, fontSize = 18.sp)
        }

        // ---- controls ----
        androidx.compose.animation.AnimatedVisibility(
            controls && error == null && !inPip && !overlayUp, Modifier.fillMaxSize().focusProperties { canFocus = menu == Menu.None },
            enter = androidx.compose.animation.fadeIn(androidx.compose.animation.core.tween(200, easing = TEase)),
            exit = androidx.compose.animation.fadeOut(androidx.compose.animation.core.tween(200, easing = TEase)),
        ) {
          PlayerControls(
            tv, heading, subheading, session, castEnabled, casting, cast.deviceName, vm.hasPrevious, next != null,
            playing, position, duration, accent, playFocus,
            onBack = { back() }, onMenu = { menu = it; poke() }, onPrevious = { stopAndLeave { vm.back() } },
            onSeekBy = { seekBy(it) }, onSeekTo = { seekTo(it); poke() }, onTogglePlay = { togglePlay() }, onNext = { playNext() },
            qualityShown = session.quality != null && castSession == null,
            onOriginalQuality = if (session.quality?.automatic == true) ({ vm.chooseQuality("original", false, player.currentPosition); poke() }) else null,
            sleepLabel = vm.sleep.label(),
            moreOpen = topMoreOpen, onMoreOpen = { topMoreOpen = it }, moreFocus = topMoreFocus,
            partyLabel = vm.party.party?.let { p -> if (p.members.size > 1) "Together · ${p.members.size}" else "Party ${p.code}" } ?: "Watch together",
          )
        }

        // ---- skip intro / skip credits ----
        if (skip != Skip.None && menu == Menu.None && error == null && !inPip && !overlayUp) {
            TButton(
                if (skip == Skip.Intro) "Skip intro" else "Skip credits",
                {
                    val target = if (skip == Skip.Intro) markers?.introEndMs else MarkerLogic.creditsSkipTarget(duration)
                    if (target != null) seekTo(target)
                    if (!tv) poke() // on a TV the controls stay hidden, so the next OK pauses again
                },
                Modifier.align(Alignment.BottomEnd).padding(end = 24.dp, bottom = if (controls) 110.dp else 32.dp).focusRequester(skipFocus),
                primary = true,
            )
        }

        // ---- next episode card ----
        if (nextShown && next != null && menu == Menu.None && !inPip && !overlayUp) {
            Column(
                Modifier.align(Alignment.BottomEnd).padding(end = 24.dp, bottom = if (controls) 110.dp else 32.dp).width(280.dp)
                    .glass(RoundedCornerShape(24.dp), GlassWeight.Thick).padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(if (countdown > 0) "Next in $countdown" else if (vm.inQueue) "Up next in queue" else if (vm.courseId != null) "Next lesson" else "Next episode", color = accent, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                Text(listOfNotNull(next.code.takeIf { vm.courseId == null }, next.title).joinToString("  "), fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                next.note?.takeIf { it.isNotBlank() }?.let { Text(it, color = TColors.Text, fontSize = 12.sp, maxLines = 3, overflow = TextOverflow.Ellipsis) }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TButton(if (vm.inQueue) "Play next" else if (vm.courseId != null) "Next lesson" else "Next episode", { playNext() }, primary = true, modifier = if (skip == Skip.None) Modifier.focusRequester(skipFocus) else Modifier)
                    TButton("Dismiss", { nextDismissed = true; countdown = -1 })
                }
            }
        }

        // ---- "Are you still watching?" and the sleep timer's message ----
        if (!inPip && asking) {
            HaltPanel(
                "Are you still watching?", "The last ${vm.watch.autoplayed} episodes started by themselves. Playback stops in a minute if nobody answers.",
                "Keep watching", { asking = false; vm.watch.interact(); playNext() }, "Stop", { stopAndLeave(onExit) }, overlayFocus,
            )
        } else if (!inPip && haltMessage != null) {
            HaltPanel(
                haltMessage ?: "", null,
                if (ended) (if (next != null) "Play next episode" else null) else "Resume",
                {
                    vm.watch.interact()
                    if (ended) vm.advance() else vm.load(vm.currentId, startMs = position)
                },
                "Leave", { onExit() }, overlayFocus,
            )
        }

        // ---- track menus ----
        if (inPip) {
            // the window shows the picture only
        } else if (menu == Menu.Party) {
            Box(Modifier.fillMaxSize().background(Color(0x99000000)).pointerInput(Unit) { detectTapGestures { menu = Menu.None } }, contentAlignment = Alignment.CenterEnd) {
                PartyPanel(vm.party, LocalMedia.current.base, curPos = { curPos() }, playing = playing, onClose = { menu = Menu.None })
            }
        } else if (menu == Menu.Connection) {
            Box(Modifier.fillMaxSize().background(Color(0x99000000)).pointerInput(Unit) { detectTapGestures { menu = Menu.None } }, contentAlignment = Alignment.CenterEnd) {
                ConnectionPanel(vm.connection, session.title.id, onClose = { vm.connection.reset(); menu = Menu.None })
            }
        } else if (menu == Menu.Stats) {
            Box(Modifier.fillMaxSize().background(Color(0x66000000)).pointerInput(Unit) { detectTapGestures { menu = Menu.None } }, contentAlignment = Alignment.CenterEnd) {
                StatsPanel(session, stats, subtitle = { selectedSubtitleText(player.currentTracks) }, tv = tv, onClose = { menu = Menu.None })
            }
        } else if (menu == Menu.Find) {
            Box(Modifier.fillMaxSize().background(Color(0x99000000)).pointerInput(Unit) { detectTapGestures { menu = Menu.None } }, contentAlignment = Alignment.CenterEnd) {
                FindSubtitlesPanel(vm, session, position, onClose = { menu = Menu.None })
            }
        } else if (menu != Menu.None) {
            val opts = remember(tracks, menu, session.id, session.quality, vm.audioIndex, vm.subtitleIndex, session.fileId, casting, castActive, cast.routes, cast.connected, vm.subtitlesEnabled, subOffset, shifted, vm.dubStatus, vm.dubPrefs, vm.dubLanguages, vm.dubNote) {
                when (menu) {
                    Menu.Subs -> if (casting) castSubtitleOptions(castTracks, castActive, cast) { castActive = it } else subtitleOptions(player, tracks, session, vm, subOffset, ::nudgeSubtitles, onFind = { menu = Menu.Find }, shiftedLang = if (shifted != null) shiftedLang ?: "" else null, onDropShift = ::dropShift)
                    Menu.Version -> versionOptions(session, vm, position)
                    Menu.Chapters -> chapterOptions(session.chapters, position) { seekTo(it) }
                    Menu.Cast -> castOptions(cast)
                    Menu.Dub -> dubOptions(tracks, vm, ::pickDub, ::dubOff)
                    Menu.Quality -> qualityOptions(session, vm, player.currentPosition)
                    Menu.Sleep -> SleepChoice.values().map { c -> MenuOption(c.label.let { if (c == SleepChoice.EndOfItem && session.title.isEpisode.not()) "When it ends" else it }, vm.sleep.choice == c) { vm.sleep.set(c) } }
                    else -> audioOptions(player, tracks, session, vm, position, tv, onDub = { menu = Menu.Dub })
                }
            }
            Box(Modifier.fillMaxSize().background(Color(0x99000000)).pointerInput(Unit) { detectTapGestures { menu = Menu.None } }, contentAlignment = Alignment.CenterEnd) {
                Column(
                    Modifier.padding(24.dp).width(340.dp).heightIn(max = 360.dp).glass(RoundedCornerShape(24.dp), GlassWeight.Thick).padding(12.dp).trapFocus()
                        .pointerInput(Unit) { detectTapGestures { } },
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(when (menu) { Menu.Subs -> "Subtitles"; Menu.Version -> "Version"; Menu.Chapters -> "Chapters"; Menu.Cast -> "Cast to"; Menu.Dub -> "Dub into"; Menu.Quality -> "Quality"; Menu.Sleep -> "Sleep timer"; else -> "Audio" }, style = androidx.compose.material3.MaterialTheme.typography.titleMedium, modifier = Modifier.padding(8.dp))
                    val first = remember { FocusRequester() }
                    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        items(opts.size) { i ->
                            val o = opts[i]
                            Row(
                                Modifier.fillMaxWidth().then(if (o.selected || (i == 0 && opts.none { it.selected })) Modifier.focusRequester(first) else Modifier)
                                    .tvClickable(14f, tv) { if (!o.keepOpen) menu = Menu.None; o.onSelect(); poke() }
                                    .clip(RoundedCornerShape(14.dp)).background(if (o.selected) accent.copy(alpha = 0.25f) else TColors.Fill).padding(horizontal = 12.dp, vertical = 10.dp),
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
        RestartNoticeBanner(vm.noticeApi, updateBanner)
        QualityBanner(session, vm.raiseOffer, controls = controls && error == null)
        DubStateBanner(vm.dubNote ?: if (dubPlaying) DubLogic.line(vm.dubStatus) else null, vm.dubNote != null) { vm.dubNote = null }
        EpisodeNoteBanner(vm.episodeNote) { vm.episodeNote = null }
    }
}

private const val SLEEP_ENDED = "Sleep timer ended. Playback paused."
private const val NO_ANSWER = "Nobody answered, so playback was stopped."

/** A full-screen question or message with two buttons; the first one has the focus. */
@Composable
private fun HaltPanel(title: String, body: String?, primary: String?, onPrimary: () -> Unit, secondary: String, onSecondary: () -> Unit, focus: FocusRequester) {
    Box(Modifier.fillMaxSize().background(Color(0xE6000000)).pointerInput(Unit) { detectTapGestures { } }, contentAlignment = Alignment.Center) {
        Column(Modifier.padding(32.dp).widthIn(max = 560.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Text(title, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 24.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
            body?.let { Text(it, color = TColors.Muted2, fontSize = 15.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center) }
            Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                if (primary != null) {
                    TButton(primary, onPrimary, Modifier.focusRequester(focus), primary = true)
                    TButton(secondary, onSecondary)
                } else TButton(secondary, onSecondary, Modifier.focusRequester(focus), primary = true)
            }
        }
    }
}

/** Auto, then the levels the server offers for this file; a pick restarts the stream here and is remembered on this device. */
private fun qualityOptions(session: PlaySession, vm: PlayerVm, position: Long): List<MenuOption> {
    val q = session.quality ?: return emptyList()
    val chosen = QualityLogic.chosen(q)
    fun pick(id: String) { if (id != chosen || q.automatic) vm.chooseQuality(id, true, position) }
    return listOf(MenuOption("Auto: original unless it can't keep up", chosen == "auto") { pick("auto") }) +
        q.options.map { o -> MenuOption(o.label, chosen == o.id) { pick(o.id) } }
}

/**
 * "Playing in lower quality to keep it smooth": a short, non-focusable sentence when the server stepped the quality down
 * (and when it says things have calmed down). The way back is the "Original quality" button in the controls.
 */
@Composable
private fun QualityBanner(session: PlaySession, raiseOffer: String?, controls: Boolean) {
    val tv = LocalIsTv.current
    val q = session.quality?.takeIf { it.automatic } ?: return
    var shown by remember(session.id) { mutableStateOf(true) }
    LaunchedEffect(session.id) { delay(12_000); shown = false }
    LaunchedEffect(raiseOffer) { if (raiseOffer != null) shown = true }
    if (!shown && !controls) return
    val text = raiseOffer ?: q.message ?: "Playing in lower quality to keep it smooth."
    Box(Modifier.fillMaxSize().padding(bottom = if (tv) 150.dp else 130.dp), contentAlignment = Alignment.BottomCenter) {
        Text(
            text + if (tv) " Press OK, then choose Original quality." else " Tap the screen, then Original quality.",
            color = TColors.Text, fontSize = if (tv) 20.sp else 14.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center,
            modifier = Modifier.widthIn(max = if (tv) 900.dp else 560.dp).padding(horizontal = 16.dp)
                .background(Color(0xD10E1018), RoundedCornerShape(14.dp)).padding(horizontal = 16.dp, vertical = 10.dp),
        )
    }
}

/** The state of the dub in plain words ("Dub starting, about 20 s"), non-focusable, at the top of the picture. A note about a failed start goes away after a few seconds. */
@Composable
private fun DubStateBanner(text: String?, isNote: Boolean, onDone: () -> Unit) {
    val tv = LocalIsTv.current
    LaunchedEffect(text, isNote) { if (isNote && text != null) { delay(6_000); onDone() } }
    val t = text ?: return
    Box(Modifier.fillMaxSize().padding(top = if (tv) 88.dp else 76.dp), contentAlignment = Alignment.TopCenter) {
        Text(
            t,
            color = TColors.Text, fontSize = if (tv) 18.sp else 13.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center,
            modifier = Modifier.widthIn(max = if (tv) 700.dp else 460.dp).padding(horizontal = 16.dp)
                .background(Color(0xD10E1018), RoundedCornerShape(14.dp)).padding(horizontal = 14.dp, vertical = 8.dp),
        )
    }
}

/** A short, non-focusable message over the episode that just started ("Episode 6 isn't available, so it was skipped. Now on S1E7."). Goes away after about 5 s. */
@Composable
internal fun EpisodeNoteBanner(note: String?, onDone: () -> Unit) {
    val tv = LocalIsTv.current
    LaunchedEffect(note) { if (note != null) { delay(5_000); onDone() } }
    val n = note ?: return
    Box(Modifier.fillMaxSize().padding(bottom = if (tv) 96.dp else 80.dp), contentAlignment = Alignment.BottomCenter) {
        Text(
            n,
            color = TColors.Text, fontSize = if (tv) 20.sp else 14.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center,
            modifier = Modifier.widthIn(max = if (tv) 900.dp else 560.dp).padding(horizontal = 16.dp)
                .background(Color(0xD10E1018), RoundedCornerShape(14.dp)).padding(horizontal = 16.dp, vertical = 10.dp),
        )
    }
}

/** Controls overlay (back + title, track chips, scrubber, transport). Pure UI: all state comes in as parameters. */
@Composable
internal fun PlayerControls(
    tv: Boolean, heading: String, subheading: String?, session: PlaySession,
    castEnabled: Boolean, casting: Boolean, castName: String?, hasPrevious: Boolean, hasNext: Boolean,
    playing: Boolean, position: Long, duration: Long, accent: Color, playFocus: FocusRequester,
    onBack: () -> Unit, onMenu: (Menu) -> Unit, onPrevious: () -> Unit, onSeekBy: (Long) -> Unit, onSeekTo: (Long) -> Unit,
    onTogglePlay: () -> Unit, onNext: () -> Unit,
    partyLabel: String = "Watch together",
    qualityShown: Boolean = false,
    sleepLabel: String? = null,
    onOriginalQuality: (() -> Unit)? = null,
    /** The top bar's "More" list: open or not is kept by the caller so Back can close it. */
    moreOpen: Boolean = false, onMoreOpen: (Boolean) -> Unit = {}, moreFocus: FocusRequester = remember { FocusRequester() },
) {
          BoxWithConstraints(Modifier.fillMaxSize()) {
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color(0x80000000), Color.Transparent, Color(0x99000000)))))
            val gutter = if (tv) 40.dp else 16.dp
            val density = androidx.compose.ui.platform.LocalDensity.current
            var titleCardDp by remember { mutableStateOf<Float?>(null) }
            // Back + title, top left.
            Row(
                Modifier.align(Alignment.TopStart).onSizeChanged { titleCardDp = with(density) { it.width.toDp().value } }.padding(horizontal = gutter, vertical = 16.dp).glass(CircleShape).padding(start = 6.dp, end = 18.dp, top = 6.dp, bottom = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("Back", fontWeight = FontWeight.Medium, fontSize = 14.sp, modifier = Modifier.tvClickable(999f, tv) { onBack() }.background(Color(0x1FFFFFFF), CircleShape).padding(horizontal = 14.dp, vertical = 8.dp))
                Column(Modifier.widthIn(max = if (tv) 520.dp else 220.dp)) {
                    Text(heading, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 18.sp else 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    subheading?.let { Text(it, color = TColors.Ink2, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                }
            }
            // Tracks: top right on a wide screen; on a phone held upright they sit under the title, and what doesn't fit goes behind "More".
            val chips = buildList<Triple<String, Boolean, () -> Unit>> {
                if (!casting) add(Triple("Audio", false) { onMenu(Menu.Audio) })
                add(Triple("Subtitles", false) { onMenu(Menu.Subs) })
                // lowered by the server: the way back is one press
                if (onOriginalQuality != null) add(Triple("Original quality", true) { onOriginalQuality() })
                if (qualityShown) add(Triple("Quality", false) { onMenu(Menu.Quality) })
                if (session.chapters.size > 1) add(Triple("Chapters", false) { onMenu(Menu.Chapters) })
                if (session.versions.size > 1 && !casting) add(Triple("Version", false) { onMenu(Menu.Version) })
                if (!casting) add(Triple(partyLabel, partyLabel != "Watch together") { onMenu(Menu.Party) })
                if (!casting) add(Triple("Connection", false) { onMenu(Menu.Connection) })
                add(Triple(sleepLabel ?: "Sleep timer", sleepLabel != null) { onMenu(Menu.Sleep) })
                add(Triple("Stats", false) { onMenu(Menu.Stats) })
                if (castEnabled) add(Triple(if (casting) "Casting: ${castName ?: "device"}" else "Cast", casting) { onMenu(Menu.Cast) })
            }
            // Narrow (a phone held upright): own line under the title. Wider: beside the title, unless they would run into it.
            val narrow = !tv && maxWidth.value < PlayerOverflow.NARROW_DP
            val fit = PlayerOverflow.visibleCount(
                chips.map { PlayerOverflow.chipWidth(it.first) },
                PlayerOverflow.chipsRoom(maxWidth.value, gutter.value, narrow, titleCardDp),
            )
            if (fit < chips.size) {
                val more = moreOpen
                val shown = chips.take(fit)
                Column(
                    if (narrow) Modifier.align(Alignment.TopStart).padding(start = gutter, end = gutter, top = 76.dp)
                    else Modifier.align(Alignment.TopEnd).padding(horizontal = gutter, vertical = 16.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp), horizontalAlignment = if (narrow) Alignment.Start else Alignment.End,
                ) {
                    Row(Modifier.glass(CircleShape).padding(6.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        shown.forEach { (label, on, act) -> PlayerChip(label, on, onClick = act) }
                        PlayerChip(if (more) "Less" else "More", more, Modifier.focusRequester(moreFocus)) { onMoreOpen(!more) }
                    }
                    if (more) {
                        @OptIn(ExperimentalLayoutApi::class)
                        FlowRow(Modifier.glass(RoundedCornerShape(24.dp)).padding(6.dp), horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            chips.drop(fit).forEach { (label, on, act) -> PlayerChip(label, on) { onMoreOpen(false); act() } }
                        }
                    }
                }
            } else {
                Row(
                    Modifier.align(Alignment.TopEnd).padding(horizontal = gutter, vertical = 16.dp).glass(CircleShape).padding(6.dp),
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    chips.forEach { (label, on, act) -> PlayerChip(label, on, onClick = act) }
                }
            }
            Column(Modifier.align(Alignment.BottomCenter).padding(horizontal = gutter, vertical = 20.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                // Scrubber in its own capsule.
                Row(Modifier.fillMaxWidth().widthIn(max = 900.dp).glass(CircleShape).padding(horizontal = 18.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(Format.clock(position), color = TColors.Ink2, fontSize = 13.sp, style = androidx.compose.ui.text.TextStyle(fontFeatureSettings = "tnum"))
                    Box(Modifier.weight(1f)) { Scrubber(position, duration, accent, session.trickplay, session.chapters, onSeek = onSeekTo, onNudge = onSeekBy) }
                    Text(Format.clock(duration), color = TColors.Ink2, fontSize = 13.sp, style = androidx.compose.ui.text.TextStyle(fontFeatureSettings = "tnum"))
                }
                // Transport capsule, bottom centre.
                Row(Modifier.glass(CircleShape).padding(6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (hasPrevious) PlayerChip("Previous") { onPrevious() }
                    RoundControl("-10", { onSeekBy(-10_000) }, 44.dp)
                    RoundControl(if (playing) "II" else ">", { onTogglePlay() }, 56.dp, Modifier.focusRequester(playFocus), primary = true)
                    if (hasNext) PlayerChip("Next") { onNext() } // one Right from Play
                    RoundControl("+10", { onSeekBy(10_000) }, 44.dp)
                }
            }
          }
}

@Composable
private fun PlayerChip(label: String, selected: Boolean = false, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    Text(
        label, color = TColors.Text, fontWeight = FontWeight.Medium, fontSize = 14.sp, maxLines = 1,
        modifier = modifier.tvClickable(999f, tv, onClick).background(if (selected) LocalAccent.current.copy(alpha = 0.30f) else Color.Transparent, CircleShape).padding(horizontal = 14.dp, vertical = 9.dp),
    )
}

@Composable
private fun RoundControl(label: String, onClick: () -> Unit, size: androidx.compose.ui.unit.Dp, modifier: Modifier = Modifier, primary: Boolean = false) {
    val tv = LocalIsTv.current
    Box(
        modifier.size(size).tvClickable(size.value, tv, onClick).clip(CircleShape).background(if (primary) TColors.Text else Color(0x1FFFFFFF)),
        contentAlignment = Alignment.Center,
    ) { Text(label, color = if (primary) TColors.Ground else TColors.Text, fontWeight = FontWeight.Bold, fontSize = if (primary) 20.sp else 15.sp) }
}

/**
 * Touch scrub (tap/drag) and D-pad scrub (Left/Right while focused). While a scrub is pending the
 * trickplay thumbnail for that time floats above the bar; the seek is committed when the scrub settles.
 */
@Composable
private fun Scrubber(position: Long, duration: Long, accent: Color, trick: TrickplayManifest?, chapters: List<Chapter>, onSeek: (Long) -> Unit, onNudge: (Long) -> Unit) {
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
        ChapterLogic.ticks(chapters, duration).forEach { t ->
            Box(Modifier.offset { IntOffset((width * t).toInt() - 1, 0) }.width(2.dp).height(h + 4.dp).background(Color(0xCC000000)))
        }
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
                Text(listOfNotNull(ChapterLogic.labelAt(chapters, scrubMs), Format.clock(scrubMs)).joinToString(" \u00b7 "), fontWeight = FontWeight.SemiBold, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = androidx.compose.ui.text.style.TextAlign.Center, modifier = Modifier.clip(RoundedCornerShape(6.dp)).background(Color(0xCC000000)).padding(horizontal = 8.dp, vertical = 2.dp))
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
private fun subtitleOptions(
    player: ExoPlayer, tracks: Tracks, session: PlaySession, vm: PlayerVm, offset: Int, onNudge: (Int) -> Unit, onFind: () -> Unit,
    /** The subtitles showing are our own moved copy (the player's text track is off meanwhile). */
    shiftedLang: String? = null, onDropShift: () -> Unit = {},
): List<MenuOption> {
    val out = mutableListOf<MenuOption>()
    var anySelected = false
    val groups = tracks.groups.filter { it.type == C.TRACK_TYPE_TEXT }
    val textOpts = mutableListOf<MenuOption>()
    groups.forEach { g ->
        for (i in 0 until g.length) {
            if (!g.isTrackSupported(i)) continue
            val f = g.getTrackFormat(i)
            val sel = (g.isTrackSelected(i) || (shiftedLang != null && f.language == shiftedLang)) && vm.subtitleIndex == null
            anySelected = anySelected || sel
            textOpts += MenuOption(TrackLabels.label(f.language, f.label, null, null, "Subtitle ${textOpts.size + 1}"), sel) {
                onDropShift()
                if (vm.subtitleIndex != null) vm.reload(subtitleIndex = null, startMs = player.currentPosition)
                player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
                    .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false).setOverrideForType(TrackSelectionOverride(g.mediaTrackGroup, i)).build()
            }
        }
    }
    if (shiftedLang != null) anySelected = true
    out += MenuOption("Off", !anySelected && vm.subtitleIndex == null) {
        onDropShift()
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
    // a sideloaded WebVTT track is showing: its timing can be moved. These sit at the top, so they're
    // right there after picking a track instead of at the end of a long list.
    if (anySelected && session.subtitles.isNotEmpty()) {
        val timing = mutableListOf(
            MenuOption("Show subtitles earlier (now ${SubtitleTiming.label(offset)})", false, keepOpen = true) { onNudge(-SubtitleTiming.STEP) },
            MenuOption("Show subtitles later", false, keepOpen = true) { onNudge(SubtitleTiming.STEP) },
        )
        if (offset != 0) timing += MenuOption("Reset subtitle timing", false) { onNudge(0) }
        out.addAll(0, timing)
    }
    if (vm.subtitlesEnabled) out += MenuOption("Find subtitles\u2026", false) { onFind() }
    return out
}

/** The subtitle track on screen as "ENG \u00b7 VTT", or null when none is selected. */
private fun selectedSubtitleText(tracks: Tracks): String? {
    val f = tracks.groups.firstOrNull { it.type == C.TRACK_TYPE_TEXT && it.isSelected }
        ?.let { g -> (0 until g.length).firstOrNull { g.isTrackSelected(it) }?.let { g.getTrackFormat(it) } } ?: return null
    return listOfNotNull(f.language?.takeIf { !it.equals("und", true) }?.uppercase(), dev.tachyon.android.util.PlaybackStats.subtitleFormat(f.sampleMimeType)).joinToString(" \u00b7 ").ifEmpty { "On" }
}

private fun titleHeading(session: PlaySession): String = session.title.let { if (it.isEpisode) (it.showTitle ?: it.title) else it.title }

/** A lesson's section and number ("S02 E05") mean little in a course: its own name is enough. */
private fun titleSubheading(session: PlaySession, course: Boolean = false): String? = session.title.let { t ->
    if (t.isEpisode) listOfNotNull(t.code.takeIf { !course }, t.title.takeIf { it != titleHeading(session) }).joinToString("  ") else null
}

/** Chapters, each with its start time; the one playing is marked. Choosing one seeks there. */
private fun chapterOptions(chapters: List<Chapter>, position: Long, seek: (Long) -> Unit): List<MenuOption> {
    val now = ChapterLogic.at(chapters, position)
    return chapters.mapIndexed { i, c -> MenuOption("${ChapterLogic.name(c, i)} \u00b7 ${Format.clock(c.startMs)}", i == now) { seek(c.startMs) } }
}

private fun castOptions(cast: dev.tachyon.android.cast.CastController): List<MenuOption> = buildList {
    if (!cast.available) { add(MenuOption("Google Cast isn't available on this device", false) { }); return@buildList }
    cast.routes.forEach { r -> add(MenuOption(r.name, cast.connected && cast.deviceName == r.name) { cast.selectRoute(r.id) }) }
    if (cast.routes.isEmpty() && !cast.connected) add(MenuOption("Looking for devices on your network\u2026", false) { })
    if (cast.connected) add(MenuOption("Stop casting", false) { cast.disconnect() })
}

/** Subtitles on the receiver: Off plus every WebVTT track of the cast session. */
private fun castSubtitleOptions(tracks: List<CastLogic.TextTrack>, active: Int?, cast: dev.tachyon.android.cast.CastController, set: (Int?) -> Unit): List<MenuOption> =
    listOf(MenuOption("Off", active == null) { cast.setActiveTracks(emptyList()); set(null) }) +
        tracks.map { t -> MenuOption(t.name, active == t.trackId) { cast.setActiveTracks(listOf(t.trackId)); set(t.trackId) } }

/** Audio: the file's tracks from the server (switching needs a new play call with audioIndex), else ExoPlayer's own. */
/** The audio tracks, then playback speeds. */
private fun audioOptions(player: ExoPlayer, tracks: Tracks, session: PlaySession, vm: PlayerVm, position: Long, tv: Boolean, onDub: () -> Unit = {}): List<MenuOption> =
    audioTrackOptions(player, tracks, session, vm, position) + dubEntry(tracks, vm, onDub) + (if (vm.courseId != null) CourseLogic.speeds else SPEEDS).map { r ->
        MenuOption("Speed: " + if (r == 1f) "Normal" else "${if (r % 1f == 0f) r.toInt().toString() else r.toString()}\u00D7", vm.speed == r) {
            val wasNormal = vm.speed == 1f
            vm.speed = r
            vm.rememberCourseSpeed(r)
            // On a TV, going to or from normal speed swaps passthrough for decoding: restart the stream here.
            if (tv && wasNormal != (r == 1f)) vm.reload(audioIndex = vm.audioIndex, subtitleIndex = vm.subtitleIndex, startMs = player.currentPosition)
            else player.setPlaybackSpeed(r)
        }
    }

private val SPEEDS = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 2f)

private fun audioTrackOptions(player: ExoPlayer, tracks: Tracks, session: PlaySession, vm: PlayerVm, position: Long): List<MenuOption> {
    val audio = session.tracks.filter { it.type == "audio" && !DubLogic.isDubTrack(it) }
    if (audio.size > 1 || (audio.isNotEmpty() && session.isHls)) {
        val current = vm.audioIndex ?: (audio.firstOrNull { it.default } ?: audio.first()).index
        return audio.mapIndexed { n, t -> MenuOption(trackLabel(t, "Track ${n + 1}"), t.index == current) { if (t.index != current) vm.reload(audioIndex = t.index, startMs = position) } }
    }
    val out = mutableListOf<MenuOption>()
    tracks.groups.filter { it.type == C.TRACK_TYPE_AUDIO }.forEach { g ->
        for (i in 0 until g.length) {
            if (!g.isTrackSupported(i)) continue
            val f = g.getTrackFormat(i)
            if (DubLogic.mixOfLabel(f.label) != null) continue // dubs have their own panel
            out += MenuOption(TrackLabels.label(f.language, f.label, f.sampleMimeType, f.channelCount, "Track ${out.size + 1}"), g.isTrackSelected(i)) {
                player.trackSelectionParameters = player.trackSelectionParameters.buildUpon().setOverrideForType(TrackSelectionOverride(g.mediaTrackGroup, i)).build()
            }
        }
    }
    return out
}

/** The dub playing now as (language, mix), read from the audio rendition ExoPlayer has selected; null when the original sound is on. */
private fun activeDub(tracks: Tracks): Pair<String?, String>? {
    for (g in tracks.groups) {
        if (g.type != C.TRACK_TYPE_AUDIO) continue
        for (i in 0 until g.length) {
            if (!g.isTrackSelected(i)) continue
            val f = g.getTrackFormat(i)
            val mix = DubLogic.mixOfLabel(f.label) ?: continue
            return f.language to mix
        }
    }
    return null
}

/** Switch to the dub's HLS audio rendition without reloading the stream. False when the stream does not list it. */
private fun selectDub(player: ExoPlayer, tracks: Tracks, language: String, mix: String): Boolean {
    for (g in tracks.groups) {
        if (g.type != C.TRACK_TYPE_AUDIO) continue
        for (i in 0 until g.length) {
            val f = g.getTrackFormat(i)
            if (!g.isTrackSupported(i) || !DubLogic.matches(f.label, f.language, language, mix)) continue
            player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
                .setTrackTypeDisabled(C.TRACK_TYPE_AUDIO, false)
                .setOverrideForType(TrackSelectionOverride(g.mediaTrackGroup, i)).build()
            return true
        }
    }
    return false
}

/** Back to the file's own sound (the HLS group's default), still without a reload. */
private fun selectOriginalAudio(player: ExoPlayer) {
    player.trackSelectionParameters = player.trackSelectionParameters.buildUpon().clearOverridesOfType(C.TRACK_TYPE_AUDIO).build()
}

/** In the Audio panel: what the dub is doing, and a row that opens the dub panel. Nothing when dubbing is off, not set up, or not for this profile. */
private fun dubEntry(tracks: Tracks, vm: PlayerVm, onOpen: () -> Unit): List<MenuOption> {
    if (!vm.dubAvailable) return emptyList()
    val active = activeDub(tracks)
    val name = active?.let { a -> vm.dubLanguages?.languages?.firstOrNull { DubLogic.sameLanguage(it.code, a.first) }?.name?.ifBlank { null } ?: a.first }
    val line = if (active != null) vm.dubNote ?: DubLogic.line(vm.dubStatus) else vm.dubNote
    return listOfNotNull(
        line?.let { MenuOption(it, false) { } },
        MenuOption(DubLogic.entryLabel(name), active != null, keepOpen = true, onSelect = onOpen),
    )
}

/** The dub panel: the original sound, every language the owner offers, then how the dub is mixed. */
private fun dubOptions(tracks: Tracks, vm: PlayerVm, pick: (String, String) -> Unit, off: () -> Unit): List<MenuOption> {
    val langs = vm.dubLanguages?.languages.orEmpty()
    val active = activeDub(tracks)
    val mix = active?.second ?: vm.dubPrefs?.dubMix ?: DubLogic.DUCK
    val lang = active?.first
    val out = mutableListOf(MenuOption("Original sound", active == null) { off() })
    langs.forEach { l -> out += MenuOption(l.name.ifBlank { l.code }, lang != null && DubLogic.sameLanguage(l.code, lang)) { pick(l.code, mix) } }
    if (lang != null) {
        val code = langs.firstOrNull { DubLogic.sameLanguage(it.code, lang) }?.code ?: lang
        val mixes = vm.dubLanguages?.mixes?.takeIf { it.isNotEmpty() } ?: listOf(DubMixInfo(DubLogic.DUCK, "With the original sound underneath"), DubMixInfo(DubLogic.VOICE, "Voices only"))
        mixes.forEach { m -> out += MenuOption("Mix: ${m.name.ifBlank { m.id }}", m.id == mix) { pick(code, m.id) } }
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

/** Keeps the D-pad inside an open player panel: Up, Down, Left and Right at its edges stay on the first or last item
 *  (nothing leaks to the player controls underneath) until Back closes it. */
@OptIn(androidx.compose.ui.ExperimentalComposeUiApi::class)
internal fun Modifier.trapFocus(): Modifier = this.focusGroup().focusProperties { exit = { FocusRequester.Cancel } }

/** [trapFocus] for a panel with groups inside it (a row of chips beside a list). There the group's `exit` also fires
 *  when focus moves between the inner groups, so Up and Down went nowhere. This moves focus itself and keeps every
 *  D-pad key inside the panel: at an edge, the key does nothing. */
@Composable
internal fun Modifier.trapFocusKeys(): Modifier {
    val focus = androidx.compose.ui.platform.LocalFocusManager.current
    return this.focusGroup().onPreviewKeyEvent { e ->
        val dir = when (e.key) {
            Key.DirectionUp -> FocusDirection.Up
            Key.DirectionDown -> FocusDirection.Down
            Key.DirectionLeft -> FocusDirection.Left
            Key.DirectionRight -> FocusDirection.Right
            else -> return@onPreviewKeyEvent false
        }
        if (e.type == KeyEventType.KeyDown) focus.moveFocus(dir)
        true
    }
}

/** Test connection: how good the path to this title is, and which part is slow. */
@Composable
private fun ConnectionPanel(tester: ConnectionTester, titleId: String, onClose: () -> Unit) {
    val first = remember { FocusRequester() }
    LaunchedEffect(titleId) { runCatching { first.requestFocus() } }
    Column(
        Modifier.padding(24.dp).width(360.dp).glass(RoundedCornerShape(24.dp), GlassWeight.Thick).padding(18.dp).trapFocus()
            .pointerInput(Unit) { detectTapGestures { } },
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("Test playback connection", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
        Text("Checks your connection to Tachyon and Tachyon's connection to where this is stored, and tells you which one is slow. It does not interrupt what is playing.", color = TColors.Ink2, fontSize = 14.sp)
        ConnectionTestRows(tester, titleId, startLabel = "Start the test", buttonModifier = Modifier.focusRequester(first))
        TButton("Close", onClose)
    }
}

/** Watch together: start a party, or see its code and who's here, invite, leave. */
@Composable
private fun PartyPanel(link: PartyLink, serverBase: String, curPos: () -> Long, playing: Boolean, onClose: () -> Unit) {
    val context = LocalContext.current
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    val p = link.party
    val first = remember { FocusRequester() }
    LaunchedEffect(p?.code) { runCatching { first.requestFocus() } }
    Column(
        Modifier.padding(24.dp).width(360.dp).glass(RoundedCornerShape(24.dp), GlassWeight.Thick).padding(18.dp).trapFocus()
            .pointerInput(Unit) { detectTapGestures { } },
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (p == null) {
            Text("Watch together", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
            Text("Start a watch party and send the link to friends on this server. Play, pause and skipping stay in step for everyone.", color = TColors.Ink2, fontSize = 14.sp)
            link.note?.let { Text(it, fontSize = 14.sp) }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TButton(if (busy) "Starting…" else "Start a watch party", {
                    if (!busy) scope.launch {
                        busy = true
                        runCatching { link.start(curPos(), playing) }.onFailure { link.note = it.message ?: "Couldn't start a watch party." }
                        busy = false
                    }
                }, Modifier.focusRequester(first), primary = true)
                TButton("Close", onClose)
            }
        } else {
            Text("Watch party", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
            Text(p.code, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = 34.sp, letterSpacing = 6.sp,
                modifier = Modifier.semantics { contentDescription = "Code " + p.code.toList().joinToString(" ") })
            Text("Friends open the link, or choose Join a watch party (in My Stuff, or Browse on a TV) and type the code.", color = TColors.Ink2, fontSize = 14.sp)
            p.members.forEach { m ->
                Text(m.name + (if (m.you) " (you)" else "") + (if (m.host) " · started it" else "") + (if (m.buffering) " · loading" else ""),
                    fontSize = 14.sp, modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(TColors.Fill).padding(horizontal = 10.dp, vertical = 6.dp))
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TButton("Invite", {
                    val url = serverBase.trimEnd('/') + "/party/" + p.code
                    val send = android.content.Intent(android.content.Intent.ACTION_SEND).setType("text/plain")
                        .putExtra(android.content.Intent.EXTRA_TEXT, "Watch ${p.showTitle ?: p.title} with me on Tachyon: $url (code ${p.code})")
                    runCatching { context.startActivity(android.content.Intent.createChooser(send, "Invite to watch together")) }
                }, Modifier.focusRequester(first), primary = true)
                TButton("Leave", { link.leave(); onClose() })
                TButton("Close", onClose)
            }
        }
    }
}

/** The server is away (a restart or an update): calm, and playback carries on by itself from [atMs]. */
@Composable
internal fun ServerRestarting(atMs: Long, onLeave: () -> Unit, live: Boolean = false, title: String? = null) {
    val tv = LocalIsTv.current
    val accent = LocalAccent.current
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    BackHandler { onLeave() }
    val pulse = androidx.compose.animation.core.rememberInfiniteTransition(label = "pulse")
    val glow by pulse.animateFloat(0.25f, 1f, androidx.compose.animation.core.infiniteRepeatable<Float>(androidx.compose.animation.core.tween<Float>(1400), androidx.compose.animation.core.RepeatMode.Reverse), label = "glow")
    Box(Modifier.fillMaxSize().background(Brush.radialGradient(listOf(Color(0x593C488C), Color(0xFF07080D)))), contentAlignment = Alignment.Center) {
        Column(Modifier.widthIn(max = if (tv) 720.dp else 420.dp).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Box(Modifier.size(14.dp).clip(CircleShape).background(accent.copy(alpha = glow)))
            Text("Tachyon is restarting", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 34.sp else 22.sp)
            Text(
                if (live) "The server is being updated. As soon as it's back, ${title ?: "the channel"} comes back on by itself. No need to do anything."
                else "The server is being updated. As soon as it's back, ${title ?: "this"} carries on from ${Format.clock(atMs)}. No need to do anything.",
                color = TColors.Muted2, fontSize = if (tv) 20.sp else 15.sp, lineHeight = if (tv) 28.sp else 22.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center,
            )
            TButton("Leave the player", onLeave, Modifier.focusRequester(focus))
        }
    }
}

/** What the "restart coming" banner knows: the restart that is about to happen, the update vote, and our own vote.
 *  Hoisted so a screen can send the TV remote into the banner ([focus]) and take Back out of it ([focused]). */
internal class UpdateBannerState(val api: dev.tachyon.android.data.ApiClient, private val scope: kotlinx.coroutines.CoroutineScope) {
    var restartAt by mutableStateOf<Long?>(null)
    var update by mutableStateOf<dev.tachyon.android.data.UpdateNotice?>(null)
    var myVote by mutableStateOf<String?>(null)
    var nowMs by mutableLongStateOf(System.currentTimeMillis())
    var focused by mutableStateOf(false)
    val focus = androidx.compose.ui.focus.FocusRequester()
    /** The vote is open: the choices are showing (and can take focus). */
    val votable: Boolean get() = restartAt == null && dev.tachyon.android.util.UpdateVote.canVote(update, nowMs / 1000)

    suspend fun refresh() {
        val n = api.serverNotice() ?: return
        restartAt = n.restartAt?.let { it * 1000 }
        var u = n.update
        if (u?.state == "voting") api.updatePoll()?.let { u = it.update ?: u; myVote = it.myVote }
        update = u
    }

    fun vote(choice: String) {
        val before = myVote
        myVote = choice
        scope.launch {
            val r = api.voteUpdate(choice)
            if (r == null) myVote = before else { r.update?.let { update = it }; myVote = r.myVote ?: choice }
        }
    }
}

@Composable
internal fun rememberUpdateBanner(api: dev.tachyon.android.data.ApiClient): UpdateBannerState {
    val scope = rememberCoroutineScope()
    val st = remember(api) { UpdateBannerState(api, scope) }
    LaunchedEffect(st) { while (true) { st.refresh(); delay(15_000) } }
    val active = st.restartAt != null || st.update != null
    LaunchedEffect(active) { while (active) { st.nowMs = System.currentTimeMillis(); delay(1000) } }
    return st
}

/** While something plays: asks the server every 15 s whether it's about to restart for an update,
 *  and if so says how long until it does (after that, "Tachyon is restarting" and it carries on).
 *  While an update waits for a decision it also shows the choices (Now, In 1 hour ...) in the viewer's own
 *  time: a vote counts together with Discord's. */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
internal fun RestartNoticeBanner(api: dev.tachyon.android.data.ApiClient, state: UpdateBannerState = rememberUpdateBanner(api)) {
    val tv = LocalIsTv.current
    val textSize = if (tv) 20.sp else 14.sp
    val box = Modifier.widthIn(max = if (tv) 900.dp else 560.dp).padding(horizontal = 16.dp)
    val plain = androidx.compose.ui.text.style.TextAlign.Center
    val at = state.restartAt
    val u = state.update
    val nowSecs = state.nowMs / 1000
    Box(Modifier.fillMaxWidth().padding(top = if (tv) 28.dp else 16.dp), contentAlignment = Alignment.TopCenter) {
        if (at != null) {
            val left = ((at - state.nowMs) / 1000).coerceAtLeast(0)
            Text(
                if (left > 0) "Tachyon restarts for an update in $left s. You'll carry on right where you are."
                else "Tachyon is restarting for an update. You'll carry on right where you are.",
                color = TColors.Text, fontSize = textSize, textAlign = plain,
                modifier = box.background(Color(0xD10E1018), RoundedCornerShape(14.dp)).padding(horizontal = 16.dp, vertical = 10.dp),
            )
        } else if (u != null && !dev.tachyon.android.util.UpdateVote.canVote(u, nowSecs)) {
            Text(
                dev.tachyon.android.util.UpdateVote.line(u, nowSecs), color = TColors.Text, fontSize = textSize, textAlign = plain,
                modifier = box.background(Color(0xD10E1018), RoundedCornerShape(14.dp)).padding(horizontal = 16.dp, vertical = 10.dp),
            )
        } else if (u != null) {
            val picked = dev.tachyon.android.util.UpdateVote.selected(u, state.myVote)
            Column(
                // room inside for the focus ring of a choice on a TV
                box.background(Color(0xD10E1018), RoundedCornerShape(14.dp)).padding(horizontal = if (tv) 24.dp else 16.dp, vertical = if (tv) 20.dp else 10.dp),
                horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(dev.tachyon.android.util.UpdateVote.line(u, nowSecs), color = TColors.Text, fontSize = textSize, textAlign = plain)
                if (u.summary.isNotEmpty()) Text(u.summary.take(2).joinToString(" · "), color = TColors.Muted2, fontSize = if (tv) 16.sp else 12.sp, textAlign = plain, maxLines = 2, overflow = TextOverflow.Ellipsis)
                FlowRow(
                    Modifier.focusGroup().onFocusChanged { state.focused = it.hasFocus },
                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    u.choices.forEachIndexed { i, c ->
                        val first = if (picked != null) c.id == picked else i == 0
                        TButton(
                            dev.tachyon.android.util.UpdateVote.buttonText(c), { state.vote(c.id) },
                            if (first) Modifier.focusRequester(state.focus) else Modifier,
                            selected = picked == c.id,
                        )
                    }
                }
            }
        }
    }
}

/** The spinner, with the [SlowStart] notices under it as [waiting] goes on (5 s, then 20 s). [heavy]: a 4K or HDR file. */
@Composable
internal fun SlowSourceSpinner(waiting: Boolean, clock: SlowStartClock, heavy: Boolean = false, resumed: Boolean = false) {
    val tv = LocalIsTv.current
    Box(Modifier.fillMaxSize()) {
        Spinner()
        SlowStartNotice(waiting, heavy, clock, Modifier.align(Alignment.Center).padding(top = if (tv) 130.dp else 110.dp, start = 24.dp, end = 24.dp), if (tv) 20.sp else 14.sp, resumed)
    }
}

/** "Step 2 of 3 · Fetching the first part" above the spinner while the server starts the stream. Nothing from an older server. */
@Composable
internal fun StartStepLine(sessionId: String, vm: PlayerVm) {
    val tv = LocalIsTv.current
    var line by remember(sessionId) { mutableStateOf<String?>(null) }
    LaunchedEffect(sessionId) {
        while (true) {
            val s = vm.startStage(sessionId) ?: break
            line = s.line() ?: break
            if (s.ready) break
            delay(1_500)
        }
    }
    line?.let {
        Box(Modifier.fillMaxSize()) {
            Text(it, color = TColors.Muted2, fontSize = if (tv) 20.sp else 14.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                modifier = Modifier.align(Alignment.Center).padding(bottom = if (tv) 130.dp else 110.dp, start = 24.dp, end = 24.dp))
        }
    }
}

/** The text of [SlowStart.notice] for how long [waiting] has been true; nothing at first, gone the moment waiting stops. */
@Composable
internal fun SlowStartNotice(waiting: Boolean, heavy: Boolean, clock: SlowStartClock, modifier: Modifier = Modifier, size: androidx.compose.ui.unit.TextUnit = 14.sp, resumed: Boolean = false) {
    var elapsed by remember { mutableStateOf(0L) }
    LaunchedEffect(waiting) {
        if (!waiting) { clock.stop(); elapsed = 0; return@LaunchedEffect }
        clock.begin()
        while (true) { elapsed = clock.elapsed(); delay(500) }
    }
    // after a restart the wait is explained from the start, not after 5 s
    val msg = if (waiting) (if (resumed) dev.tachyon.android.util.ResumeAfterRestart.NOTICE else SlowStart.notice(elapsed, heavy)) else null
    if (msg != null) {
        Text(msg, color = TColors.Muted2, fontSize = size, textAlign = androidx.compose.ui.text.style.TextAlign.Center, modifier = modifier)
    }
}

/** An admin stopped this stream: their message (or the default words) and one button back to the title page. */
@Composable
internal fun StreamStopped(message: String, onLeave: () -> Unit) {
    val tv = LocalIsTv.current
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { delay(150); runCatching { focus.requestFocus() } }
    BackHandler { onLeave() }
    Box(Modifier.fillMaxSize().background(Color(0xFF07080D)), contentAlignment = Alignment.Center) {
        Column(Modifier.widthIn(max = if (tv) 720.dp else 420.dp).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Text("Playback stopped", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 34.sp else 22.sp)
            Text(message, color = TColors.Muted2, fontSize = if (tv) 20.sp else 15.sp, lineHeight = if (tv) 28.sp else 22.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
            TButton("OK", onLeave, Modifier.focusRequester(focus), primary = true)
        }
    }
}
