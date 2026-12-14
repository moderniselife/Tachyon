package dev.tachyon.android.cast

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.mediarouter.media.MediaRouter
import com.google.android.gms.cast.MediaInfo
import com.google.android.gms.cast.MediaLoadRequestData
import com.google.android.gms.cast.MediaMetadata
import com.google.android.gms.cast.MediaSeekOptions
import com.google.android.gms.cast.MediaTrack
import com.google.android.gms.cast.framework.CastContext
import com.google.android.gms.cast.framework.CastSession
import com.google.android.gms.cast.framework.OptionsProvider
import com.google.android.gms.cast.framework.SessionManagerListener
import com.google.android.gms.cast.framework.CastOptions
import com.google.android.gms.cast.framework.SessionProvider
import com.google.android.gms.cast.framework.media.RemoteMediaClient
import com.google.android.gms.common.images.WebImage
import dev.tachyon.android.data.CastLogic

/** Registered in the manifest; points the Cast framework at the Default Media Receiver. */
class CastOptionsProvider : OptionsProvider {
    override fun getCastOptions(context: Context): CastOptions =
        CastOptions.Builder().setReceiverApplicationId(
            CastLogic.receiverId(context.getSharedPreferences(CastLogic.PREFS, Context.MODE_PRIVATE).getString(CastLogic.KEY_APP_ID, null)),
        ).build()

    override fun getAdditionalSessionProviders(context: Context): List<SessionProvider>? = null
}

data class CastRoute(val id: String, val name: String)

/**
 * Google Cast sender for the phone player. Routes are listed through MediaRouter and chosen with a
 * Compose menu (no MediaRouteButton, which needs an AppCompat theme); the Cast framework starts the
 * session itself when a Cast route is selected.
 */
class CastController(private val appContext: Context) {
    /** Cast is usable: Google Play services are present and CastContext started. */
    var available by mutableStateOf(false); private set
    var connected by mutableStateOf(false); private set
    var deviceName by mutableStateOf<String?>(null); private set
    var deviceModel by mutableStateOf<String?>(null); private set
    var routes by mutableStateOf<List<CastRoute>>(emptyList()); private set

    private var castContext: CastContext? = null
    private var router: MediaRouter? = null
    private var started = false

    private val routerCallback = object : MediaRouter.Callback() {
        override fun onRouteAdded(r: MediaRouter, route: MediaRouter.RouteInfo) = refreshRoutes()
        override fun onRouteRemoved(r: MediaRouter, route: MediaRouter.RouteInfo) = refreshRoutes()
        override fun onRouteChanged(r: MediaRouter, route: MediaRouter.RouteInfo) = refreshRoutes()
    }

    private val sessionListener = object : SessionManagerListener<CastSession> {
        override fun onSessionStarting(s: CastSession) {}
        override fun onSessionStarted(s: CastSession, id: String) = sync()
        override fun onSessionStartFailed(s: CastSession, error: Int) = sync()
        override fun onSessionEnding(s: CastSession) {}
        override fun onSessionEnded(s: CastSession, error: Int) = sync()
        override fun onSessionResuming(s: CastSession, id: String) {}
        override fun onSessionResumed(s: CastSession, wasSuspended: Boolean) = sync()
        override fun onSessionResumeFailed(s: CastSession, error: Int) = sync()
        override fun onSessionSuspended(s: CastSession, reason: Int) = sync()
    }

    /** Start discovery. Safe to call repeatedly; does nothing when Play services are missing. */
    fun start() {
        if (started) return
        started = true
        try {
            val ctx = CastContext.getSharedInstance(appContext)
            castContext = ctx
            router = MediaRouter.getInstance(appContext)
            ctx.sessionManager.addSessionManagerListener(sessionListener, CastSession::class.java)
            ctx.mergedSelector?.let { router?.addCallback(it, routerCallback, MediaRouter.CALLBACK_FLAG_REQUEST_DISCOVERY) }
            available = true
            refreshRoutes()
            sync()
        } catch (_: Throwable) {
            available = false
        }
    }

    /** Stop discovery (the player screen is gone). An existing session keeps running unless [endSession]. */
    fun stop(endSession: Boolean = false) {
        if (!started) return
        started = false
        runCatching { router?.removeCallback(routerCallback) }
        runCatching { castContext?.sessionManager?.removeSessionManagerListener(sessionListener, CastSession::class.java) }
        if (endSession) runCatching { castContext?.sessionManager?.endCurrentSession(true) }
        connected = false; deviceName = null; deviceModel = null; routes = emptyList()
    }

    private fun refreshRoutes() {
        val r = router ?: return
        val sel = castContext?.mergedSelector ?: return
        routes = r.routes.filter { !it.isDefault && it.isEnabled && it.matchesSelector(sel) }.map { CastRoute(it.id, it.name) }
    }

    private fun sync() {
        val s = castContext?.sessionManager?.currentCastSession
        connected = s?.isConnected == true
        deviceName = if (connected) s?.castDevice?.friendlyName else null
        deviceModel = if (connected) s?.castDevice?.modelName else null
    }

    fun selectRoute(id: String) {
        val r = router ?: return
        r.routes.firstOrNull { it.id == id }?.let { r.selectRoute(it) }
    }

    /** Ends the Cast session and goes back to the phone speaker. */
    fun disconnect() {
        runCatching { castContext?.sessionManager?.endCurrentSession(true) }
        runCatching { router?.unselect(MediaRouter.UNSELECT_REASON_STOPPED) }
        sync()
    }

    private val remote: RemoteMediaClient? get() = castContext?.sessionManager?.currentCastSession?.remoteMediaClient

    val playing: Boolean get() = remote?.isPlaying == true
    val position: Long get() = remote?.approximateStreamPosition ?: 0L
    val ended: Boolean get() = remote?.playerState == com.google.android.gms.cast.MediaStatus.PLAYER_STATE_IDLE &&
        remote?.idleReason == com.google.android.gms.cast.MediaStatus.IDLE_REASON_FINISHED

    fun load(
        source: CastLogic.Source, tracks: List<CastLogic.TextTrack>, activeTrackIds: List<Int>,
        title: String, subtitle: String?, image: String?, startMs: Long,
    ): Boolean {
        val rmc = remote ?: return false
        val md = MediaMetadata(MediaMetadata.MEDIA_TYPE_MOVIE).apply {
            putString(MediaMetadata.KEY_TITLE, title)
            subtitle?.let { putString(MediaMetadata.KEY_SUBTITLE, it) }
            image?.let { addImage(WebImage(android.net.Uri.parse(it))) }
        }
        val builder = MediaInfo.Builder(source.url)
            .setContentType(source.contentType)
            .setStreamType(MediaInfo.STREAM_TYPE_BUFFERED)
            .setMetadata(md)
            .setMediaTracks(tracks.map { t ->
                MediaTrack.Builder(t.trackId.toLong(), MediaTrack.TYPE_TEXT)
                    .setContentId(t.url).setContentType("text/vtt")
                    .setSubtype(if (t.forced) MediaTrack.SUBTYPE_CAPTIONS else MediaTrack.SUBTYPE_SUBTITLES)
                    .setName(t.name).setLanguage(t.language).build()
            })
        if (source.hls) builder.setHlsSegmentFormat("fmp4").setHlsVideoSegmentFormat("fmp4")
        val req = MediaLoadRequestData.Builder()
            .setMediaInfo(builder.build()).setAutoplay(true).setCurrentTime(startMs)
            .setActiveTrackIds(activeTrackIds.map { it.toLong() }.toLongArray()).build()
        rmc.load(req)
        return true
    }

    fun togglePlay() { remote?.togglePlayback() }
    fun seek(ms: Long) { remote?.seek(MediaSeekOptions.Builder().setPosition(ms).build()) }
    fun setActiveTracks(ids: List<Int>) { remote?.setActiveMediaTracks(ids.map { it.toLong() }.toLongArray()) }
}
