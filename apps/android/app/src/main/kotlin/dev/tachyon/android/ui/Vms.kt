package dev.tachyon.android.ui

import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import dev.tachyon.android.util.PlaybackErrors
import dev.tachyon.android.util.ServerState
import dev.tachyon.android.util.StreamRecovery
import dev.tachyon.android.util.Urls
import dev.tachyon.android.util.Versions
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

class VmFactory<T : ViewModel>(private val make: () -> T) : ViewModelProvider.Factory {
    @Suppress("UNCHECKED_CAST")
    override fun <V : ViewModel> create(modelClass: Class<V>): V = make() as V
}

// ---- connect / auth ----

class ConnectVm(private val app: AppContainer) : ViewModel() {
    var input by mutableStateOf("")
    var checking by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)
    /** Servers found on the home network (mDNS and the UDP probe), by name. */
    var found by mutableStateOf<List<dev.tachyon.android.data.FoundServer>>(emptyList())
    var scanning by mutableStateOf(false)
    private var scanJob: Job? = null

    init { scan() }

    /** Opens the sign-in of a server that was found: the same check and the same path as typing its address. */
    fun connectTo(server: dev.tachyon.android.data.FoundServer, onDone: () -> Unit) {
        input = server.url
        connect(onDone)
    }

    fun connect(onDone: () -> Unit) {
        val base = Urls.normalizeServer(input)
        if (base == null) { error = "Enter a server address, like 192.168.1.20"; return }
        viewModelScope.launch {
            checking = true; error = null
            try {
                app.api.setupNeeded(base)
                app.store.setServer(base)
                onDone()
            } catch (e: Exception) {
                error = friendly(e)
            } finally { checking = false }
        }
    }

    /** Looks for servers on the home network for a few seconds (DNS-SD and a UDP probe); the list fills as they answer. */
    fun scan() {
        scanJob?.cancel()
        scanJob = viewModelScope.launch {
            scanning = true; found = emptyList()
            try {
                dev.tachyon.android.data.Discovery.find(app.appContext).collect { s -> found = found + s }
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (_: Exception) {
            } finally { scanning = false }
        }
    }
}

/** "Join <server>": pick a username and password for an invite. The server is the invite's, not the one the app is signed in to. */
class JoinVm(private val app: AppContainer, val invite: dev.tachyon.android.data.InviteLink) : ViewModel() {
    var serverName by mutableStateOf(invite.name)
    /** null while checking, then whether the server says the invite can still be used. */
    var usable by mutableStateOf<Boolean?>(null)
    var busy by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)

    init {
        viewModelScope.launch {
            try {
                val info = app.api.inviteInfo(invite.server, invite.code)
                info.serverName?.takeIf { it.isNotBlank() }?.let { serverName = it }
                usable = info.valid
            } catch (e: ApiException) {
                usable = false
                error = if (e.status == 404) "This invite is invalid, expired or already used. Ask for a new one." else friendly(e)
            } catch (e: Exception) {
                usable = null
                error = "Couldn't reach ${invite.server.removePrefix("http://").removePrefix("https://")}. If you are away from home, ask whoever invited you whether this server is open to the internet."
            }
        }
    }

    fun join(username: String, password: String, onDone: () -> Unit) {
        if (username.isBlank() || password.isEmpty()) { error = "Pick a username and a password"; return }
        viewModelScope.launch {
            busy = true; error = null
            try {
                val res = app.api.inviteSignup(invite.server, invite.code, username.trim(), password)
                app.store.joinServer(invite.server, res)
                onDone()
            } catch (e: ApiException) {
                error = when (e.status) {
                    404 -> "This invite is invalid, expired or already used. Ask for a new one."
                    409 -> "That username is taken. Pick another."
                    429 -> "Too many attempts. Wait a few minutes and try again."
                    else -> e.message ?: friendly(e)
                }
            } catch (e: Exception) { error = friendly(e) } finally { busy = false }
        }
    }
}

class AuthVm(private val app: AppContainer) : ViewModel() {
    /** Posters for the sign-in screen's backdrop. */
    suspend fun backdrop(server: String): List<String> = app.api.backdropPosters(server)

    var needsSetup by mutableStateOf<Boolean?>(null)
    var busy by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)

    init {
        viewModelScope.launch { needsSetup = runCatching { app.api.setupNeeded() }.getOrDefault(false) }
    }

    /** True once the server asked for a two-step code: the sign-in screen shows the code field. */
    var needsCode by mutableStateOf(false)

    fun submit(username: String, password: String, code: String = "") {
        if (username.isBlank() || password.isEmpty()) { error = "Enter a username and password"; return }
        if (needsCode && code.isBlank()) { error = "Enter the code from your authenticator app"; return }
        viewModelScope.launch {
            busy = true; error = null
            try {
                val res = if (needsSetup == true) app.api.setup(username.trim(), password)
                    else app.api.login(username.trim(), password, if (needsCode) code else null)
                needsCode = false
                app.store.setLogin(res)
            } catch (e: ApiException) {
                when {
                    e.needsTwoFactorCode -> {
                        // First time: just show the code field. After a code was sent: it was wrong.
                        error = if (needsCode) "That code is not right. Codes change every 30 seconds; try the current one." else null
                        needsCode = true
                    }
                    e.status == 429 -> error = "Too many attempts. Wait a few minutes and try again."
                    else -> error = friendly(e)
                }
            } catch (e: Exception) { error = friendly(e) } finally { busy = false }
        }
    }
}

// ---- browsing ----

class HomeVm(private val app: AppContainer) : ViewModel() {
    var state by mutableStateOf<Load<HomeData>>(Load.Loading)
    var libraries by mutableStateOf<List<Library>>(emptyList())
    init {
        refresh()
        // a category was hidden or brought back in Settings
        viewModelScope.launch { snapshotFlow { app.hiddenVersion }.drop(1).collect { refresh() } }
        viewModelScope.launch { snapshotFlow { app.playedVersion }.drop(1).collect { refresh() } }
    }
    fun refresh() {
        viewModelScope.launch {
            if (state is Load.Err) state = Load.Loading
            state = loading { app.api.home() }
            runCatching { libraries = app.api.libraries() }
        }
    }
}

class LibrariesVm(private val app: AppContainer) : ViewModel() {
    var state by mutableStateOf<Load<List<Library>>>(Load.Loading)
    init { refresh() }
    fun refresh() { viewModelScope.launch { state = loading { app.api.libraries() } } }
}

class LibraryVm(private val app: AppContainer, private val libraryId: String) : ViewModel() {
    var filter by mutableStateOf("all"); private set
    var sort by mutableStateOf("title"); private set
    var items by mutableStateOf<List<TitleCard>>(emptyList()); private set
    var loading by mutableStateOf(false); private set
    var error by mutableStateOf<String?>(null); private set
    var done by mutableStateOf(false); private set
    var name by mutableStateOf<String?>(null); private set
    /** Category pills: only titles in all the picked ones, and the pills this library offers. */
    var categories by mutableStateOf<List<String>>(emptyList()); private set
    /** Several picked: a title in any of them (Match any) instead of all (the default). */
    var matchAny by mutableStateOf(false); private set
    /** The library's kind for the Categories sheet: films or shows. */
    var sheetKind by mutableStateOf("all"); private set
    val container get() = app

    private val pager = Pager { cursor -> app.api.libraryTitles(libraryId, filter, sort, cursor, categories = categories, matchAny = matchAny) }
    private var job: Job? = null

    init {
        reload()
        viewModelScope.launch { runCatching { sheetKind = if (app.api.libraries().firstOrNull { it.id == libraryId }?.kind == "movies") "movies" else "shows" } }
        viewModelScope.launch { runCatching { name = app.api.libraries().firstOrNull { it.id == libraryId }?.name } }
        viewModelScope.launch { snapshotFlow { app.hiddenVersion }.drop(1).collect { reload() } }
    }

    fun toggleCategory(id: String) { categories = CategoryPills.toggled(categories, id); reload() }
    fun clearCategories() { if (categories.isNotEmpty()) { categories = emptyList(); reload() } }
    fun chooseMatchAny(any: Boolean) { if (any != matchAny) { matchAny = any; if (categories.size > 1) reload() } }

    fun applyFilter(f: String) { if (f != filter) { filter = f; reload() } }
    fun applySort(s: String) { if (s != sort) { sort = s; reload() } }

    private fun reload() {
        job?.cancel()
        pager.reset(); items = emptyList(); done = false; error = null
        loadMore()
    }

    fun loadMore() {
        if (pager.loading || pager.done) return
        job = viewModelScope.launch {
            loading = true
            try { pager.loadMore(); items = pager.items; done = pager.done; error = null }
            catch (e: kotlinx.coroutines.CancellationException) { throw e }
            catch (e: Exception) { error = friendly(e) }
            finally { loading = false }
        }
    }
}

class TitleVm(private val app: AppContainer, val id: String) : ViewModel() {
    var detail by mutableStateOf<Load<TitleDetail>>(Load.Loading)
    var selectedSeason by mutableStateOf<TitleCard?>(null)
    var episodes by mutableStateOf<Load<List<TitleCard>>>(Load.Loading)
    var watchedBusy by mutableStateOf(false)
    /** This profile's hearts and 1-10 ratings, for the episode rows. */
    val loved = mutableStateListOf<String>()
    val ratings = mutableStateMapOf<String, Int>()
    /** Seasons the library doesn't have (aired, or not out yet), requestable from the page. */
    var missing by mutableStateOf<dev.tachyon.android.data.MissingReport?>(null)
    var requesting by mutableStateOf<Int?>(null)
    val requested = mutableStateListOf<Int>()
    var requestError by mutableStateOf<String?>(null)

    private fun loadMissing() {
        viewModelScope.launch {
            val status = runCatching { app.api.requestsStatus() }.getOrNull()
            if (status?.enabled == true && status.canRequest) missing = runCatching { app.api.missing(id) }.getOrNull()
        }
    }

    var requestingEpisode by mutableStateOf<dev.tachyon.android.data.EpisodeRef?>(null)
    val requestedEpisodes = mutableStateListOf<dev.tachyon.android.data.EpisodeRef>()

    fun requestEpisode(season: Int, episode: Int) {
        val tmdb = missing?.tmdbId ?: return
        val ref = dev.tachyon.android.data.EpisodeRef(season, episode)
        requestingEpisode = ref
        requestError = null
        viewModelScope.launch {
            runCatching { app.api.createRequest("tv", tmdb, null, listOf(ref)) }
                .onSuccess { requestedEpisodes.add(ref) }
                .onFailure { requestError = it.message }
            requestingEpisode = null
        }
    }

    fun requestSeason(n: Int) {
        val tmdb = missing?.tmdbId ?: return
        requesting = n
        requestError = null
        viewModelScope.launch {
            runCatching { app.api.createRequest("tv", tmdb, listOf(n)) }
                .onSuccess { requested.add(n) }
                .onFailure { requestError = it.message }
            requesting = null
        }
    }

    private fun loadMarks() {
        viewModelScope.launch {
            runCatching { app.api.marks() }.onSuccess { m ->
                loved.clear(); loved.addAll(m.favorites)
                ratings.clear(); ratings.putAll(m.ratings)
            }
        }
    }

    /** The heart on an episode. */
    fun toggleLove(target: String) {
        val on = target !in loved
        if (on) loved.add(target) else loved.remove(target)
        viewModelScope.launch {
            runCatching { app.api.setFavorite(target, on) }.onFailure { if (on) loved.remove(target) else loved.add(target) }
        }
    }

    /** 1-5 stars (stored as 1-10), or null to clear. */
    fun rate(target: String, stars: Int?) {
        val before = ratings[target]
        if (stars == null) ratings.remove(target) else ratings[target] = dev.tachyon.android.data.Stars.toRating(stars)
        viewModelScope.launch {
            runCatching { app.api.setRating(target, stars?.let { dev.tachyon.android.data.Stars.toRating(it) }) }
                .onFailure { if (before == null) ratings.remove(target) else ratings[target] = before }
        }
    }

    init { refresh(first = true) }

    fun refresh(first: Boolean = false) {
        loadMarks()
        viewModelScope.launch {
            val d = loading { app.api.title(id) }
            detail = d
            if (d is Load.Ok) watchedOverride = null
            if (d is Load.Ok) {
                val t = d.value
                when {
                    t.kind == "show" || t.seasons.isNotEmpty() -> {
                        if (t.kind == "show") loadMissing()
                        val seasons = t.seasons
                        val pick = selectedSeason?.let { s -> seasons.firstOrNull { it.id == s.id } }
                            ?: seasons.firstOrNull { it.id == t.next?.let { n -> seasonOf(n, seasons) } }
                            ?: seasons.firstOrNull()
                        if (pick != null) selectSeason(pick) else episodes = Load.Ok(emptyList())
                    }
                    t.kind == "season" -> episodes = loading { app.api.children(id) }
                    else -> episodes = Load.Ok(emptyList())
                }
            }
        }
    }

    private fun seasonOf(ep: TitleCard, seasons: List<TitleCard>): String? =
        seasons.firstOrNull { it.number != null && it.number == ep.seasonNumber }?.id

    fun selectSeason(s: TitleCard) {
        selectedSeason = s
        episodes = Load.Loading
        viewModelScope.launch { episodes = loading { app.api.children(s.id) } }
    }

    /** What the Watched button shows until the page has been read again: it flips at once. */
    var watchedOverride by mutableStateOf<Boolean?>(null)
        private set
    /** A short line under the title ("Marked as watched"); it goes by itself after a few seconds. */
    var notice by mutableStateOf<String?>(null)
        private set
    private var noticeJob: Job? = null

    private fun say(text: String) {
        notice = text
        noticeJob?.cancel()
        noticeJob = viewModelScope.launch { delay(4000); notice = null }
    }

    private fun setEpisodes(target: String?, watched: Boolean) {
        (episodes as? Load.Ok)?.let { ok -> episodes = Load.Ok(ok.value.map { if (target == null || it.id == target) it.copy(watched = watched) else it }) }
    }

    fun toggleWatched(target: String, watched: Boolean) {
        val wasOverride = watchedOverride
        val before = episodes
        // Show it first, then ask the server; put it back if the server says no.
        if (target == id) { watchedOverride = watched; setEpisodes(null, watched) } else setEpisodes(target, watched)
        say(if (watched) "Marked as watched" else "Marked as unwatched")
        viewModelScope.launch {
            watchedBusy = true
            val r = runCatching { app.api.setWatched(target, watched) }
            watchedBusy = false
            r.onFailure {
                if (target == id) watchedOverride = wasOverride
                episodes = before
                say(friendly(it))
            }
            if (r.isSuccess) refresh()
        }
    }
}

class SearchVm(val app: AppContainer) : ViewModel() {
    /** Matches the library doesn't have (TMDB, through Requests): open one to request it. */
    var outside by mutableStateOf<List<dev.tachyon.android.data.RequestHit>>(emptyList())
        private set
    var query by mutableStateOf("")
        private set
    var results by mutableStateOf<Load<List<TitleCard>>?>(null)
        private set
    /** Matches in a category this profile hid: folded at the very bottom of the results. */
    var hiddenResults by mutableStateOf<List<TitleCard>>(emptyList())
        private set
    private var job: Job? = null
    /** Category pills under the chips: only titles in all of them (the library's, not TMDB's). */
    var categories by mutableStateOf<List<String>>(emptyList())
        private set
    /** Several picked: a title in any of them (Match any) instead of all (the default). */
    var matchAny by mutableStateOf(false)
        private set
    val container get() = app

    init {
        viewModelScope.launch { snapshotFlow { app.hiddenVersion }.drop(1).collect { onQuery(query) } }
    }

    fun toggleCategory(id: String) { categories = CategoryPills.toggled(categories, id); onQuery(query) }
    fun clearCategories() { if (categories.isNotEmpty()) { categories = emptyList(); onQuery(query) } }
    fun chooseMatchAny(any: Boolean) { if (any != matchAny) { matchAny = any; if (categories.size > 1) onQuery(query) } }
    /** What it looks through: "video" (films and shows), "music", "audiobook" or "ebook". The
     *  chips stay while typing and the search keeps to the chosen kind. */
    var kind by mutableStateOf("video")
        private set
    /** Music chip: the library's artists and albums. */
    var music by mutableStateOf<Load<dev.tachyon.android.data.LibraryMusicSearch>?>(null)
        private set
    /** Audiobooks or E-books chip: the library's books of that form. */
    var books by mutableStateOf<Load<List<dev.tachyon.android.data.BookCard>>?>(null)
        private set
    /** What the Music and book chips can request, mixed into the same grid as the library's. */
    var askMusic by mutableStateOf<dev.tachyon.android.data.MusicSearch?>(null)
        private set
    var askBooks by mutableStateOf<List<dev.tachyon.android.data.BookHit>>(emptyList())
        private set
    /** Books asked for from the search grid: work id to status. */
    var askedBooks by mutableStateOf<Map<String, String>>(emptyMap())
        private set
    private var requestsStatus: dev.tachyon.android.data.RequestsStatus? = null
    private suspend fun requests() = requestsStatus ?: runCatching { app.api.requestsStatus() }.getOrDefault(dev.tachyon.android.data.RequestsStatus()).also { requestsStatus = it }

    /** Whether this profile may request at all (the chips hide "Request" when it can't). */
    var canRequest by mutableStateOf(true)
        private set
    /** Requests sent from the search grid: "title-movie-123", "album-<mbid>" to status. */
    var asked by mutableStateOf<Map<String, String>>(emptyMap())
        private set
    /** Requests on their way, and the plain-words reason one did not go through. */
    var busy by mutableStateOf<Set<String>>(emptySet())
        private set
    var errors by mutableStateOf<Map<String, String>>(emptyMap())
        private set

    fun loadRequestStatus() {
        viewModelScope.launch { canRequest = runCatching { app.api.requestsStatus().canRequest }.getOrDefault(true) }
    }

    private fun ask(key: String, send: suspend () -> String, done: (String) -> Unit) {
        if (key in busy) return
        busy = busy + key
        errors = errors - key
        viewModelScope.launch {
            runCatching { send() }
                .onSuccess { done(it) }
                .onFailure { errors = errors + (key to friendly(it)) }
            busy = busy - key
        }
    }

    fun requestBook(b: dev.tachyon.android.data.BookHit) {
        val k = kind
        ask("book-${b.work}", { app.api.requestBook(k, b.work).status }) { askedBooks = askedBooks + (b.work to it) }
    }

    /** A film, in one tap. (A show asks which seasons, so its chip opens the request page.) */
    fun requestFilm(h: dev.tachyon.android.data.RequestHit) {
        ask("title-${h.mediaType}-${h.tmdbId}", { app.api.createRequest(h.mediaType, h.tmdbId).status }) { asked = asked + ("title-${h.mediaType}-${h.tmdbId}" to it) }
    }

    fun requestAlbum(a: dev.tachyon.android.data.MusicAlbum) {
        ask("album-${a.mbid}", { app.api.requestMusic("album", a.mbid).status }) { asked = asked + ("album-${a.mbid}" to it) }
    }
    /** Live TV channels matching the search. */
    var channels by mutableStateOf<List<dev.tachyon.android.data.Channel>>(emptyList())
        private set
    var channelTotal by mutableStateOf(0)
        private set
    private var liveOn: Boolean? = null

    // Discover: what Search shows before anything is typed.
    var discover by mutableStateOf<Load<dev.tachyon.android.data.DiscoverPage>>(Load.Loading)
        private set
    var genre by mutableStateOf<String?>(null)
        private set
    private var pick = 0
    private var discoverJob: Job? = null

    fun loadDiscover() {
        discoverJob?.cancel()
        discoverJob = viewModelScope.launch {
            val r = loading { app.api.discover(pick, genre) }
            // Keep the page on screen while the next one loads; only a first failure shows.
            if (r is Load.Ok || discover !is Load.Ok) discover = r
        }
    }
    fun chooseGenre(g: String?) { genre = g; pick = 0; loadDiscover() }
    fun nextPick() { pick += 1; loadDiscover() }
    fun surprise() {
        val gs = (discover as? Load.Ok)?.value?.genres.orEmpty()
        genre = gs.randomOrNull()?.id
        pick = (0 until 12).random()
        loadDiscover()
    }
    fun notInterested(id: String) { viewModelScope.launch { runCatching { app.api.notInterested(id) }; nextPick() } }
    fun recordOpen(id: String) { viewModelScope.launch { app.api.recordDiscoverOpen(id) } }

    fun chooseKind(k: String) {
        if (k == kind) return
        kind = k
        onQuery(query)
    }

    fun onQuery(q: String) {
        query = q
        job?.cancel()
        if (q.isBlank()) { results = null; hiddenResults = emptyList(); channels = emptyList(); outside = emptyList(); music = null; books = null; askMusic = null; askBooks = emptyList(); return }
        if (kind == "music") {
            job = viewModelScope.launch {
                delay(250); music = Load.Loading
                val ask = async { if (requests().music) runCatching { app.api.musicSearch(q.trim()) }.getOrNull() else null }
                val lib = loading { app.api.searchLibraryMusic(q.trim()) }
                askMusic = ask.await()
                music = lib
            }
            return
        }
        if (kind == "audiobook" || kind == "ebook") {
            job = viewModelScope.launch {
                delay(250); books = Load.Loading
                val k = kind
                val ask = async { if (requests().books) runCatching { app.api.bookSearch(q.trim(), k).books }.getOrNull() else null }
                val lib = loading { app.api.books(null, kind, null, q.trim()).items }
                askBooks = ask.await().orEmpty()
                books = lib
            }
            return
        }
        job = viewModelScope.launch {
            delay(250)
            results = Load.Loading
            val live = async {
                if (liveOn == null) liveOn = runCatching { app.api.liveStatus().let { it.enabled && it.canPlay } }.getOrDefault(false)
                if (liveOn == true) runCatching { app.api.liveChannelPage(q.trim(), limit = 8) }.getOrNull() else null
            }
            // titles outside the library have no categories, so a narrowed search leaves them out
            val tmdb = async { if (categories.isEmpty()) runCatching { app.api.requestSearch(q.trim()) }.getOrNull() else null }
            val all = loading { app.api.searchAll(q.trim(), categories, matchAny) }
            val r = when (all) { is Load.Ok -> Load.Ok(all.value.items); is Load.Err -> all; is Load.Loading -> all }
            val l = live.await()
            outside = tmdb.await().orEmpty().filter { it.titleId == null }
            channels = l?.items.orEmpty()
            channelTotal = l?.total ?: channels.size
            hiddenResults = (all as? Load.Ok)?.value?.hidden.orEmpty()
            results = r
        }
    }
}

class SettingsVm(private val app: AppContainer) : ViewModel() {
    /** Settings > Connection test. */
    val connection = ConnectionTester(app.api, viewModelScope)
    /** Settings > Sign in a TV (phones). */
    val pair = PairPhoneVm(app, viewModelScope)
    /** Settings > Email. */
    val email = EmailSettingsVm(app, viewModelScope)
    suspend fun hideTree(parent: String, cursor: String? = null) = app.api.categoryTree(parent, "all", cursor)
    val store get() = app.store
    val updater get() = app.updater
    var status by mutableStateOf<Load<ServerStatus>>(Load.Loading)
    /** The profile's subtitle language and always-on subtitles (kept on the server). */
    var prefs by mutableStateOf<dev.tachyon.android.data.Preferences?>(null)
    /** What this profile can be dubbed into; the dub settings show only when `enabled`. */
    var dubLanguages by mutableStateOf<DubLanguages?>(null)
    /** Every category this profile may hide, and which it has (Settings > Hide categories). */
    var hideRows by mutableStateOf<List<HideRow>>(emptyList())
    var hideSaving by mutableStateOf(false)
    var hideError by mutableStateOf<String?>(null)
    init {
        viewModelScope.launch { status = loading { app.api.status() } }
        viewModelScope.launch { prefs = runCatching { app.api.preferences() }.getOrNull() }
        viewModelScope.launch { dubLanguages = runCatching { app.api.dubLanguages() }.getOrNull() }
        viewModelScope.launch { runCatching { hideRows = app.api.hiddenCategories() }.onFailure { hideError = friendly(it) } }
    }
    fun toggleHidden(id: String) = saveHidden(CategoryPills.toggled(hideRows.filter { it.hidden }.map { it.id }, id))
    fun showEverything() = saveHidden(emptyList())
    private fun saveHidden(ids: List<String>) {
        if (hideSaving) return
        hideSaving = true; hideError = null
        viewModelScope.launch {
            runCatching { app.api.setHiddenCategories(ids) }
                .onSuccess { hideRows = it; app.hiddenVersion += 1 }
                .onFailure { hideError = friendly(it) }
            hideSaving = false
        }
    }
    fun setSubtitleLanguage(code: String) { viewModelScope.launch { runCatching { app.api.setPreferences(subtitleLanguage = code) }.onSuccess { prefs = it } } }
    fun setAutoSubtitles(on: Boolean) { viewModelScope.launch { runCatching { app.api.setPreferences(autoSubtitles = on) }.onSuccess { prefs = it } } }
    /** `""` turns the default dub off. */
    fun setDubLanguage(code: String) { viewModelScope.launch { runCatching { app.api.setPreferences(dubLanguage = code) }.onSuccess { prefs = it } } }
    fun setDubMix(mix: String) { viewModelScope.launch { runCatching { app.api.setPreferences(dubMix = mix) }.onSuccess { prefs = it } } }
    fun setNoKids(on: Boolean) { viewModelScope.launch { runCatching { app.api.setPreferences(noKids = on) }.onSuccess { prefs = it } } }
    fun setAccent(a: Long) { viewModelScope.launch { app.store.setAccent(a) } }
    fun setEvenOutVolume(on: Boolean) { viewModelScope.launch { app.store.setEvenOutVolume(on) } }
    fun setKeepSurround(on: Boolean?) { viewModelScope.launch { app.store.setKeepSurround(on) } }
    fun surroundOutput(): Boolean = app.surroundOutput()
    fun setAskStillWatching(on: Boolean) { viewModelScope.launch { app.store.setAskStillWatching(on) } }
    fun setStillWatchingEpisodes(n: Int) { viewModelScope.launch { app.store.setStillWatchingEpisodes(n) } }
    fun setShowCast(on: Boolean) { viewModelScope.launch { app.store.setShowCast(on) } }
    fun setAskProfileOnLaunch(on: Boolean) { viewModelScope.launch { app.store.setAskProfileOnLaunch(on) } }
    var profileMessage by mutableStateOf<String?>(null); private set
    /** "When Tachyon opens": `ask`, `last`, or a profile id (the account's default). [current]: today's default. */
    fun opensIn(choice: String, current: String?) {
        profileMessage = null
        viewModelScope.launch {
            runCatching {
                if (choice == "ask" || choice == "last") {
                    app.store.setAskProfileOnLaunch(choice == "ask")
                    if (current != null) app.store.refreshAccount(app.api.setDefaultProfile(current, false))
                } else {
                    val res = app.api.setDefaultProfile(choice, true)
                    app.store.refreshAccount(res)
                    if (res.profiles.firstOrNull { it.id == choice }?.hasPin == true) profileMessage = "That profile has a PIN, so Tachyon still asks for it."
                }
            }.onFailure { profileMessage = it.message ?: "Couldn't save that." }
        }
    }
    fun setDownloadWifiOnly(on: Boolean) { viewModelScope.launch { app.store.setDownloadWifiOnly(on); app.offline.applyNetworkRule() } }
    /** Settings > Discord: linked or not, and the code being shown while linking. */
    var discord by mutableStateOf<dev.tachyon.android.data.DiscordStatus?>(null); private set
    var discordCode by mutableStateOf<dev.tachyon.android.data.DiscordCode?>(null); private set
    var discordError by mutableStateOf<String?>(null); private set
    private var discordWatch: kotlinx.coroutines.Job? = null
    init { viewModelScope.launch { discord = runCatching { app.api.discordStatus() }.getOrNull() } }
    fun linkDiscord() {
        discordError = null
        viewModelScope.launch {
            runCatching { app.api.discordCode() }
                .onSuccess { code ->
                    discordCode = code
                    // watch for the link while the code shows (ten minutes)
                    discordWatch?.cancel()
                    discordWatch = viewModelScope.launch {
                        repeat(150) {
                            kotlinx.coroutines.delay(4000)
                            val s = runCatching { app.api.discordStatus() }.getOrNull()
                            if (s?.linked == true) { discord = s; discordCode = null; return@launch }
                        }
                        discordCode = null
                    }
                }
                .onFailure { discordError = "Couldn't get a code. Try again." }
        }
    }
    fun cancelDiscordCode() { discordWatch?.cancel(); discordCode = null }
    fun unlinkDiscord() {
        viewModelScope.launch { runCatching { app.api.discordUnlink() }.onSuccess { discord = discord?.copy(linked = false, discordId = null, linkedAt = null) } }
    }
    fun signOut() { viewModelScope.launch { app.store.signOut() } }
    fun changeServer() { viewModelScope.launch { app.store.addServer() } }
    fun selectProfile(id: String) { viewModelScope.launch { app.store.setProfile(id) } }
}

class ProfilesVm(private val app: AppContainer) : ViewModel() {
    fun select(id: String) { viewModelScope.launch { app.store.setProfile(id) } }
    fun refresh() { viewModelScope.launch { runCatching { app.store.refreshAccount(app.api.me()) } } }
}

// ---- player ----

class PlayerVm(
    private val app: AppContainer, startId: String, private val queueId: String? = null, startFileId: String? = null,
    /** The course this lesson belongs to, when the player was opened from a course: speed is remembered for it. */
    val courseId: String? = null,
    /** That course's saved speed ([CourseCard.speed]). */
    courseSpeed: Float = 1f,
) : ViewModel() {
    /** Times how long this play attempt has waited, for the slow-start notices. */
    val slowClock = dev.tachyon.android.util.SlowStartClock()
    /** Which step the server is at while this session starts; null from an older server (or a gone session): the plain spinner stays. */
    suspend fun startStage(sessionId: String): dev.tachyon.android.data.StartStage? = runCatching { app.api.startStage(sessionId) }.getOrNull()
    /** The player's "Test connection" panel. */
    val connection = ConnectionTester(app.api, viewModelScope)
    /** The sleep timer and the "Are you still watching?" count live as long as this player does (they carry over from one episode to the next). */
    val sleep = dev.tachyon.android.util.SleepTimer()
    val watch = dev.tachyon.android.util.StillWatching()
    /** Read the Settings > Playback choices into [watch] (they may have changed since the last episode). */
    fun syncWatch() {
        val s = app.settings.value
        watch.enabled = s?.askStillWatching ?: true
        watch.limit = s?.stillWatchingEpisodes ?: dev.tachyon.android.util.StillWatching.DEFAULT
    }
    /** Playback speed (voices keep their pitch); kept when the stream restarts. */
    var speed by mutableFloatStateOf(if (courseId != null) courseSpeed else 1f)

    /** A speed picked in a course is kept for that course: the next lesson, and the next visit, start at it. */
    fun rememberCourseSpeed(s: Float) {
        val id = courseId ?: return
        app.scope.launch { runCatching { if (s == 1f) app.api.clearCourseSpeed(id) else app.api.setCourseSpeed(id, s) } }
    }

    var session by mutableStateOf<Load<PlaySession>>(Load.Loading)
    var currentId = startId
        private set

    /** The server went away (a restart or an update) at this position: shown as "restarting", and
     *  playback starts again from here by itself when it answers. */
    var restartingAt by mutableStateOf<Long?>(null)
        private set
    private var waitJob: Job? = null
    /** True while the server is only slow to answer (not restarting): the screen says so. */
    var serverSlow by mutableStateOf(false)
        private set
    suspend fun serverState() = app.api.serverState()
    val noticeApi: dev.tachyon.android.data.ApiClient get() = app.api
    fun serverGone(positionMs: Long, state: ServerState = ServerState.Down) {
        serverSlow = state == ServerState.Slow
        if (restartingAt != null) return
        restartingAt = positionMs
        waitJob?.cancel()
        waitJob = viewModelScope.launch {
            while (true) {
                delay(3000)
                val now = app.api.serverState()
                serverSlow = now == ServerState.Slow
                if (now == ServerState.Up) {
                    val at = restartingAt ?: 0L
                    restartingAt = null
                    resumed = true
                    load(currentId, startMs = at)
                    return@launch
                }
            }
        }
    }
    fun stayAway() { waitJob?.cancel(); restartingAt = null; resumeJob?.cancel() }

    /** The new session after a restart is starting: "Tachyon restarted, picking up where you left off" replaces "Still starting". */
    var resumed by mutableStateOf(false)
    /** A restart warning was shown during this play (so silence from the player means the session is gone). */
    var warned = false
    /** Set when starting new sessions after a restart kept failing: the screen shows it as the playback error. */
    var resumeError by mutableStateOf<String?>(null)
    private var resumeTries = 0
    private var resumeJob: Job? = null
    /** A picture is on screen again: the next trouble starts the count afresh. */
    fun resumeDone() { resumeTries = 0; resumed = false; resumeError = null }

    /**
     * The session is gone (the server said `session_ended`, or nothing came for 10 s after a restart warning): open a new
     * one at [positionMs], backing off; the words to show once it gives up, else null.
     */
    fun resumeSession(positionMs: Long, endedByServer: Boolean, silentMs: Long): String? {
        if (resumeJob?.isActive == true) return null
        return when (val d = dev.tachyon.android.util.ResumeAfterRestart.decide(endedByServer, warned, silentMs, resumeTries, positionMs)) {
            is dev.tachyon.android.util.ResumeAfterRestart.Decision.Wait -> null
            is dev.tachyon.android.util.ResumeAfterRestart.Decision.GiveUp -> dev.tachyon.android.util.ResumeAfterRestart.GIVE_UP
            is dev.tachyon.android.util.ResumeAfterRestart.Decision.Restart -> {
                resumeTries++
                resumed = true
                resumeJob = viewModelScope.launch { delay(d.delayMs); load(currentId, startMs = d.atMs) }
                null
            }
        }
    }

    /** Watch together: in step with [ActiveParty] when there is one. */
    val party = PartyLink(app.api, viewModelScope, { currentId }, { load(it) })
    init { party.resume() }

    @OptIn(kotlinx.coroutines.DelicateCoroutinesApi::class)
    override fun onCleared() {
        // leaving the player leaves the party (the screen's scope is already gone)
        val c = ActiveParty.code.takeIf { !ActiveParty.live }
        if (c != null) ActiveParty.clear()
        if (c != null) kotlinx.coroutines.GlobalScope.launch { runCatching { app.api.leaveParty(c) } }
        super.onCleared()
    }
    /** Server play queue (playlist / collection / show), when this player was started from one. */
    var queue by mutableStateOf<QueueState?>(null)
        private set
    /** Audio track picked by the viewer (a tracks[].index); null = the file's default. */
    var audioIndex by mutableStateOf<Int?>(null); private set
    /** Image subtitle picked for burn-in; null = none (text subtitles are client-side). */
    var subtitleIndex by mutableStateOf<Int?>(null); private set
    /** Version (file) picked by the viewer; null = the server's default one. Reset when the title changes. */
    var fileId by mutableStateOf(startFileId); private set

    /** GET /subtitles/status: "Find subtitles..." is offered only when the server has OpenSubtitles set up. */
    var subtitlesEnabled by mutableStateOf(false); private set
    /** The profile's preferred subtitle language (GET /preferences), null when unset. */
    var preferredSubtitleLanguage by mutableStateOf<String?>(null); private set
    /** A downloaded subtitle (index >= 2000) the next player composition should select once its tracks are known. */
    var pendingSubtitle by mutableStateOf<Int?>(null)
    /** The new session is being fetched after a subtitle download. */
    var restarting by mutableStateOf(false); private set

    /** The holder this player's ExoPlayer lives in while the window is showing. */
    val hold: VideoHold get() = app.videoHold

    val evenOutVolume: Boolean get() = app.settings.value?.evenOutVolume ?: true
    val showCast: Boolean get() = !app.isTv && (app.settings.value?.showCast ?: true)
    val isTv: Boolean get() = app.isTv
    val cast get() = app.cast
    val serverUrl: String get() = app.settings.value?.serverUrl.orEmpty()
    val token: String? get() = app.settings.value?.token

    val inQueue: Boolean get() = queue != null
    val nextCard: TitleCard? get() = queue?.upcoming ?: (session as? Load.Ok)?.value?.next?.takeIf { queue == null }
    val hasPrevious: Boolean get() = queue?.hasPrevious == true
    /** Shown briefly over the episode that just started, when the server skipped or jumped to get to it. */
    var episodeNote by mutableStateOf<String?>(null)
    private val startNotes = StartNotes()

    /** What the server answered, with a note over the video when it converts something. */
    private fun show(r: Load<PlaySession>) {
        session = r
        if (r is Load.Ok) {
            episodeNote = startNotes.text(episodeNote, r.value.note)
            stalls = QualityLogic.StallMeter(); raiseOffer = null
        }
    }

    init {
        if (queueId != null) viewModelScope.launch { runCatching { app.api.queue(queueId) }.getOrNull()?.let { q ->
            // align the mirror with the item being played, in case the queue moved on another device
            queue = QueueState(q.copy(index = q.items.indexOfFirst { it.id == startId }.takeIf { it >= 0 } ?: q.index))
        } }
        load(startId)
        viewModelScope.launch { subtitlesEnabled = runCatching { app.api.subtitlesStatus() }.getOrDefault(false) }
        viewModelScope.launch { preferredSubtitleLanguage = runCatching { app.api.preferences().subtitleLanguage }.getOrNull() }
        loadDub()
    }

    // ---- AI dubbing ----
    /** What this profile can be dubbed into (GET /ai/dub/languages); every dub control is hidden unless `enabled`. */
    var dubLanguages by mutableStateOf<DubLanguages?>(null); private set
    /** The profile's saved dub language and mix (GET /preferences). */
    var dubPrefs by mutableStateOf<Preferences?>(null); private set
    /** How far the dub of the playing session is; null when none is on. */
    var dubStatus by mutableStateOf<DubStatus?>(null)
    /** A plain message about a dub that could not start. */
    var dubNote by mutableStateOf<String?>(null)
    /** The play session whose dub the player has already picked (or the viewer turned off), so it is not picked again. */
    var dubHandled by mutableStateOf<String?>(null)
    /** A dub was asked for in the audio panel and needs a new play session first: the id of the session it was asked in, until the new one is looked at. */
    var dubRequestedFrom by mutableStateOf<String?>(null)
    val dubAvailable: Boolean get() = dubLanguages?.enabled == true && dubLanguages?.languages?.isNotEmpty() == true

    private fun loadDub() {
        viewModelScope.launch { dubLanguages = runCatching { app.api.dubLanguages() }.getOrNull() }
        viewModelScope.launch { dubPrefs = runCatching { app.api.preferences() }.getOrNull() }
    }

    /** Warm the dub of [session] up. The sound is switched by the player; this only tells the server. */
    fun dubStart(session: String, language: String, mix: String, positionMs: Long) {
        dubNote = null
        viewModelScope.launch {
            runCatching { app.api.dubStart(session, language, mix, positionMs) }
                .onSuccess { dubStatus = it }
                .onFailure { dubNote = friendly(it) }
        }
    }

    fun refreshDubStatus(session: String) {
        viewModelScope.launch { runCatching { app.api.dubStatus(session) }.onSuccess { dubStatus = it } }
    }

    /** Make [language] and [mix] this profile's dub; with [reloadAt] the play session is made again there to list the dub. */
    fun chooseDub(language: String, mix: String, reloadAt: Long?, fromSession: String? = null) {
        viewModelScope.launch {
            runCatching { app.api.setPreferences(dubLanguage = language, dubMix = mix) }
                .onSuccess { dubPrefs = it }
                .onFailure { dubNote = friendly(it); return@launch }
            if (reloadAt != null) { dubRequestedFrom = fromSession; reload(startMs = reloadAt) }
        }
    }

    fun defaultSubtitleLanguage(): String = SubtitleLogic.defaultLanguage(preferredSubtitleLanguage, java.util.Locale.getDefault().language)

    suspend fun searchSubtitles(lang: String): List<SubtitleHit> = app.api.searchSubtitles(currentId, lang)

    /**
     * Download [hit] for the file being played, then restart the play session at [startMs] and mark the new
     * track (index >= 2000) to be selected. [onError] gets a message when the download or restart fails.
     */
    fun downloadSubtitle(current: PlaySession, hit: SubtitleHit, startMs: Long, onError: (String) -> Unit, onDone: () -> Unit = {}) {
        if (restarting) return
        restarting = true
        viewModelScope.launch {
            try {
                app.api.downloadSubtitle(currentId, hit.osFileId, hit.language, current.fileId ?: fileId)
                val next = app.api.play(currentId, app.deviceProfile, audioIndex, null, startMs, fileId, askQuality, qualityWhy)
                subtitleIndex = null
                pendingSubtitle = SubtitleLogic.pickDownloaded(current.subtitles.map { it.index }, next.subtitles)?.index
                show(Load.Ok(next))
                onDone()
            } catch (e: kotlin.coroutines.cancellation.CancellationException) {
                throw e
            } catch (e: Throwable) {
                onError(SubtitleLogic.errorMessage(e))
            } finally {
                restarting = false
            }
        }
    }

    /** A play session for the Chromecast: HLS with the cast capability profile, from [startMs]. */
    suspend fun castSession(startMs: Long, uhd: Boolean): PlaySession =
        app.api.play(currentId, CastLogic.profile(uhd), audioIndex, null, startMs, fileId)

    /** Times this play was reopened after the stream stopped coming (at most twice a play). */
    var stallReloads = 0; private set

    /** The stream stopped coming though the server is fine: open it again from here. */
    fun reopenAfterStall(startMs: Long): Boolean {
        if (stallReloads >= 2) return false
        stallReloads++
        load(currentId, startMs = startMs)
        return true
    }

    fun load(id: String, audio: Int? = null, subtitle: Int? = null, startMs: Long? = null) {
        if (id != currentId) { qualityPick = null; qualityWhy = null; raiseOffer = null; recovery.reset(); audioIndex = null; subtitleIndex = null; fileId = null; stallReloads = 0 }
        currentId = id
        if (audio != null) audioIndex = audio
        if (subtitle != null) subtitleIndex = subtitle
        session = Load.Loading
        viewModelScope.launch {
            val r = loading { app.api.play(id, app.deviceProfile, audioIndex, subtitleIndex, startMs, fileId, askQuality, qualityWhy) }
            // nothing answering: the server is restarting, so wait for it instead of failing
            if (r is Load.Err) { val st = app.api.serverState(); if (st != ServerState.Up) { serverGone(startMs ?: 0L, st); return@launch } }
            if (r is Load.Err && r.code == "stream_stopped") { streamStopped(r.message); return@launch }
            show(r)
        }
    }

    /** New play call for the same title with a different audio track or burned-in subtitle, resuming at [startMs]. */
    fun reload(audioIndex: Int? = this.audioIndex, subtitleIndex: Int? = null, startMs: Long) {
        this.audioIndex = audioIndex; this.subtitleIndex = subtitleIndex
        session = Load.Loading
        viewModelScope.launch { show(loading { app.api.play(currentId, app.deviceProfile, this@PlayerVm.audioIndex, this@PlayerVm.subtitleIndex, startMs, fileId, askQuality, qualityWhy) }) }
    }

    // ---- picture quality ----
    /** Quality for this play: a pick in the Quality menu, or the level the server advised; null = this device's choice. */
    private var qualityPick: String? = null
    /** Set while following the server's advice to step down (its cause). */
    private var qualityWhy: String? = null
    private val askQuality: String get() = qualityPick ?: (app.settings.value?.quality ?: "auto")
    /** The stalls of the session playing now. */
    var stalls = QualityLogic.StallMeter(); private set
    /** The server says playback has been smooth: a sentence offering the way back to the original. */
    var raiseOffer by mutableStateOf<String?>(null); private set
    private var toldStorage: String? = null

    /** A pick in the Quality menu (remembered on this device), or [remember] false for the one-press way back to the original. */
    fun chooseQuality(q: String, remember: Boolean, startMs: Long) {
        if (remember) app.scope.launch { app.store.setQuality(q) }
        qualityPick = q; qualityWhy = null; raiseOffer = null
        reload(audioIndex, subtitleIndex, startMs)
    }

    /** Tells the server how the stream is going and follows its advice (step down, offer the way back, or say why not). */
    fun reportQuality(positionMs: Long, bandwidthKbps: Long? = null, bufferAheadMs: Long? = null) {
        val s = (session as? Load.Ok)?.value ?: return
        if (!QualityLogic.advisable(s.quality)) return
        val (n, ms) = stalls.totals(System.currentTimeMillis())
        viewModelScope.launch {
            val a = runCatching { app.api.sessionQuality(s.id, n, ms, bandwidthKbps?.takeIf { it > 0 }, bufferAheadMs) }.getOrNull() ?: return@launch
            if ((session as? Load.Ok)?.value?.id != s.id) return@launch
            when {
                a.action == "lower" && a.level != null -> { qualityPick = a.level; qualityWhy = a.cause ?: "connection"; reload(audioIndex, subtitleIndex, positionMs) }
                a.action == "raise" -> raiseOffer = a.message ?: "Playback has been smooth. You can go back to the original quality."
                a.cause == "storage" && a.message != null && toldStorage != s.id -> { toldStorage = s.id; episodeNote = a.message }
            }
        }
    }

    /** Which versions already failed to open in this play, so neither Retry nor the automatic switch comes back to one. */
    val recovery = StreamRecovery()

    /**
     * The version playing [s] won't open: note it and move to the next best other version at [startMs].
     * Automatic (retryWithOther) switches happen once per title; false when nothing else is left to try.
     */
    fun failedVersion(s: PlaySession, retryWithOther: Boolean, startMs: Long): Boolean {
        val failedId = s.fileId ?: Versions.default(s.versions)?.fileId
        recovery.recordFailure(failedId)
        if (retryWithOther && !recovery.canRetryAutomatically) return false
        val next = recovery.next(s.versions, failedId) ?: return false
        if (retryWithOther) recovery.noteAutomatic()
        switchVersion(next.fileId, startMs)
        return true
    }

    /** Another version of the same title at the same position. Track picks are per file, so they reset. */
    fun switchVersion(newFileId: String, startMs: Long) {
        fileId = newFileId; audioIndex = null; subtitleIndex = null
        session = Load.Loading
        viewModelScope.launch { show(loading { app.api.play(currentId, app.deviceProfile, null, null, startMs, newFileId, askQuality, qualityWhy) }) }
    }

    /** Next entry of the queue, or the next episode the server prepared. */
    fun advance() {
        val q = queue
        if (q == null) { nextCard?.let { episodeNote = it.note?.takeIf { n -> n.isNotBlank() }; load(it.id) }; return }
        viewModelScope.launch {
            val step = runCatching { app.api.queueNext(q.id) }.getOrNull()
            q.apply(step ?: return@launch)?.let { load(it.id) }
        }
    }

    fun back() {
        val q = queue ?: return
        viewModelScope.launch {
            val step = runCatching { app.api.queuePrevious(q.id) }.getOrNull()
            q.apply(step ?: return@launch)?.let { load(it.id) }
        }
    }

    // Fire-and-forget on the app scope so the final stop survives the screen leaving.
    fun report(sessionId: String, positionMs: Long, paused: Boolean) {
        app.scope.launch {
            try { app.api.progress(sessionId, positionMs, paused) }
            catch (e: kotlinx.coroutines.CancellationException) { throw e }
            catch (e: ApiException) { if (e.isStreamStopped) streamStopped(e.message) }
            catch (_: Exception) { }
        }
    }

    /** An admin stopped this stream: the words to show, until the viewer goes back to the title page. */
    var stoppedMessage by mutableStateOf<String?>(null)
        private set
    fun streamStopped(message: String?) { if (stoppedMessage == null) stoppedMessage = PlaybackErrors.stopped(message) }

    fun stop(sessionId: String, positionMs: Long) {
        app.scope.launch {
            runCatching { app.api.stop(sessionId, positionMs) }
            // Home may already be back on screen and asking: it asks again once the place is saved
            app.playedVersion += 1
        }
    }
}
