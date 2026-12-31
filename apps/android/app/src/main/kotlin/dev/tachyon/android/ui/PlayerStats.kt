package dev.tachyon.android.ui

import android.os.Build
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.analytics.AnalyticsListener
import androidx.media3.exoplayer.source.LoadEventInfo
import androidx.media3.exoplayer.source.MediaLoadData
import dev.tachyon.android.BuildConfig
import dev.tachyon.android.data.PlaySession
import dev.tachyon.android.util.PlaybackStats
import kotlinx.coroutines.delay

/** Listens to one ExoPlayer for the numbers the "Stats for nerds" panel shows. Cheap: it only counts. */
internal class PlayerStatsCollector(private val player: ExoPlayer) : AnalyticsListener {
    private val meter = PlaybackStats.ThroughputMeter()
    private val stalls = PlaybackStats.StallCounter()
    private var estimateBps: Long? = null
    private var dropped = 0
    private var decoder: String? = null
    private var lastError: String? = null
    private var played = false

    fun attach() { player.addAnalyticsListener(this) }
    fun detach() { player.removeAnalyticsListener(this) }

    override fun onLoadCompleted(eventTime: AnalyticsListener.EventTime, loadEventInfo: LoadEventInfo, mediaLoadData: MediaLoadData) {
        // pieces of the video and audio themselves, not playlists
        if (mediaLoadData.dataType == C.DATA_TYPE_MEDIA) meter.add(loadEventInfo.bytesLoaded, loadEventInfo.loadDurationMs, System.currentTimeMillis())
    }
    override fun onBandwidthEstimate(eventTime: AnalyticsListener.EventTime, totalLoadTimeMs: Int, totalBytesLoaded: Long, bitrateEstimate: Long) { estimateBps = bitrateEstimate }
    override fun onDroppedVideoFrames(eventTime: AnalyticsListener.EventTime, droppedFrames: Int, elapsedMs: Long) { dropped += droppedFrames }
    override fun onVideoDecoderInitialized(eventTime: AnalyticsListener.EventTime, decoderName: String, initializedTimestampMs: Long, initializationDurationMs: Long) { decoder = decoderName }
    override fun onPlayerError(eventTime: AnalyticsListener.EventTime, error: PlaybackException) { lastError = error.errorCodeName }
    override fun onPlaybackStateChanged(eventTime: AnalyticsListener.EventTime, state: Int) {
        val now = System.currentTimeMillis()
        when (state) {
            Player.STATE_BUFFERING -> if (played) stalls.begin(now)
            Player.STATE_READY -> { played = true; stalls.end(now) }
            else -> stalls.end(now)
        }
    }

    /** Reads the player now. Call on the main thread. */
    fun read(app: String, device: String, screen: String?, subtitle: String?, output: String? = null): PlaybackStats.Live {
        val now = System.currentTimeMillis()
        val v = player.videoFormat
        val a = player.audioFormat
        val level = v?.let { if (it.averageBitrate > 0) it.averageBitrate else it.peakBitrate }?.takeIf { it > 0 }?.toLong()
        return PlaybackStats.Live(
            playerName = "ExoPlayer (Media3)",
            decoder = PlaybackStats.decoderKind(decoder),
            videoWidth = v?.width?.takeIf { it > 0 }, videoHeight = v?.height?.takeIf { it > 0 },
            videoCodec = v?.sampleMimeType?.substringAfter('/')?.uppercase()?.let { if (it == "AVC") "H.264" else it },
            frameRate = v?.frameRate?.takeIf { it > 0f },
            hdr = PlaybackStats.hdrName(v?.colorInfo?.colorTransfer),
            audioCodec = PlaybackStats.audioName(a?.sampleMimeType),
            audioChannels = a?.channelCount?.takeIf { it > 0 }, audioLanguage = a?.language,
            levelBps = level,
            throughputBps = meter.bitsPerSecond(now), estimateBps = estimateBps,
            bufferAheadMs = player.totalBufferedDuration,
            droppedFrames = dropped, stalls = stalls.count, stalledMs = stalls.totalAt(now),
            lastError = lastError ?: player.playerError?.errorCodeName,
            subtitle = subtitle, app = app, device = device, screen = screen, output = output,
        )
    }
}

/** The picture size the display is set to (what is sent to the TV), e.g. 3840×2160; null when Android does not say. */
@Suppress("DEPRECATION")
private fun displayOutput(context: android.content.Context): String? = runCatching {
    val wm = context.getSystemService(android.content.Context.WINDOW_SERVICE) as android.view.WindowManager
    wm.defaultDisplay.mode.let { "${it.physicalWidth}×${it.physicalHeight}" }
}.getOrNull()

/** "Stats for nerds": what is playing, how it is delivered and how it is going, refreshed every second. */
@Composable
internal fun StatsPanel(session: PlaySession, collector: PlayerStatsCollector, subtitle: () -> String?, tv: Boolean, onClose: () -> Unit) {
    val context = LocalContext.current
    val flavour = if (BuildConfig.VERSION_NAME.endsWith("-firetv")) "Fire TV" else if (tv) "Android TV" else "Android"
    val app = "$flavour ${BuildConfig.VERSION_NAME.removeSuffix("-firetv")}"
    val device = "${Build.MANUFACTURER} ${Build.MODEL}".trim()
    val screen = remember { context.resources.displayMetrics.let { "${it.widthPixels}×${it.heightPixels}" } }
    val output = remember { displayOutput(context) }
    val sections by produceState(emptyList<PlaybackStats.Section>(), session.id) {
        while (true) {
            value = PlaybackStats.sections(session, collector.read(app, device, screen, subtitle(), output))
            delay(1000)
        }
    }
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    val clipboard = LocalClipboardManager.current
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(copied) { if (copied) { delay(1500); copied = false } }
    // Never taller than the screen less the system bars: the title and buttons stay put, the numbers scroll.
    BoxWithConstraints(Modifier.safeDrawingPadding()) {
        val maxH = PlayerOverflow.statsMaxHeight(maxHeight.value).dp
        val w = minOf(if (tv) 680.dp else 360.dp, maxWidth - 48.dp)
        Column(
            Modifier.padding(24.dp).width(w).heightIn(max = maxH).glass(RoundedCornerShape(24.dp), GlassWeight.Thick).padding(16.dp).trapFocus()
                .pointerInput(Unit) { detectTapGestures { } },
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // the buttons come first so a remote reaches them without scrolling
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Stats for nerds", color = TColors.Text, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 16.sp, modifier = Modifier.weight(1f))
                if (!tv) TButton(if (copied) "Copied" else "Copy", { clipboard.setText(AnnotatedString(PlaybackStats.text(sections))); copied = true })
                TButton("Close", onClose, modifier = Modifier.focusRequester(first))
            }
            Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (tv) {
                    Row(horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) { sections.take(2).forEach { StatsSection(it) } }
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) { sections.drop(2).forEach { StatsSection(it) } }
                    }
                } else {
                    sections.forEach { StatsSection(it) }
                }
            }
        }
    }
}

@Composable
private fun StatsSection(sec: PlaybackStats.Section) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(sec.title, color = LocalAccent.current, fontWeight = FontWeight.SemiBold, fontSize = 12.sp)
        val line = TextStyle(fontSize = 11.sp, lineHeight = 14.sp, fontFeatureSettings = "tnum")
        sec.rows.forEach { (k, v) ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Top) {
                Text(k, color = TColors.Ink2, style = line, modifier = Modifier.width(92.dp), maxLines = 1)
                Text(v, color = TColors.Text, style = line, modifier = Modifier.weight(1f), maxLines = 3, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}
