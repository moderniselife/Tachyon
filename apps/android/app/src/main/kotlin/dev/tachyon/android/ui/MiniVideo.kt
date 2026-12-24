@file:Suppress("UnsafeOptInUsageError")
@file:OptIn(androidx.media3.common.util.UnstableApi::class)

package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.PlaybackLogic
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

/**
 * The video the viewer is watching, kept alive outside the player screen so it can shrink into a small
 * floating window ([VideoMiniPlayer]) while they browse. It owns the play session's view model and the
 * ExoPlayer: playback, subtitles, audio track and the server session carry on untouched when the screen
 * is left and come back as they were when it is opened again. Closing the window (or starting something
 * else) is what stops the session.
 */
class VideoHold {
    private var store = ViewModelStore()
    var vm: PlayerVm? = null; private set
    var key: String? = null; private set
    /** The route that opens the full player again. */
    var route: String? = null; private set
    var player: ExoPlayer? = null; private set
    var playerSession: String? = null; private set

    /** The full player is being left on purpose to become the floating window (read while it is torn down). */
    var parked = false; private set
    /** The floating window should show (when the app is not on a player screen). */
    var miniVisible by mutableStateOf(false); private set

    /** The view model for the player route [key]: the one already playing (expanding), or a new one (the old is stopped). */
    fun vmFor(key: String, route: String, create: () -> PlayerVm): PlayerVm {
        val have = vm
        if (have != null && this.key == key) { parked = false; this.route = route; return have }
        close()
        this.key = key; this.route = route
        val v = ViewModelProvider(store, VmFactory { create() })["player", PlayerVm::class.java]
        vm = v
        return v
    }

    /** The full player's route has left the screen (not to become the window): drop the view model. */
    fun forget(key: String) {
        if (parked || this.key != key) return
        if (player == null) reset()
    }

    /** The full player's player, or the one kept running in the window for the same play session. */
    fun playerFor(sessionId: String, build: () -> ExoPlayer): ExoPlayer {
        val p = player
        if (p != null && playerSession == sessionId) return p
        p?.release()
        return build().also { player = it; playerSession = sessionId }
    }

    /** The full player let go of its player for good (it stopped the session itself). */
    fun released(p: ExoPlayer) { if (player === p) { player = null; playerSession = null } }

    /** Called just before leaving the full player: it keeps playing in the window. */
    fun park() { parked = true; miniVisible = true }

    /** Stop playback, tell the server, and forget everything. */
    fun close() {
        val p = player
        val v = vm
        val sid = playerSession
        if (p != null && v != null && sid != null) v.stop(sid, p.currentPosition)
        v?.party?.player = null
        p?.release()
        reset()
    }

    private fun reset() {
        player = null; playerSession = null; vm = null; key = null; route = null
        parked = false; miniVisible = false
        store.clear()
        store = ViewModelStore()
    }

    /** The full player is on screen again: the window goes. */
    fun expanded() { miniVisible = false }
}

private val MiniW = 224.dp
private val MiniH = 126.dp

/**
 * A small draggable video window over the rest of the app (phones and tablets). Tap it to open the
 * full player again; play/pause and close sit on top of it. Shown by [VideoHold.miniVisible].
 */
@Composable
fun VideoMiniPlayer(hold: VideoHold, onExpand: (String) -> Unit) {
    if (!hold.miniVisible) return
    val vm = hold.vm ?: return
    val player = hold.player ?: return
    val sid = hold.playerSession ?: return
    val route = hold.route ?: return
    val session = (vm.session as? Load.Ok)?.value ?: return
    val view = LocalView.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle

    var playing by remember(player) { mutableStateOf(player.isPlaying) }
    var position by remember(player) { mutableLongStateOf(player.currentPosition) }
    var duration by remember(player) { mutableLongStateOf(session.durationMs ?: 0L) }
    var buffering by remember(player) { mutableStateOf(player.playbackState == Player.STATE_BUFFERING) }

    // The viewer leaving the app (home, screen off) pauses, as it does from the full player.
    DisposableEffect(player, lifecycle) {
        val l = object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) { playing = isPlaying }
            override fun onPlaybackStateChanged(state: Int) {
                buffering = state == Player.STATE_BUFFERING
                if (state == Player.STATE_READY && player.duration > 0) duration = player.duration
                if (state == Player.STATE_ENDED) {
                    // another episode is waiting: the full player counts down to it; otherwise the show is over
                    if (vm.nextCard != null) onExpand(route) else hold.close()
                }
            }
            // the picture failed while minimised: open the full player, which says what happened and offers a retry
            override fun onPlayerError(e: PlaybackException) { onExpand(route) }
            // watch together: the viewer's own play and pause go to the party
            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                if (reason == Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST) vm.party.local(if (playWhenReady) "play" else "pause", playWhenReady, player.currentPosition)
            }
        }
        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_STOP) player.pause() }
        player.addListener(l)
        lifecycle.addObserver(obs)
        onDispose { player.removeListener(l); lifecycle.removeObserver(obs) }
    }
    DisposableEffect(playing) {
        view.keepScreenOn = playing
        onDispose { view.keepScreenOn = false }
    }
    // an admin stopped the stream
    LaunchedEffect(vm.stoppedMessage) { if (vm.stoppedMessage != null) hold.close() }
    // progress the way the full player reports it, so "continue watching" stays right
    LaunchedEffect(player) {
        while (true) {
            delay(PlaybackLogic.PROGRESS_INTERVAL_MS)
            vm.report(sid, player.currentPosition, !player.isPlaying)
        }
    }
    LaunchedEffect(playing) { if (!playing && player.currentPosition > 0 && player.playbackState != Player.STATE_ENDED) vm.report(sid, player.currentPosition, true) }
    LaunchedEffect(player) {
        while (true) {
            position = player.currentPosition
            if (player.duration > 0) duration = player.duration
            delay(500)
        }
    }

    val heading = session.title.let { if (it.isEpisode) (it.showTitle ?: it.title) else it.title }
    val density = LocalDensity.current
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val maxX = with(density) { (maxWidth - MiniW).toPx() }.coerceAtLeast(0f)
        val maxY = with(density) { (maxHeight - MiniH).toPx() }.coerceAtLeast(0f)
        // starts bottom right, above the tab bar; where it is dragged to stays for the rest of the session
        var x by remember { mutableFloatStateOf(Float.NaN) }
        var y by remember { mutableFloatStateOf(Float.NaN) }
        val px = (if (x.isNaN()) maxX - with(density) { 12.dp.toPx() } else x).coerceIn(0f, maxX)
        val py = (if (y.isNaN()) maxY - with(density) { 150.dp.toPx() } else y).coerceIn(0f, maxY)
        Box(
            Modifier.offset { IntOffset(px.roundToInt(), py.roundToInt()) }.size(MiniW, MiniH)
                .clip(RoundedCornerShape(14.dp)).background(Color.Black)
                .semantics { contentDescription = "Mini player: $heading. Tap to open." }
                .pointerInput(Unit) { detectTapGestures { onExpand(route) } }
                .pointerInput(maxX, maxY) {
                    detectDragGestures { change, drag ->
                        change.consume()
                        x = ((if (x.isNaN()) px else x) + drag.x).coerceIn(0f, maxX)
                        y = ((if (y.isNaN()) py else y) + drag.y).coerceIn(0f, maxY)
                    }
                },
        ) {
            AndroidView(
                factory = { ctx ->
                    PlayerView(ctx).apply {
                        useController = false
                        resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT
                        setShutterBackgroundColor(android.graphics.Color.BLACK)
                        isFocusable = false
                        this.player = player
                    }
                },
                onRelease = { it.player = null },
                modifier = Modifier.fillMaxSize(),
            )
            Box(Modifier.fillMaxWidth().height(44.dp).background(Brush.verticalGradient(listOf(Color(0x99000000), Color.Transparent))))
            Row(Modifier.align(Alignment.TopStart).padding(start = 10.dp, top = 8.dp, end = 52.dp)) {
                Text(heading, color = Color.White, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            MiniButton("✕", "Close the mini player", Modifier.align(Alignment.TopEnd).padding(6.dp)) { hold.close() }
            if (buffering) androidx.compose.material3.CircularProgressIndicator(Modifier.align(Alignment.BottomStart).padding(10.dp).size(18.dp), color = LocalAccent.current, strokeWidth = 2.dp)
            MiniButton(if (playing) "II" else "▶", if (playing) "Pause" else "Play", Modifier.align(Alignment.Center), size = 44.dp) {
                if (player.isPlaying || player.playWhenReady) player.pause() else player.play()
            }
            val frac = if (duration > 0) (position.toFloat() / duration).coerceIn(0f, 1f) else 0f
            Box(Modifier.align(Alignment.BottomStart).fillMaxWidth().height(3.dp).background(Color(0x40FFFFFF)))
            Box(Modifier.align(Alignment.BottomStart).fillMaxWidth(frac).height(3.dp).background(LocalAccent.current))
        }
    }
}

@Composable
private fun MiniButton(label: String, description: String, modifier: Modifier, size: androidx.compose.ui.unit.Dp = 32.dp, onClick: () -> Unit) {
    Box(
        modifier.size(size).clip(CircleShape).background(Color(0x99000000)).semantics { contentDescription = description }.clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Text(label, color = Color.White, fontWeight = FontWeight.Bold, fontSize = if (size > 36.dp) 16.sp else 13.sp) }
}
