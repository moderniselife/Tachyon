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

/** The watchlist with its All / Movies / Shows tabs: [kind] is "all", "movie" or "show". */
class WatchlistVm(private val app: AppContainer) : ViewModel() {
    var kind by mutableStateOf("all"); private set
    var items by mutableStateOf<List<TitleCard>>(emptyList()); private set
    var loading by mutableStateOf(false); private set
    var error by mutableStateOf<String?>(null); private set
    private val pager = Pager { c -> app.api.watchlist(c, kind.takeIf { it != "all" }) }
    private var job: Job? = null

    init { loadMore() }

    fun pick(k: String) { if (k != kind) { kind = k; reload() } }

    fun reload() {
        job?.cancel(); pager.reset(); items = emptyList(); error = null; loadMore()
    }

    fun loadMore() {
        if (pager.loading || pager.done) return
        job = viewModelScope.launch {
            loading = true
            try { pager.loadMore(); items = pager.items; error = null }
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
    /** "Not for me": rated one star (2 of 10), so recommendations leave it and titles like it out. */
    var disliked by mutableStateOf<Boolean?>(null)
    var playlists by mutableStateOf<List<PlaylistSummary>>(emptyList()); private set
    var message by mutableStateOf<String?>(null)

    // Ask the server to get the file ready while the page is read, so Play starts at once.
    init { viewModelScope.launch { runCatching { app.api.warm(id) } } }

    fun sync(d: TitleDetail) { inWatchlist = d.inWatchlist; favorite = d.favorite; disliked = (d.userRating ?: Int.MAX_VALUE) <= DISLIKE_RATING }

    fun toggleWatchlist() {
        val on = !(inWatchlist ?: false)
        inWatchlist = on
        viewModelScope.launch { runCatching { app.api.setWatchlist(id, on) }.onFailure { inWatchlist = !on } }
    }

    fun toggleFavorite() {
        val on = !(favorite ?: false)
        favorite = on
        val undoDislike = on && disliked == true
        if (undoDislike) disliked = false
        viewModelScope.launch {
            runCatching {
                app.api.setFavorite(id, on)
                if (undoDislike) app.api.setRating(id, null)
            }.onFailure { favorite = !on; if (undoDislike) disliked = true }
        }
    }

    fun toggleDislike() {
        val on = !(disliked ?: false)
        disliked = on
        val wasLoved = on && favorite == true
        if (wasLoved) favorite = false
        viewModelScope.launch {
            runCatching {
                app.api.setRating(id, if (on) DISLIKE_RATING else null)
                if (wasLoved) app.api.setFavorite(id, false)
            }.onFailure { disliked = !on; if (wasLoved) favorite = true }
        }
    }

    companion object {
        const val DISLIKE_RATING = 2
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

/** Live TV's Networks tab: the networks with a shelf of channels each, and whether recording is on. */
class NetworksVm(private val app: AppContainer) : ViewModel() {
    var state by mutableStateOf<Load<List<LiveNetwork>>>(Load.Loading); private set
    var canRecord by mutableStateOf(true); private set
    /** What the last Record press did. */
    var message by mutableStateOf<String?>(null)
    var recorded by mutableStateOf<Set<String>>(emptySet()); private set

    init { refresh() }

    /** Fresh now/next; a failed refresh keeps what is on screen. */
    fun refresh() {
        viewModelScope.launch {
            val r = loading { app.api.liveNetworks(preview = 12) }
            if (r is Load.Ok || state !is Load.Ok) state = r
        }
        viewModelScope.launch { runCatching { app.api.liveStatus() }.onSuccess { canRecord = it.canRecord } }
    }

    fun record(p: Programme) {
        viewModelScope.launch {
            message = runCatching { app.api.record(p.id) }.fold({ recorded = recorded + p.id; "Scheduled \"${p.title}\"" }, { friendly(it) })
        }
    }
}

/** One network's own page: its channels a page at a time, narrowed to a category or a search. */
class NetworkVm(private val app: AppContainer, val id: String) : ViewModel() {
    var head by mutableStateOf<Load<LiveNetwork>>(Load.Loading); private set
    var channels by mutableStateOf<List<Channel>>(emptyList()); private set
    var total by mutableStateOf(0); private set
    var query by mutableStateOf(""); private set
    var category by mutableStateOf<String?>(null); private set
    var categories by mutableStateOf<List<LiveCategory>>(emptyList()); private set
    var loadingMore by mutableStateOf(false); private set
    var canRecord by mutableStateOf(true); private set
    var message by mutableStateOf<String?>(null)
    private var job: Job? = null

    init {
        viewModelScope.launch { runCatching { app.api.liveStatus() }.onSuccess { canRecord = it.canRecord } }
        reload(0)
    }

    val hasMore get() = channels.size < total
    fun onQuery(q: String) { query = q; reload(300) }
    fun chooseCategory(c: String?) { category = c; reload(0) }
    fun refresh() = reload(0, keep = true)

    private fun reload(delayMs: Long, keep: Boolean = false) {
        job?.cancel()
        val limit = if (keep) channels.size.coerceIn(CHANNEL_PAGE, 500) else CHANNEL_PAGE
        job = viewModelScope.launch {
            if (delayMs > 0) kotlinx.coroutines.delay(delayMs)
            val r = loading { app.api.liveNetwork(id, 0, limit, category, query) }
            if (r is Load.Ok) {
                channels = r.value.channels
                total = r.value.total ?: r.value.channels.size
                // the categories are the network's, whatever is picked
                if (category == null && query.isBlank()) categories = r.value.categories
            }
            if (r is Load.Ok || !keep || head !is Load.Ok) head = r
        }
    }

    fun loadMore() {
        if (loadingMore || !hasMore || job?.isActive == true) return
        loadingMore = true
        viewModelScope.launch {
            runCatching { app.api.liveNetwork(id, channels.size, CHANNEL_PAGE, category, query) }.onSuccess { p ->
                val seen = channels.map { it.id }.toHashSet()
                channels = channels + p.channels.filter { it.id !in seen }
                total = if (p.channels.isEmpty()) channels.size else p.total ?: total
            }
            loadingMore = false
        }
    }

    fun record(p: Programme) {
        viewModelScope.launch {
            message = runCatching { app.api.record(p.id) }.fold({ "Scheduled \"${p.title}\"" }, { friendly(it) })
            refresh()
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
    val slowClock = dev.tachyon.android.util.SlowStartClock()
    // watch together on Live TV (declared first: the first start() below reads them)
    var party by mutableStateOf<dev.tachyon.android.data.Party?>(null); private set
    var partyNote by mutableStateOf<String?>(null)
    private var partyJob: kotlinx.coroutines.Job? = null
    private var lastPartyVersion: Long? = ActiveParty.version.takeIf { ActiveParty.live }
    private var followingTo: String? = null
    var session by mutableStateOf<Load<LivePlaySession>>(Load.Loading); private set
    var channels by mutableStateOf<List<Channel>>(emptyList()); private set
    /** The server went away (a restart or an update): "Tachyon is restarting", then the channel
     *  starts again by itself. */
    var restarting by mutableStateOf(false); private set
    /** True while the server is only slow to answer (not restarting). */
    var serverSlow by mutableStateOf(false); private set
    private var waitJob: kotlinx.coroutines.Job? = null
    init {
        start(channelId)
        if (ActiveParty.code != null && ActiveParty.live) partyLoop()
    }

    fun serverGone(state: dev.tachyon.android.util.ServerState = dev.tachyon.android.util.ServerState.Down) {
        serverSlow = state == dev.tachyon.android.util.ServerState.Slow
        if (restarting) return
        restarting = true
        waitJob?.cancel()
        waitJob = viewModelScope.launch {
            while (true) {
                kotlinx.coroutines.delay(3000)
                val now = app.api.serverState()
                serverSlow = now == dev.tachyon.android.util.ServerState.Slow
                if (now == dev.tachyon.android.util.ServerState.Up) { restarting = false; start(channelId); return@launch }
            }
        }
    }

    /** Something failed: if the server is gone, wait for it; else [orElse] (show the failure). */
    fun checkServer(orElse: () -> Unit) {
        viewModelScope.launch { val st = app.api.serverState(); if (st == dev.tachyon.android.util.ServerState.Up) orElse() else serverGone(st) }
    }

    /** An admin stopped this channel's stream: the words to show until the viewer leaves. */
    var stoppedMessage by mutableStateOf<String?>(null); private set
    fun streamStopped(message: String?) { if (stoppedMessage == null) stoppedMessage = dev.tachyon.android.util.PlaybackErrors.stopped(message) }

    fun stayAway() { waitJob?.cancel(); restarting = false }
    val noticeApi: dev.tachyon.android.data.ApiClient get() = app.api

    // ---- watch together on Live TV: everyone on the same channel; changing channel moves everyone ----

    private fun keepParty(p: dev.tachyon.android.data.Party) {
        party = p
        lastPartyVersion = p.version
        ActiveParty.version = p.version
    }

    fun startParty() {
        partyNote = null
        viewModelScope.launch {
            runCatching { app.api.createLiveParty(channelId) }
                .onSuccess { p -> ActiveParty.set(p.code, "", p.version, live = true); keepParty(p); partyLoop() }
                .onFailure { partyNote = it.message ?: "Couldn't start a watch party." }
        }
    }

    fun leaveParty() {
        val c = ActiveParty.code.takeIf { ActiveParty.live } ?: return
        ActiveParty.clear()
        partyJob?.cancel()
        party = null
        app.scope.launch { runCatching { app.api.leaveParty(c) } }
    }

    private fun partyLoop() {
        partyJob?.cancel()
        partyJob = viewModelScope.launch {
            while (true) {
                val c = ActiveParty.code?.takeIf { ActiveParty.live } ?: return@launch
                runCatching { app.api.partyBeat(c, 0, false) }
                    .onSuccess { p ->
                        if (p.kind != "live") return@launch
                        val ch = p.channelId
                        val moved = ch != null && ch != channelId
                        val last = lastPartyVersion
                        if (ch != null && moved && (last == null || p.version > last)) {
                            keepParty(p)
                            followingTo = ch
                            start(ch)
                        } else if (!moved || p.version >= (last ?: 0)) keepParty(p)
                    }
                    .onFailure { e ->
                        if (e is dev.tachyon.android.data.ApiException && e.status == 404) {
                            ActiveParty.clear(); party = null; partyNote = "The watch party has ended."; return@launch
                        }
                    }
                kotlinx.coroutines.delay(3000)
            }
        }
    }

    @OptIn(kotlinx.coroutines.DelicateCoroutinesApi::class)
    override fun onCleared() {
        // leaving Live TV leaves its watch party
        val c = ActiveParty.code.takeIf { ActiveParty.live }
        if (c != null) { ActiveParty.clear(); kotlinx.coroutines.GlobalScope.launch { runCatching { app.api.leaveParty(c) } } }
        super.onCleared()
    }

    fun start(id: String) {
        // changing channel in a Live TV watch party moves everyone (unless it's the party moving us)
        val pc = ActiveParty.code
        if (pc != null && ActiveParty.live && followingTo != id && party != null && party?.channelId != id) {
            viewModelScope.launch { runCatching { app.api.partyChannel(pc, id) }.onSuccess { keepParty(it) } }
        }
        if (followingTo == id) followingTo = null
        channelId = id
        session = Load.Loading
        viewModelScope.launch {
            // a start that never answers gives up after 75 s (the server allows 45 s and a retry)
            val r = kotlinx.coroutines.withTimeoutOrNull(75_000) { loading { app.api.livePlay(id, app.deviceProfile) } }
            if (channelId == id && r is Load.Err) { val st = app.api.serverState(); if (st != dev.tachyon.android.util.ServerState.Up) { serverGone(st); return@launch } }
            if (channelId == id && r is Load.Err && r.code == "stream_stopped") { streamStopped(r.message); return@launch }
            if (channelId == id) session = r ?: Load.Err(dev.tachyon.android.util.PlaybackErrors.CHANNEL_UNAVAILABLE, "channel_unavailable")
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
