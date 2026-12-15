package dev.tachyon.android.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** Which libraries and optional features the server offers; drives the navigation entries. */
class FeaturesVm(private val app: AppContainer) : ViewModel() {
    var libraries by mutableStateOf<Load<List<Library>>>(Load.Loading); private set
    var liveEnabled by mutableStateOf(false); private set
    /** GET /requests/status: the Requests screen exists only when Seerr is connected. */
    var requestsEnabled by mutableStateOf(false); private set
    /** GET /youtube/status: YouTube shows when the server has it and the profile may use it. */
    var youtubeEnabled by mutableStateOf(false); private set
    init { refresh() }
    fun refresh() {
        viewModelScope.launch { libraries = loading { app.api.libraries() } }
        viewModelScope.launch { liveEnabled = runCatching { app.api.liveStatus().enabled }.getOrDefault(false) }
        viewModelScope.launch { requestsEnabled = runCatching { RequestLogic.visible(app.api.requestsStatus()) }.getOrDefault(false) }
        viewModelScope.launch { youtubeEnabled = runCatching { app.api.youtubeStatus().visible }.getOrDefault(false) }
    }
}

/** Cursor-paged list for grids: watchlist, collection titles, artists, albums, photos, books. */
class PagedListVm<T>(private val fetch: suspend (String?) -> Page<T>) : ViewModel() {
    var items by mutableStateOf<List<T>>(emptyList()); private set
    var loading by mutableStateOf(false); private set
    var error by mutableStateOf<String?>(null); private set
    var done by mutableStateOf(false); private set
    private val pager = Pager(fetch)
    private var job: Job? = null

    init { loadMore() }

    fun reload() {
        job?.cancel(); pager.reset(); items = emptyList(); done = false; error = null; loadMore()
    }

    fun loadMore() {
        if (pager.loading || pager.done) return
        job = viewModelScope.launch {
            loading = true
            try { pager.loadMore(); items = pager.items; done = pager.done; error = null }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { error = friendly(e) }
            finally { loading = false }
        }
    }
}

/** One-shot load with refresh; used by detail screens. */
class LoadVm<T>(private val fetch: suspend () -> T) : ViewModel() {
    var state by mutableStateOf<Load<T>>(Load.Loading); private set
    init { refresh() }
    fun refresh() { viewModelScope.launch { state = loading { fetch() } } }
    fun <R> mutate(block: suspend () -> R, after: (R) -> Unit = {}) {
        viewModelScope.launch { runCatching { block() }.onSuccess { after(it); refresh() } }
    }
}

/** Starts a server play queue and reports the first item, for "Play all" / "Shuffle". */
suspend fun AppContainer.startQueue(req: QueueRequest): PlayQueue? = runCatching { api.createQueue(req) }.getOrNull()

class TitleActionsVm(private val app: AppContainer, private val id: String) : ViewModel() {
    var inWatchlist by mutableStateOf<Boolean?>(null)
    var favorite by mutableStateOf<Boolean?>(null)
    var playlists by mutableStateOf<List<PlaylistSummary>>(emptyList()); private set
    var message by mutableStateOf<String?>(null)

    // Ask the server to get the file ready while the page is read, so Play starts at once.
    init { viewModelScope.launch { runCatching { app.api.warm(id) } } }

    fun sync(d: TitleDetail) { inWatchlist = d.inWatchlist; favorite = d.favorite }

    fun toggleWatchlist() {
        val on = !(inWatchlist ?: false)
        inWatchlist = on
        viewModelScope.launch { runCatching { app.api.setWatchlist(id, on) }.onFailure { inWatchlist = !on } }
    }

    fun toggleFavorite() {
        val on = !(favorite ?: false)
        favorite = on
        viewModelScope.launch { runCatching { app.api.setFavorite(id, on) }.onFailure { favorite = !on } }
    }

    /** What "Report a problem" offers. */
    var problems by mutableStateOf<List<dev.tachyon.android.data.IssueProblem>>(emptyList()); private set

    fun loadProblems() {
        if (problems.isNotEmpty()) return
        viewModelScope.launch { problems = runCatching { app.api.issueProblems() }.getOrDefault(emptyList()) }
    }

    fun report(targetId: String, problem: dev.tachyon.android.data.IssueProblem, note: String?) {
        viewModelScope.launch {
            message = runCatching { app.api.reportIssue(targetId, problem.key, note) }
                .fold({ "Thanks. Your report (${problem.label.lowercase()}) was sent." }, { friendly(it) })
        }
    }

    fun markWrongLanguage(targetId: String, label: String) {
        viewModelScope.launch {
            message = runCatching { app.api.markWrongLanguage(targetId) }.fold({ it.summary(label) }, { friendly(it) })
        }
    }

    fun trailer(onKey: (String) -> Unit) {
        viewModelScope.launch {
            runCatching { app.api.titleTrailer(id) }.fold({ onKey(it) }, { message = "There's no trailer for this one." })
        }
    }

    fun loadPlaylists() { viewModelScope.launch { playlists = runCatching { app.api.playlists() }.getOrDefault(emptyList()) } }

    fun addToPlaylist(playlistId: String) {
        viewModelScope.launch {
            message = runCatching { app.api.addToPlaylist(playlistId, listOf(id)) }.fold({ "Added to playlist" }, { friendly(it) })
        }
    }

    fun createPlaylist(name: String) {
        if (name.isBlank()) return
        viewModelScope.launch {
            message = runCatching { app.api.createPlaylist(name.trim(), listOf(id)) }.fold({ "Created \"${name.trim()}\"" }, { friendly(it) })
        }
    }
}

// ---- Live TV ----

/** Channels come a page at a time: a server can have 20,000 of them. */
const val CHANNEL_PAGE = 60

class ChannelsVm(private val app: AppContainer) : ViewModel() {
    var state by mutableStateOf<Load<List<Channel>>>(Load.Loading); private set
    var total by mutableStateOf(0); private set
    var query by mutableStateOf(""); private set
    var network by mutableStateOf<String?>(null); private set
    var networks by mutableStateOf<List<LiveNetwork>>(emptyList()); private set
    var loadingMore by mutableStateOf(false); private set
    private var job: Job? = null

    init {
        viewModelScope.launch { networks = runCatching { app.api.liveNetworks() }.getOrDefault(emptyList()) }
        reload(0)
    }

    private val loaded get() = (state as? Load.Ok)?.value.orEmpty()
    val hasMore get() = loaded.size < total

    fun onQuery(q: String) { query = q; reload(300) }
    fun chooseNetwork(id: String?) { network = id; reload(0) }
    /** Fresh now/next for what is loaded (up to 1,000 channels). */
    fun refresh() = reload(0, keep = true)

    private fun reload(delayMs: Long, keep: Boolean = false) {
        job?.cancel()
        val limit = if (keep) loaded.size.coerceIn(CHANNEL_PAGE, 1000) else CHANNEL_PAGE
        job = viewModelScope.launch {
            if (delayMs > 0) kotlinx.coroutines.delay(delayMs)
            val r = loading { app.api.liveChannelPage(query, network, 0, limit) }
            if (r is Load.Ok) total = r.value.total ?: r.value.items.size
            // a failed refresh keeps the list on screen
            if (r is Load.Ok) state = Load.Ok(r.value.items) else if (!keep || state !is Load.Ok) state = r.map { it.items }
        }
    }

    fun loadMore() {
        if (loadingMore || !hasMore || job?.isActive == true) return
        loadingMore = true
        viewModelScope.launch {
            runCatching { app.api.liveChannelPage(query, network, loaded.size, CHANNEL_PAGE) }.onSuccess { p ->
                val seen = loaded.map { it.id }.toHashSet()
                state = Load.Ok(loaded + p.items.filter { it.id !in seen })
                total = if (p.items.isEmpty()) loaded.size else p.total ?: total
            }
            loadingMore = false
        }
    }

    fun toggleFavourite(c: Channel) {
        viewModelScope.launch {
            runCatching { app.api.setChannelFavourite(c.id, !c.favourite) }
            (state as? Load.Ok)?.let { ok -> state = Load.Ok(ok.value.map { if (it.id == c.id) it.copy(favourite = !c.favourite) else it }) }
        }
    }
}

class GuideVm(private val app: AppContainer) : ViewModel() {
    var channels by mutableStateOf<Load<List<Channel>>>(Load.Loading); private set
    var guide by mutableStateOf<Load<Guide>>(Load.Loading); private set
    var layout by mutableStateOf(GuideLayout.around(System.currentTimeMillis())); private set
    var message by mutableStateOf<String?>(null)
    private var total = 0
    private var loadingMore = false

    init { refresh() }

    fun refresh() {
        val l = GuideLayout.around(System.currentTimeMillis())
        layout = l
        viewModelScope.launch {
            val r = loading { app.api.liveChannelPage(offset = 0, limit = CHANNEL_PAGE, nowNext = false) }
            if (r is Load.Ok) total = r.value.total ?: r.value.items.size
            channels = r.map { it.items }
            val ids = (channels as? Load.Ok)?.value.orEmpty().map { it.id }
            guide = if (r is Load.Ok) loading { app.api.liveGuide(Iso.format(l.startMs), Iso.format(l.endMs), ids) } else Load.Loading
        }
    }

    /** The next page of channels, and their guide. */
    fun loadMore() {
        val have = (channels as? Load.Ok)?.value ?: return
        val g = (guide as? Load.Ok)?.value ?: return
        if (loadingMore || have.size >= total) return
        loadingMore = true
        val l = layout
        viewModelScope.launch {
            runCatching {
                val p = app.api.liveChannelPage(offset = have.size, limit = CHANNEL_PAGE, nowNext = false)
                val seen = have.map { it.id }.toHashSet()
                val fresh = p.items.filter { it.id !in seen }
                val more = if (fresh.isEmpty()) null else app.api.liveGuide(Iso.format(l.startMs), Iso.format(l.endMs), fresh.map { it.id })
                Triple(p, fresh, more)
            }.onSuccess { (p, fresh, more) ->
                total = if (p.items.isEmpty()) have.size else p.total ?: total
                channels = Load.Ok(have + fresh)
                if (more != null) guide = Load.Ok(g.copy(channels = g.channels + more.channels))
            }
            loadingMore = false
        }
    }

    fun record(p: Programme, series: Boolean) {
        viewModelScope.launch {
            message = runCatching { if (series) app.api.recordSeries(p.id) else app.api.record(p.id) }
                .fold({ if (series) "Recording every \"${p.title}\"" else "Scheduled \"${p.title}\"" }, { friendly(it) })
            refresh()
        }
    }
}

class RecordingsVm(private val app: AppContainer) : ViewModel() {
    var recordings by mutableStateOf<Load<List<Recording>>>(Load.Loading); private set
    var rules by mutableStateOf<List<Rule>>(emptyList()); private set
    init { refresh() }
    fun refresh() {
        viewModelScope.launch { recordings = loading { app.api.recordings() } }
        viewModelScope.launch { rules = runCatching { app.api.rules() }.getOrDefault(emptyList()) }
    }
    fun delete(r: Recording) { viewModelScope.launch { runCatching { app.api.deleteRecording(r.id) }; refresh() } }
    fun deleteRule(r: Rule) { viewModelScope.launch { runCatching { app.api.deleteRule(r.id) }; refresh() } }
}

class LivePlayerVm(private val app: AppContainer, var channelId: String) : ViewModel() {
    var session by mutableStateOf<Load<LivePlaySession>>(Load.Loading); private set
    var channels by mutableStateOf<List<Channel>>(emptyList()); private set
    /** The server went away (a restart or an update): "Tachyon is restarting", then the channel
     *  starts again by itself. */
    var restarting by mutableStateOf(false); private set
    private var waitJob: kotlinx.coroutines.Job? = null
    init {
        start(channelId)
    }

    fun serverGone() {
        if (restarting) return
        restarting = true
        waitJob?.cancel()
        waitJob = viewModelScope.launch {
            while (true) {
                kotlinx.coroutines.delay(3000)
                if (app.api.serverUp()) { restarting = false; start(channelId); return@launch }
            }
        }
    }

    /** Something failed: if the server is gone, wait for it; else [orElse] (show the failure). */
    fun checkServer(orElse: () -> Unit) {
        viewModelScope.launch { if (app.api.serverUp()) orElse() else serverGone() }
    }

    fun stayAway() { waitJob?.cancel(); restarting = false }
    suspend fun restartNotice() = app.api.restartNotice()

    fun start(id: String) {
        channelId = id
        session = Load.Loading
        viewModelScope.launch {
            // a start that never answers gives up after 75 s (the server allows 45 s and a retry)
            val r = kotlinx.coroutines.withTimeoutOrNull(75_000) { loading { app.api.livePlay(id, app.deviceProfile) } }
            if (channelId == id && r is Load.Err && !app.api.serverUp()) { serverGone(); return@launch }
            if (channelId == id) session = r ?: Load.Err("This channel didn't start. It may be off air or not working right now: try another channel.")
        }
        // the channels either side, for channel up and down (not all 20,000)
        viewModelScope.launch {
            runCatching { app.api.liveChannelPage(around = id, limit = 41, nowNext = false).items }.onSuccess { if (it.isNotEmpty()) channels = it }
        }
    }

    fun stop(sessionId: String) { app.scope.launch { runCatching { app.api.liveStop(sessionId) } } }
}

// ---- books ----

/** Loads a book, and opens it: audiobooks go to the audio hub, others to the web reader. */
class BookVm(private val app: AppContainer, val id: String) : ViewModel() {
    var state by mutableStateOf<Load<BookDetail>>(Load.Loading); private set
    init { refresh() }
    fun refresh() { viewModelScope.launch { state = loading { app.api.book(id) } } }
    fun listen(b: BookDetail) = app.audio.playBook(b)
}
