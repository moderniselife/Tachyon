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
    init { refresh() }
    fun refresh() {
        viewModelScope.launch { libraries = loading { app.api.libraries() } }
        viewModelScope.launch { liveEnabled = runCatching { app.api.liveStatus().enabled }.getOrDefault(false) }
        viewModelScope.launch { requestsEnabled = runCatching { RequestLogic.visible(app.api.requestsStatus()) }.getOrDefault(false) }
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

    fun markWrongLanguage(targetId: String, label: String) {
        viewModelScope.launch {
            message = runCatching { app.api.markWrongLanguage(targetId) }.fold({ it.summary(label) }, { friendly(it) })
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

class ChannelsVm(private val app: AppContainer) : ViewModel() {
    var state by mutableStateOf<Load<List<Channel>>>(Load.Loading); private set
    init { refresh() }
    fun refresh() { viewModelScope.launch { state = loading { app.api.liveChannels() } } }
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

    init { refresh() }

    fun refresh() {
        val l = GuideLayout.around(System.currentTimeMillis())
        layout = l
        viewModelScope.launch { channels = loading { app.api.liveChannels(nowNext = false) } }
        viewModelScope.launch { guide = loading { app.api.liveGuide(Iso.format(l.startMs), Iso.format(l.endMs)) } }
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
    init {
        start(channelId)
        viewModelScope.launch { channels = runCatching { app.api.liveChannels(nowNext = false) }.getOrDefault(emptyList()) }
    }

    fun start(id: String) {
        channelId = id
        session = Load.Loading
        viewModelScope.launch { session = loading { app.api.livePlay(id, app.deviceProfile) } }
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
