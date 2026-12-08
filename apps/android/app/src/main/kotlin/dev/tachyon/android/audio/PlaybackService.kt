@file:OptIn(androidx.media3.common.util.UnstableApi::class)

package dev.tachyon.android.audio

import android.app.PendingIntent
import android.content.Intent
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import dev.tachyon.android.MainActivity
import kotlin.math.pow

/**
 * Background audio: one ExoPlayer holding the music / audiobook queue, exposed through a
 * [MediaSession] so the system draws the notification and lock-screen controls and Bluetooth and
 * Assistant can drive it. ExoPlayer plays consecutive items gaplessly (it reads the encoder delay and
 * padding itself), so the whole queue is loaded up front rather than switched by hand.
 */
class PlaybackService : MediaSessionService() {
    private var session: MediaSession? = null

    override fun onCreate() {
        super.onCreate()
        val player = ExoPlayer.Builder(this)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build(), true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .build()
        player.addListener(object : Player.Listener {
            override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
                player.volume = replayGainVolume(mediaItem?.mediaMetadata?.extras?.getDouble(EXTRA_GAIN_DB, Double.NaN))
            }
        })
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        session = MediaSession.Builder(this, player).setSessionActivity(open).build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = session

    override fun onTaskRemoved(rootIntent: Intent?) {
        val p = session?.player
        if (p == null || !p.playWhenReady || p.mediaItemCount == 0) stopSelf()
    }

    override fun onDestroy() {
        session?.run { player.release(); release() }
        session = null
        super.onDestroy()
    }

    companion object {
        const val EXTRA_GAIN_DB = "tachyon.gainDb"

        /** ReplayGain can only attenuate through player volume; a positive gain is capped at full volume. */
        fun replayGainVolume(gainDb: Double?): Float =
            if (gainDb == null || gainDb.isNaN()) 1f else 10.0.pow(gainDb / 20.0).toFloat().coerceIn(0.05f, 1f)
    }
}
