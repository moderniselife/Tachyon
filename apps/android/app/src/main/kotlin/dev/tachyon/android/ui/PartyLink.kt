package dev.tachyon.android.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.tachyon.android.data.ApiClient
import dev.tachyon.android.data.ApiException
import dev.tachyon.android.data.Party
import dev.tachyon.android.data.PartySync
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** The watch party this app is in (joined from a code, or started in the player). */
object ActiveParty {
    var code: String? = null
    var titleId: String? = null
    var version: Long? = null
    /** A Live TV party (the Live TV player's; the film player leaves it alone). */
    var live = false
    fun set(code: String, titleId: String, version: Long?, live: Boolean = false) { this.code = code; this.titleId = titleId; this.version = version; this.live = live }
    fun clear() { code = null; titleId = null; version = null; live = false }
}

/** What the party needs from the player on screen. */
interface PartyPlayer {
    /** The stream is open (and the resume position applied), so its position means something. */
    fun ready(): Boolean
    fun positionMs(): Long
    fun paused(): Boolean
    fun buffering(): Boolean
    fun seek(ms: Long)
    fun play()
    fun pause()
}

/**
 * Keeps the player in step with [ActiveParty]: a beat every two seconds says where we are and
 * follows where the party is; the viewer's own play / pause / seek go out through [local].
 */
class PartyLink(private val api: ApiClient, private val scope: CoroutineScope, private val currentTitle: () -> String, private val openTitle: (String) -> Unit) {
    var party by mutableStateOf<Party?>(null); private set
    var note by mutableStateOf<String?>(null)
    /** A new player (a new title, or the stream restarted): its own start-up play and seek aren't
     *  the viewer's, so nothing goes to the party until a beat has put it in step. */
    var player: PartyPlayer? = null
        set(value) { field = value; settled = false }
    private var settled = false
    private var job: Job? = null
    private var first = true
    private var busy = 0
    private var quietPlay = 0
    private var quietPause = 0
    private var quietSeek = 0
    private var quietReset = 0L

    val active get() = ActiveParty.code != null && !ActiveParty.live

    fun resume() { if (ActiveParty.code != null && !ActiveParty.live && job?.isActive != true) loop() }

    suspend fun start(positionMs: Long, playing: Boolean) {
        val p = api.createParty(currentTitle(), positionMs, playing)
        ActiveParty.set(p.code, p.titleId, p.version)
        first = false
        settled = true
        party = p
        note = null
        loop()
    }

    fun leave() {
        val c = ActiveParty.code ?: return
        ActiveParty.clear()
        job?.cancel()
        party = null
        scope.launch { runCatching { api.leaveParty(c) } }
    }

    /** The viewer pressed play / pause or seeked (any control, remote or gesture). */
    fun local(kind: String, playing: Boolean, positionMs: Long) {
        if (ActiveParty.code == null || !settled) return
        when (kind) {
            "play" -> if (quietPlay > 0) { quietPlay--; return }
            "pause" -> if (quietPause > 0) { quietPause--; return }
            "seek" -> if (quietSeek > 0) { quietSeek--; return }
        }
        scope.launch { send(playing, positionMs, null) }
    }

    private suspend fun send(playing: Boolean, positionMs: Long, moveTo: String?) {
        val c = ActiveParty.code ?: return
        busy++
        try {
            keep(api.partyControl(c, playing, positionMs, moveTo))
        } catch (e: Exception) {
            lost(e)
        } finally {
            busy--
        }
    }

    private fun keep(p: Party) {
        ActiveParty.set(p.code, p.titleId, p.version)
        party = p
    }

    private fun lost(e: Exception) {
        if (e is ApiException && e.status == 404) {
            ActiveParty.clear()
            party = null
            note = "The watch party has ended."
            job?.cancel()
        }
    }

    private fun loop() {
        job?.cancel()
        job = scope.launch {
            while (isActive && ActiveParty.code != null && !ActiveParty.live) {
                beat()
                if (System.currentTimeMillis() - quietReset > 8000) { quietPlay = 0; quietPause = 0; quietSeek = 0; quietReset = System.currentTimeMillis() }
                delay(2000)
            }
        }
    }

    private suspend fun beat() {
        val c = ActiveParty.code ?: return
        val pl = player ?: return
        if (!pl.ready()) return
        val t0 = System.currentTimeMillis()
        val p = try { api.partyBeat(c, pl.positionMs(), pl.buffering()) } catch (e: Exception) { lost(e); return }
        if (busy > 0) return
        val title = currentTitle()
        val lv = if (first && p.titleId == title) null else ActiveParty.version
        first = false
        val step = PartySync.step(p, title, pl.positionMs(), pl.paused(), lv, ActiveParty.titleId, (System.currentTimeMillis() - t0) / 2)
        when {
            step.open != null -> { keep(p); first = true; openTitle(step.open) }
            step.announce -> send(!pl.paused(), pl.positionMs(), title)
            else -> {
                step.seekMs?.let { quietSeek++; pl.seek(it) }
                when (step.play) {
                    true -> { quietPlay++; pl.play() }
                    false -> { quietPause++; pl.pause() }
                    null -> {}
                }
                keep(p)
            }
        }
        settled = true
    }
}
