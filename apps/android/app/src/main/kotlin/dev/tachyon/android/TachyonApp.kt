package dev.tachyon.android

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import android.app.UiModeManager
import android.content.Context
import android.content.res.Configuration
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.request.crossfade
import dev.tachyon.android.data.ApiClient
import dev.tachyon.android.data.Settings
import dev.tachyon.android.data.SettingsStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/** Manual DI: one store, one API client, one settings snapshot. */
class AppContainer(private val context: Context) {
    /** For finding servers on the home network. */
    val appContext: Context get() = context.applicationContext
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    /** The video playing now, kept alive outside the player screen so it can shrink into a floating window. */
    val videoHold = dev.tachyon.android.ui.VideoHold()
    /** A profile was picked since the app started: "Who's watching?" shows once per start. */
    var pickedThisLaunch by mutableStateOf(false)
    /** The app has got past starting up (the default profile only applies then). */
    var startChecked by mutableStateOf(false)
    /** Home's Top 10 row opens New & Hot on this service and kind (is it films); read once by that screen. */
    var newHotTop: Pair<String, Boolean>? = null
    val store = SettingsStore(context)
    /** Goes up when the profile's hide list changes: Home, the libraries and Search read again. */
    var hiddenVersion by mutableStateOf(0)
    /** Goes up when the server has saved where a play session stopped: Home's Continue watching reads again. */
    var playedVersion by mutableStateOf(0)

    private val _settings = MutableStateFlow<Settings?>(null)
    /** null until DataStore has delivered its first value. */
    val settings: StateFlow<Settings?> = _settings

    val api = ApiClient(conn = { _settings.value?.conn ?: dev.tachyon.android.data.Conn("") })

    init {
        // what the rows showed, sent every 20 seconds (see Impressions)
        scope.launch {
            while (true) {
                kotlinx.coroutines.delay(20_000)
                if (_settings.value?.conn?.token.isNullOrBlank()) continue
                dev.tachyon.android.data.Impressions.take()?.let { body -> runCatching { api.reportImpressions(body) } }
            }
        }
    }

    val audio = dev.tachyon.android.audio.AudioHub(context.applicationContext, scope, api) { _settings.value?.conn ?: dev.tachyon.android.data.Conn("") }

    private val detectedProfile: dev.tachyon.android.data.DeviceProfile by lazy {
        val dm = context.getSystemService(Context.DISPLAY_SERVICE) as android.hardware.display.DisplayManager
        dev.tachyon.android.data.Capabilities.detect(dm.getDisplay(android.view.Display.DEFAULT_DISPLAY))
    }

    /** Whether the audio output right now (HDMI, ARC, eARC) takes surround sound; read fresh each time. */
    fun surroundOutput(): Boolean = dev.tachyon.android.data.Capabilities.surroundOutput(context)

    /** What this device plays, as sent with every play request: surround when "Keep surround sound" is On, or Automatic and the output takes it; else stereo. */
    val deviceProfile: dev.tachyon.android.data.DeviceProfile
        get() = dev.tachyon.android.data.Capabilities.withSurround(
            detectedProfile,
            dev.tachyon.android.data.Capabilities.keepSurround(_settings.value?.keepSurround, surroundOutput()),
        )

    /** Offline downloads: the local library, the copy jobs and offline progress sync. */
    val offline: dev.tachyon.android.offline.OfflineController by lazy {
        dev.tachyon.android.offline.OfflineController(
            context.applicationContext, scope, api,
            dev.tachyon.android.data.OfflineStore(java.io.File(context.filesDir, "offline")),
            dev.tachyon.android.offline.Connectivity(context.applicationContext),
            wifiOnly = { _settings.value?.downloadWifiOnly ?: true },
            profile = { deviceProfile },
        )
    }

    /** Google Cast sender (phones only); initialised on first use. */
    val cast by lazy { dev.tachyon.android.cast.CastController(context.applicationContext) }

    /** Looks for a newer build on the public release; see Settings > App updates. */
    val updater: dev.tachyon.android.data.AppUpdater by lazy {
        dev.tachyon.android.data.AppUpdater(context.applicationContext, scope, fireTv = dev.tachyon.android.BuildConfig.FIRE_TV, tv = isTv, running = dev.tachyon.android.BuildConfig.VERSION_CODE)
    }

    val isTv: Boolean = (context.getSystemService(Context.UI_MODE_SERVICE) as? UiModeManager)
        ?.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION ||
        context.packageManager.hasSystemFeature("android.software.leanback") ||
        context.packageManager.hasSystemFeature("amazon.hardware.fire_tv") ||
        dev.tachyon.android.BuildConfig.FIRE_TV

    // Last, after every property above exists: the scope runs on Main.immediate, so a launch
    // from here runs at once. Above the `offline` property it read a delegate that wasn't made
    // yet, and the app closed on every start.
    init {
        scope.launch { store.flow.collect { _settings.value = it } }
        // Start the offline machinery early so progress watched offline is sent as soon as the network is back.
        scope.launch { offline }
        // The codec list takes long to read on a weak TV and Play needs it: read it now, off the main thread,
        // instead of freezing the screen the first time Play is pressed.
        scope.launch(Dispatchers.Default) { detectedProfile }
        scope.launch { updater.checkIfDue() }
        api.onUnauthorized = { scope.launch { store.signOut() } }
    }
}

class TachyonApp : Application(), SingletonImageLoader.Factory {
    lateinit var container: AppContainer
        private set

    override fun onCreate() {
        super.onCreate()
        container = AppContainer(this)
    }

    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context).crossfade(true).build()
}
