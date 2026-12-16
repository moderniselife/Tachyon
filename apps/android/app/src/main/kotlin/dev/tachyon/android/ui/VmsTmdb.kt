package dev.tachyon.android.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import kotlinx.coroutines.launch

/** The full page for a title the library doesn't have: what TMDB knows, and what can be requested. */
class TmdbTitleVm(private val app: AppContainer, val media: String, val tmdbId: Long) : ViewModel() {
    var detail by mutableStateOf<Load<TmdbTitle>>(Load.Loading); private set
    /** Whether requests are on and this profile may make them; null until known. */
    var status by mutableStateOf<RequestsStatus?>(null); private set
    /** What the open requests say about the whole title: `mine`, `others` or null. */
    var requestedBy by mutableStateOf<String?>(null); private set
    /** The real status of that request (`pending`, `searching`, `sent`...), for the words on the page. */
    var requestStatus by mutableStateOf<String?>(null); private set
    /** A show's seasons with their episodes, and which are asked for already. */
    var report by mutableStateOf<MissingReport?>(null); private set
    var onList by mutableStateOf(false); private set
    /** What Request just answered (`watching`: someone else had asked, so it went on the list). */
    var created by mutableStateOf<String?>(null); private set
    /** What is being requested right now: `all`, `S2` or `S2E3`. */
    var busy by mutableStateOf<String?>(null); private set
    var message by mutableStateOf<String?>(null)
    val requestedSeasons = mutableStateListOf<Int>()
    val requestedEpisodes = mutableStateListOf<EpisodeRef>()

    init { refresh() }

    fun refresh() {
        viewModelScope.launch {
            val d = loading { app.api.tmdbTitle(media, tmdbId) }
            detail = d
            if (d is Load.Ok && d.value.titleId == null) loadRequests(d.value)
        }
    }

    private suspend fun loadRequests(t: TmdbTitle) {
        val s = runCatching { app.api.requestsStatus() }.getOrNull()
        status = s
        runCatching { app.api.requestsFor(media, tmdbId) }.onSuccess { requestedBy = TmdbLogic.requestedBy(it.items, t.isShow); requestStatus = TmdbLogic.requestStatus(it.items, t.isShow) }
        runCatching { app.api.wanted() }.onSuccess { list -> onList = list.any { it.mediaType == media && it.tmdbId == tmdbId } }
        if (t.isShow && s?.enabled == true && s.canRequest) report = runCatching { app.api.showSeasons(tmdbId) }.getOrNull()
    }

    /** The title as the request and list calls take it. */
    private fun item(): ChartItem? = (detail as? Load.Ok)?.value?.asChartItem()

    val state: ChartRequestState
        get() = item()?.let { ChartRequestState.of(it.copy(requested = requestedBy, wanted = onList), created, onList, requestStatus) }
            ?: ChartRequestState(ChartRequestState.Requested.NONE, false, "Request", false, "Not in your library yet")

    val canRequest get() = status?.enabled == true && status?.canRequest == true

    private fun ask(key: String, seasons: List<Int>? = null, episodes: List<EpisodeRef>? = null, done: (String) -> Unit) {
        if (busy != null) return
        busy = key
        message = null
        viewModelScope.launch {
            runCatching { app.api.createRequest(media, tmdbId, seasons, episodes) }
                .onSuccess { done(it.status) }
                .onFailure { message = it.message ?: "The request didn't go through." }
            busy = null
        }
    }

    /** The whole title: the film, or every season. Someone else's earlier request only puts it on My List. */
    fun requestAll() {
        if (requestedBy == "others") { setList(true); return }
        ask("all") { created = it }
    }

    fun requestSeason(n: Int) = ask("S$n", seasons = listOf(n)) { requestedSeasons.add(n) }

    fun requestEpisode(season: Int, episode: Int) {
        val ref = EpisodeRef(season, episode)
        ask("S${season}E$episode", episodes = listOf(ref)) { requestedEpisodes.add(ref) }
    }

    fun setList(on: Boolean) {
        val chartItem = item() ?: return
        if (busy != null) return
        busy = "list"
        viewModelScope.launch {
            runCatching { app.api.setWanted(chartItem, on) }
                .onSuccess { onList = on }
                .onFailure { message = it.message ?: "Your list didn't change." }
            busy = null
        }
    }

    /** The key of a trailer to play, or null (with a message) when there is none. */
    fun trailer(onKey: (String) -> Unit) {
        val t = (detail as? Load.Ok)?.value ?: return
        val known = (t.trailers.firstOrNull { it.type == "Trailer" } ?: t.trailers.firstOrNull())?.key
        if (known != null) { onKey(known); return }
        viewModelScope.launch {
            runCatching { app.api.chartTrailer(t.asChartItem()) }.fold({ onKey(it) }, { message = "There's no trailer for this one." })
        }
    }

    /** The whole title is asked for (by anyone), so every season and episode is. */
    val wholeRequested get() = created != null || requestedBy != null

    fun seasonRequested(n: Int) = wholeRequested || n in requestedSeasons || report?.isRequested(n) == true
    fun episodeRequested(season: Int, episode: Int) =
        seasonRequested(season) || EpisodeRef(season, episode) in requestedEpisodes || report?.isEpisodeRequested(season, episode) == true
}
