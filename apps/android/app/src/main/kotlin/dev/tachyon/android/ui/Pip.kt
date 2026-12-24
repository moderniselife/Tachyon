package dev.tachyon.android.ui

import android.app.Activity
import android.app.PictureInPictureParams
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.PackageManager
import android.os.Build
import android.util.Rational
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.media3.common.Player
import androidx.media3.common.VideoSize
import androidx.media3.session.MediaSession

/** True while the app is a Picture in Picture window: players show the picture and nothing else. */
val LocalInPip = compositionLocalOf { false }

/** What the activity needs to go into Picture in Picture on its own. */
interface PipHost {
    /** The player on screen, or null when nothing should shrink into a window. */
    var pipPlayer: Player?

    /** Re-reads the player (playing, picture shape) and tells the system. */
    fun updatePip()
}

/** Picture in Picture parameters for a player: its shape, and (Android 12+) entering on its own
 *  when the viewer goes home while it plays. */
fun pipParams(player: Player?): PictureInPictureParams {
    val b = PictureInPictureParams.Builder()
    val size = player?.videoSize ?: VideoSize.UNKNOWN
    if (size.width > 0 && size.height > 0) {
        // Android only accepts shapes between 1:2.39 and 2.39:1
        val w = (size.width * size.pixelWidthHeightRatio).toInt().coerceAtLeast(1)
        val ratio = (w.toDouble() / size.height).coerceIn(1 / 2.39, 2.39)
        b.setAspectRatio(Rational((ratio * 1000).toInt(), 1000))
    } else {
        b.setAspectRatio(Rational(16, 9))
    }
    if (Build.VERSION.SDK_INT >= 31) {
        b.setAutoEnterEnabled(player?.isPlaying == true)
        b.setSeamlessResizeEnabled(true)
    }
    return b.build()
}

fun pipSupported(context: Context): Boolean =
    context.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)

private fun Context.activity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.activity()
    else -> null
}

/**
 * Lets the screen's player shrink into Picture in Picture when the viewer swipes home or presses
 * the home button while it plays (phones and tablets; not TV). The window gets play and pause
 * from a media session, and closing the window pauses the player.
 */
@Composable
fun PipWhilePlaying(player: Player, tv: Boolean) {
    val context = LocalContext.current
    // the app's own lifecycle: the screen's lifecycle also stops when the player is minimised, which must not pause it
    val lifecycle = (context.activity() as? androidx.lifecycle.LifecycleOwner)?.lifecycle ?: LocalLifecycleOwner.current.lifecycle
    DisposableEffect(player, tv) {
        val activity = context.activity()
        val host = activity as? PipHost
        if (tv || host == null || !pipSupported(context)) return@DisposableEffect onDispose { }
        host.pipPlayer = player
        host.updatePip()
        val listener = object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) = host.updatePip()
            override fun onVideoSizeChanged(videoSize: VideoSize) = host.updatePip()
        }
        player.addListener(listener)
        // play and pause in the Picture in Picture window come from the app's media session
        val session = runCatching { MediaSession.Builder(context, player).setId("video-${System.identityHashCode(player)}").build() }.getOrNull()
        // The window closed (it stops the activity without leaving Picture in Picture first)
        val stopped = LifecycleEventObserver { _, e ->
            if (e == Lifecycle.Event.ON_STOP && !activity.isInPictureInPictureMode) player.pause()
        }
        lifecycle.addObserver(stopped)
        onDispose {
            lifecycle.removeObserver(stopped)
            player.removeListener(listener)
            session?.release()
            if (host.pipPlayer === player) host.pipPlayer = null
            host.updatePip()
        }
    }
}
