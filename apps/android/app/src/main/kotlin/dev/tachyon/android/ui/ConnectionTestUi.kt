package dev.tachyon.android.ui

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.ApiClient
import dev.tachyon.android.data.ConnectionLogic
import dev.tachyon.android.data.ConnectionResult
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.withTimeoutOrNull
import java.io.IOException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * The connection test: this device to the server (delay and download speed), then, for a title,
 * the server to where that title is stored. The server says which part is slow.
 */
class ConnectionTester(private val api: ApiClient, private val scope: CoroutineScope) {
    sealed interface State {
        data object Idle : State
        data class Running(val line: String) : State
        data class Done(val result: ConnectionResult) : State
        data class Failed(val message: String) : State
    }

    var state by mutableStateOf<State>(State.Idle); private set
    private var job: Job? = null

    /** Tests the link to [titleId], or to the title played last when [useLastPlayed]. */
    fun start(titleId: String?, useLastPlayed: Boolean = false) {
        if (state is State.Running) return
        job = scope.launch {
            try {
                coroutineScope {
                    // the title played last is looked up while the device is measured
                    val last = if (titleId == null && useLastPlayed) async { api.connectionSampleTitle() } else null
                    state = State.Running("Measuring the delay…")
                    val pings = mutableListOf<Double>()
                    val pingStart = System.nanoTime()
                    while (pings.size < ConnectionLogic.PINGS && (pings.isEmpty() || (System.nanoTime() - pingStart) / 1_000_000 < ConnectionLogic.PING_BUDGET_MS)) {
                        val t = System.nanoTime()
                        api.connectionPing()
                        pings += (System.nanoTime() - t) / 1e6
                    }
                    val ping = ConnectionLogic.median(pings)
                    state = State.Running("Measuring the download speed…")
                    val began = System.nanoTime()
                    val reads = mutableListOf<Pair<Long, Long>>()
                    var mbps = 0.0
                    while (reads.isEmpty() || ConnectionLogic.moreReads(reads.size, (System.nanoTime() - began) / 1_000_000, mbps)) {
                        val left = maxOf(300L, ConnectionLogic.DOWNLOAD_BUDGET_MS - (System.nanoTime() - began) / 1_000_000)
                        reads += api.connectionDownload(8L * 1024 * 1024, left)
                        mbps = ConnectionLogic.mbps(reads)
                    }
                    val pingMs = Math.round(ping)
                    // the device's own verdict is fetched while the server reads from the source
                    val deviceVerdict = async { api.connectionVerdict(mbps, pingMs).verdict }
                    var id = titleId
                    var name: String? = null
                    last?.await()?.let { id = it.titleId; name = it.name }
                    val title = id?.let {
                        state = State.Running("Testing the server's link to where this is stored…")
                        withTimeoutOrNull(ConnectionLogic.TITLE_TEST_MS) { api.titleConnectionTest(it, mbps, pingMs) }
                            ?: throw IOException("The server took too long to read this from where it is stored.")
                    }
                    state = State.Done(ConnectionResult(mbps, ping, deviceVerdict.await(), title, name))
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                state = State.Failed(ConnectionLogic.errorText(e.message))
            }
        }
    }

    fun reset() { job?.cancel(); state = State.Idle }
}

/** The button, progress and result of a [ConnectionTester]; used in Settings, a dialog and the player. */
@Composable
fun ConnectionTestRows(t: ConnectionTester, titleId: String?, useLastPlayed: Boolean = false, startLabel: String = "Run connection test", modifier: Modifier = Modifier, buttonModifier: Modifier = Modifier) {
    val tv = LocalIsTv.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        when (val s = t.state) {
            is ConnectionTester.State.Idle -> {}
            is ConnectionTester.State.Running -> Text(s.line, color = TColors.Muted, fontSize = if (tv) 16.sp else 13.sp)
            is ConnectionTester.State.Failed -> Text(s.message, color = Color(0xFFFF8A80), fontSize = if (tv) 16.sp else 13.sp)
            is ConnectionTester.State.Done -> {
                Text(s.result.verdict.text, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 18.sp else 15.sp)
                ConnectionLogic.lines(s.result).forEach { (k, v) ->
                    Column {
                        Text(k, color = TColors.Muted, fontSize = if (tv) 14.sp else 12.sp)
                        Text(v, fontSize = if (tv) 16.sp else 13.sp)
                    }
                }
            }
        }
        val running = t.state is ConnectionTester.State.Running
        TButton(
            when { running -> "Testing…"; t.state is ConnectionTester.State.Idle -> startLabel; else -> "Test again" },
            { t.start(titleId, useLastPlayed) }, buttonModifier, primary = true, enabled = !running,
        )
    }
}

/** "Test playback connection" from a title page: runs on its own and shows the result. */
@Composable
fun ConnectionTestDialog(app: dev.tachyon.android.AppContainer, titleId: String, onDismiss: () -> Unit) {
    val scope = rememberCoroutineScope()
    val tester = remember(titleId) { ConnectionTester(app.api, scope) }
    DisposableEffect(tester) { onDispose { tester.reset() } }
    TDialog("Test playback connection", onDismiss) {
        Text(
            "Checks your connection to Tachyon and Tachyon's connection to where this is stored, and tells you which one is slow. It takes about 15 seconds and does not start playback.",
            color = TColors.Muted, fontSize = 13.sp,
        )
        ConnectionTestRows(tester, titleId, startLabel = "Start the test")
        TButton("Close", onDismiss)
    }
    LaunchedEffect(titleId) { tester.start(titleId) }
}
