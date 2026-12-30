package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavHostController
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import dev.tachyon.android.AppContainer
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import dev.tachyon.android.data.*
import kotlinx.coroutines.launch

@Composable
fun TachyonRoot(app: AppContainer) {
    val settings by app.settings.collectAsState()
    val s = settings
    val accent = Color(s?.accent ?: 0xFFA8B8FF)
    TachyonTheme(accent, app.isTv) {
        CompositionLocalProvider(LocalMedia provides MediaCtx(s?.serverUrl.orEmpty(), s?.token)) {
            AmbientScaffold {
            val topInset = if (app.isTv) 0.dp else WindowInsets.safeDrawing.asPaddingValues().calculateTopPadding()
            CompositionLocalProvider(LocalTopInset provides topInset) {
            Box(Modifier.fillMaxSize().safeDrawingPaddingIfPhone()) {
                EmailSignInRunner(app)
                val invite = dev.tachyon.android.data.PendingInvite.invite
                when {
                    s == null -> Spinner()
                    invite != null -> {
                        val vm: JoinVm = viewModel(key = "join-${invite.server}-${invite.code}", factory = VmFactory { JoinVm(app, invite) })
                        JoinScreen(vm, signedInTo = if (s.token.isNullOrBlank()) null else s.serverUrl?.removePrefix("http://")?.removePrefix("https://"),
                            onCancel = { dev.tachyon.android.data.PendingInvite.invite = null },
                            onJoined = { dev.tachyon.android.data.PendingInvite.invite = null })
                    }
                    s.serverUrl.isNullOrBlank() -> {
                        val vm: ConnectVm = viewModel(factory = VmFactory { ConnectVm(app) })
                        val scope = rememberCoroutineScope()
                        ConnectScreen(vm, saved = s.savedServers, onUse = { url -> scope.launch { app.store.switchServer(url) } }) { }
                    }
                    s.token.isNullOrBlank() -> {
                        val vm: AuthVm = viewModel(key = s.serverUrl, factory = VmFactory { AuthVm(app) })
                        val scope = rememberCoroutineScope()
                        LoginScreen(vm, s.serverUrl, app) { scope.launch { app.store.clearServer() } }
                    }
                    // the account's default profile (Settings › When Tachyon opens): straight in
                    !app.pickedThisLaunch && !app.startChecked && ProfileStart.of(s.profiles) != null ->
                        DefaultProfileStart(app, s, ProfileStart.of(s.profiles)!!) { app.pickedThisLaunch = true }
                    // "Who's watching?" when the app starts (as Plex does), and whenever no profile is chosen
                    (s.askProfileOnLaunch && !app.pickedThisLaunch && s.profiles.isNotEmpty()) || (s.profileId == null && s.profiles.size > 1) ->
                        { SideEffect { app.startChecked = true }; ProfileGate(app, s, onDone = { app.pickedThisLaunch = true }) }
                    else -> { SideEffect { app.startChecked = true }; MainNav(app, s) }
                }
            }
            }
            }
        }
    }
}

/** Opens in the account's default profile: switches to it first when the session is on another one. */
@Composable
private fun DefaultProfileStart(app: AppContainer, s: Settings, def: Profile, onDone: () -> Unit) {
    LaunchedEffect(def.id) {
        if (s.profileId != def.id) {
            runCatching { app.api.selectProfile(def.id, null) }.onSuccess { app.store.setProfileSession(it, def.id) }
        }
        onDone()
    }
    Spinner()
}

@Composable
private fun Modifier.safeDrawingPaddingIfPhone(): Modifier = if (LocalIsTv.current) this else this.windowInsetsPadding(WindowInsets.safeDrawing)

private object Routes {
    const val HOME = "home"
    const val SEARCH = "search"
    const val SETTINGS = "settings"
    const val TASTE = "taste?edit={edit}"
    fun taste(edit: Boolean) = "taste?edit=$edit"
    const val REQUESTS = "requests"
    const val REQUESTS_ROUTE = "requests?q={q}"
    const val PROFILES = "profiles"
    const val TUNE = "tune"
    const val WHATTOWATCH = "whattowatch"
    const val MORE = "more"
    const val NEWHOT = "newhot"
    const val WATCHLIST = "watchlist"
    const val COLLECTIONS = "collections"
    const val COLLECTION = "collection/{id}"
    const val PLAYLISTS = "playlists"
    const val DOWNLOADS = "downloads"
    const val OFFLINEPLAY = "offlineplay/{id}"
    const val PLAYLIST = "playlist/{id}"
    const val LIVE = "live"
    const val LIVENETWORK = "livenetwork/{id}"
    fun liveNetwork(id: String) = "livenetwork/" + android.net.Uri.encode(id)
    const val RECORDINGS = "recordings"
    const val LIVEPLAY = "liveplay/{id}"
    const val YOUTUBE = "youtube"
    const val YTCHANNEL = "ytchannel/{id}"
    const val YTPLAY = "ytplay/{id}?restart={restart}"
    const val MUSIC = "music/{id}"
    const val ALBUM = "album/{id}"
    const val MUSIC_PLAYLIST = "music-playlist/{id}"
    const val ARTIST = "artist/{id}"
    const val NOWPLAYING = "nowplaying"
    const val PHOTOS = "photos/{id}"
    const val BOOKS = "books/{id}"
    const val BOOK = "book/{id}"
    const val READER = "reader/{id}"
    const val EPUB = "epub/{id}"
    const val LIBRARY = "library/{id}"
    const val TITLE = "title/{id}"
    const val TMDB = "tmdb/{media}/{id}"
    const val CATEGORY = "category/{id}"
    const val MUSIC_ARTIST_REQ = "music-request/artist/{id}"
    const val MUSIC_ALBUM_REQ = "music-request/album/{id}"
    const val PLAYER = "player/{id}?queue={queue}&file={file}&course={course}&speed={speed}"
    const val COURSES = "courses/{id}"
    const val COURSE = "course/{id}"
    fun library(id: String) = "library/$id"
    fun title(id: String) = "title/$id"
    fun category(id: String) = "category/" + android.net.Uri.encode(id)
    fun musicArtistReq(mbid: String) = "music-request/artist/$mbid"
    fun musicAlbumReq(mbid: String) = "music-request/album/$mbid"
    /** The full page for a title the library doesn't have; [media] is `movie` or `tv`. */
    fun tmdb(media: String, id: Long) = "tmdb/$media/$id"
    fun courses(id: String) = "courses/$id"
    fun course(id: String) = "course/$id"
    /** A lesson of [course]: the player keeps that course's playback speed, starting at [speed]. */
    fun lesson(id: String, course: String, speed: Float) = player(id, course = course, speed = speed)
    fun player(id: String, queue: String? = null, file: String? = null, course: String? = null, speed: Float? = null): String {
        val q = listOfNotNull(queue?.let { "queue=" + android.net.Uri.encode(it) }, file?.let { "file=" + android.net.Uri.encode(it) }, course?.let { "course=" + android.net.Uri.encode(it) }, speed?.let { "speed=$it" })
        return "player/$id" + if (q.isEmpty()) "" else "?" + q.joinToString("&")
    }
    fun offlinePlay(id: String) = "offlineplay/$id"
    fun collection(id: String) = "collection/$id"
    fun playlist(id: String) = "playlist/$id"
    fun music(id: String) = "music/$id"
    fun album(id: String) = "album/$id"
    fun musicPlaylist(id: String) = "music-playlist/$id"
    fun artist(id: String) = "artist/$id"
    fun photos(id: String) = "photos/$id"
    fun books(id: String) = "books/$id"
    fun liveplay(id: String) = "liveplay/$id"
    fun ytChannel(id: String) = "ytchannel/" + android.net.Uri.encode(id)
    fun ytPlay(id: String, restart: Boolean = false) = "ytplay/$id" + if (restart) "?restart=true" else ""
    fun forLibrary(l: Library): String = when (l.kind) {
        "music" -> music(l.id)
        "photos" -> photos(l.id)
        "books" -> books(l.id)
        "courses" -> courses(l.id)
        "live" -> LIVE
        else -> library(l.id)
    }
}

private val VIDEO_KINDS = setOf("movies", "shows", "anime")

private fun NavBackStackEntry.arg(name: String) = arguments?.getString(name).orEmpty()
private val idArg = listOf(navArgument("id") { type = NavType.StringType })

@Composable
private fun MainNav(app: AppContainer, settings: Settings) {
    val nav = rememberNavController()
    val scope = rememberCoroutineScope()
    // Everything is keyed to the active profile so lists and progress reload when it changes.
    key(settings.profileId) {
        // another profile, or signing out: a minimised video ends
        DisposableEffect(Unit) { onDispose { app.videoHold.close() } }
        val featuresVm: FeaturesVm = viewModel(key = "features-${settings.profileId}", factory = VmFactory { FeaturesVm(app) })
        val libs = (featuresVm.libraries as? Load.Ok)?.value.orEmpty()
        val features = Features(libs, featuresVm.liveEnabled, featuresVm.requestsEnabled, featuresVm.youtubeEnabled)
        val me: ProfilesVm = viewModel(factory = VmFactory { ProfilesVm(app) })
        LaunchedEffect(settings.token) { me.refresh() }
        // Tachyon's own Chromecast receiver, when the server has one: Cast picks it up next start.
        val castCtx = androidx.compose.ui.platform.LocalContext.current
        LaunchedEffect(settings.token) {
            runCatching { app.api.status() }.onSuccess { dev.tachyon.android.data.CastLogic.remember(castCtx, it.castAppId) }
        }

        fun playQueue(req: QueueRequest) {
            scope.launch {
                val q = app.startQueue(req)
                val item = q?.items?.getOrNull(q.index)
                if (q != null && item != null) nav.navigate(Routes.player(item.id, q.id))
            }
        }
        fun playMusic(req: MusicQueueRequest) {
            scope.launch {
                runCatching { app.api.musicQueue(req.copy(profile = MusicProfile(AudioQueueLogic.DIRECT_CODECS))) }.onSuccess { q ->
                    app.audio.playTracks(q.items, AudioQueueLogic.startIndex(q, req.startTrackId))
                }
            }
        }
        val musicActions = MusicActions(
            playAlbum = { id, shuffle, start -> playMusic(MusicQueueRequest(albumId = id, shuffle = shuffle.takeIf { it }, startTrackId = start)) },
            playArtist = { id, shuffle -> playMusic(MusicQueueRequest(artistId = id, shuffle = shuffle.takeIf { it })) },
            openAlbum = { nav.navigate(Routes.album(it)) },
            openArtist = { nav.navigate(Routes.artist(it)) },
            playPlaylist = { id, shuffle, start -> playMusic(MusicQueueRequest(playlistId = id, shuffle = shuffle.takeIf { it }, startTrackId = start)) },
            openPlaylist = { nav.navigate(Routes.musicPlaylist(it)) },
        )
        val open: (TitleCard) -> Unit = { c ->
            if (c.isEpisode && c.playable) nav.navigate(Routes.player(c.id)) else nav.navigate(Routes.title(c.id))
        }
        val chartActions = ChartActions({ nav.navigate(Routes.title(it)) }, { media, id -> nav.navigate(Routes.tmdb(media, id)) }, { nav.navigate(Routes.ytPlay(it)) })
        val shell: @Composable (String, @Composable (@Composable () -> Unit) -> Unit) -> Unit = { route, content ->
            Shell(route, nav, features, settings, app.audio, content)
        }
        // A profile that hasn't told us its taste (or skipped) is asked once, on whichever device it opens.
        val gate: TasteGateVm = viewModel(key = "taste-gate-${settings.profileId}", factory = VmFactory { TasteGateVm(app) })
        LaunchedEffect(gate.needsOnboarding) {
            if (gate.needsOnboarding) {
                gate.handled()
                runCatching { nav.navigate(Routes.taste(edit = false)) }
            }
        }
        // A link from the web app's "Open in app": a live channel plays; a watch party asks to join.
        var joinCode by remember { mutableStateOf<String?>(null) }
        var otherServer by remember { mutableStateOf<String?>(null) }
        val link = PendingLink.link
        LaunchedEffect(link) {
            when (link) {
                is DeepLink.Live -> nav.navigate(Routes.liveplay(link.channelId))
                is DeepLink.Party -> joinCode = link.code
                is DeepLink.Item -> if (link.server != null && !dev.tachyon.android.data.ShareLink.same(link.server, settings.serverUrl)) otherServer = link.server else nav.navigate(
                    when (link.kind) { "album" -> Routes.album(link.id); "book" -> Routes.BOOK.replace("{id}", link.id); else -> Routes.title(link.id) },
                )
                null -> return@LaunchedEffect
            }
            PendingLink.link = null
        }
        otherServer?.let { s ->
            TDialog("Another server", { otherServer = null }) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("This link is for the Tachyon server at $s, but you're signed in to a different one. Switch servers in Settings, then open the link again.", fontSize = 14.sp)
                    TButton("OK", { otherServer = null })
                }
            }
        }
        // A TV's QR code read by the phone's camera: ask, then sign the TV in.
        PendingPair.link?.let { pl ->
            PairLinkDialog(app, pl, settings.serverUrl, settings.profile?.name ?: settings.user?.name ?: "you") { PendingPair.link = null }
        }
        joinCode?.let { code ->
            JoinPartyDialog(app, onJoin = { id -> joinCode = null; nav.navigate(Routes.player(id)) }, initialCode = code, onJoinLive = { ch -> joinCode = null; nav.navigate(Routes.liveplay(ch)) }) { joinCode = null }
        }
        // The Categories sheet (from Home's chips); a pick opens that category's page.
        var categories by remember { mutableStateOf(false) }
        if (categories) CategorySheet(app, onPick = { id -> categories = false; nav.navigate(Routes.category(id)) }, onDismiss = { categories = false })
        val showsLib = features.video.firstOrNull { it.kind == "shows" }
        val moviesLib = features.video.firstOrNull { it.kind == "movies" }
        val homeChips: @Composable () -> Unit = {
            HomeChips(
                showsLib?.let { l -> { nav.navigate(Routes.library(l.id)) } },
                moviesLib?.let { l -> { nav.navigate(Routes.library(l.id)) } },
                onCategories = { categories = true },
            )
        }
        // With no network the app opens on what is on the device.
        val start = remember { if (app.offline.network.currentlyOnline()) Routes.HOME else Routes.DOWNLOADS }
        CompositionLocalProvider(LocalOpenMusicPlaylist provides { nav.navigate(Routes.musicPlaylist(it)) }, LocalMusicToRequest provides MusicToRequestNav({ nav.navigate(Routes.musicArtistReq(it)) }, { nav.navigate(Routes.musicAlbumReq(it)) })) {
        Box(Modifier.fillMaxSize()) {
        NavHost(nav, startDestination = start, modifier = Modifier.fillMaxSize()) {
            composable(Routes.MUSIC_ARTIST_REQ, idArg) { e ->
                val id = e.arg("id")
                val vm: MusicToRequestVm = viewModel(key = "mr-artist-$id-${settings.profileId}", factory = VmFactory { MusicToRequestVm(app, id, album = false) })
                shell(Routes.musicArtistReq(id)) { _ -> MusicArtistToRequestScreen(vm) }
            }
            composable(Routes.MUSIC_ALBUM_REQ, idArg) { e ->
                val id = e.arg("id")
                val vm: MusicToRequestVm = viewModel(key = "mr-album-$id-${settings.profileId}", factory = VmFactory { MusicToRequestVm(app, id, album = true) })
                shell(Routes.musicAlbumReq(id)) { _ -> MusicAlbumToRequestScreen(vm) }
            }
            composable(Routes.HOME) {
                val vm: HomeVm = viewModel(factory = VmFactory { HomeVm(app) })
                var first by remember { mutableStateOf(true) }
                LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { if (first) first = false else vm.refresh() }
                shell(Routes.HOME) { header ->
                    HomeScreen(
                        vm,
                        HomeActions(
                            { nav.navigate(Routes.player(it)) }, open, { nav.navigate(Routes.title(it)) },
                            chartRow = { c -> ChartRow(c, chartActions, onSeeAll = { app.newHotTop = (c.service ?: c.id) to c.id.endsWith("-films"); nav.navigate(Routes.NEWHOT) { launchSingleTop = true } }) },
                            openCategory = { nav.navigate(Routes.category(it)) },
                            openTmdb = { media, id -> nav.navigate(Routes.tmdb(media, id)) },
                            chips = homeChips,
                            notSure = { nav.navigate(Routes.WHATTOWATCH) },
                            update = { UpdateNotice(app.updater) },
                            prompt = { TunePromptCard(app, settings.profileId.toString(), onRate = { nav.navigate(Routes.TUNE) }) },
                        ),
                        header,
                    )
                }
            }
            composable(Routes.CATEGORY, idArg) { e ->
                val id = e.arg("id")
                val vm: CategoryVm = viewModel(key = "category-$id-${settings.profileId}", factory = VmFactory { CategoryVm(app, id) })
                shell(Routes.category(id)) { _ -> CategoryScreen(vm, open, onBack = { nav.popBackStack() }) { media, tmdb -> nav.navigate(Routes.tmdb(media, tmdb)) } }
            }
            composable(Routes.LIBRARY, idArg) { e ->
                val id = e.arg("id")
                val vm: LibraryVm = viewModel(key = "lib-$id", factory = VmFactory { LibraryVm(app, id) })
                shell(Routes.library(id)) { _ ->
                    LibraryScreen(vm, features.video, id, onSwitch = { nav.navigate(Routes.library(it)) { popUpTo(Routes.HOME) } }, onOpen = open)
                }
            }
            composable(Routes.SEARCH) {
                val vm: SearchVm = viewModel(factory = VmFactory { SearchVm(app) })
                shell(Routes.SEARCH) { _ ->
                    SearchScreen(
                        vm, open, if (features.requestsEnabled) ({ q -> nav.navigate("${Routes.REQUESTS}?q=" + android.net.Uri.encode(q)) }) else null,
                        onPlay = { nav.navigate(Routes.player(it)) }, onTellTaste = { nav.navigate(Routes.taste(edit = true)) },
                        onWatchChannel = { nav.navigate(Routes.liveplay(it)) },
                        onOpenTmdb = { media, id -> nav.navigate(Routes.tmdb(media, id)) },
                        hasMusic = features.music.isNotEmpty(), hasBooks = features.books.isNotEmpty(),
                        onOpenAlbum = { nav.navigate(Routes.album(it)) },
                        onOpenBook = { nav.navigate(Routes.BOOK.replace("{id}", it.id)) },
                        onOpenArtist = { nav.navigate(Routes.artist(it)) },
                        chips = SearchChipActions(
                            playTitle = { c ->
                                scope.launch {
                                    if (c.kind != "show") { nav.navigate(Routes.player(SearchChips.playTargetId(c.kind, c.id, null))); return@launch }
                                    // a show plays its next (or resumed) episode; if that can't be read, open its page
                                    val d = runCatching { app.api.title(c.id) }.getOrNull()
                                    if (d == null) nav.navigate(Routes.title(c.id)) else nav.navigate(Routes.player(SearchChips.playTargetId("show", c.id, d.next?.id)))
                                }
                            },
                            playAlbum = { musicActions.playAlbum(it, false, null) },
                            playArtist = { musicActions.playArtist(it, false) },
                            playBook = { b ->
                                scope.launch {
                                    if (b.kind == "audiobook") {
                                        runCatching { app.api.book(b.id) }.onSuccess { app.audio.playBook(it); nav.navigate(Routes.NOWPLAYING) }.onFailure { nav.navigate(Routes.BOOK.replace("{id}", b.id)) }
                                    } else nav.navigate((if (b.kind == "ebook" && b.format.equals("epub", true)) Routes.EPUB else Routes.READER).replace("{id}", b.id))
                                }
                            },
                        ),
                    )
                }
            }
            composable(Routes.TUNE) {
                val vm: TuneVm = viewModel(factory = VmFactory { TuneVm(app) })
                shell(Routes.TUNE) { _ -> TuneScreen(vm, onTrailer = { nav.navigate(Routes.ytPlay(it)) }, onBack = { nav.popBackStack() }) }
            }
            composable(Routes.WHATTOWATCH) {
                val vm: WhatToWatchVm = viewModel(key = "wtw-${settings.profileId}", factory = VmFactory { WhatToWatchVm(app) })
                shell(Routes.WHATTOWATCH) { _ -> WhatToWatchScreen(vm, onOpenTitle = { nav.navigate(Routes.title(it)) }, onClose = { nav.popBackStack() }) }
            }
            composable(Routes.TASTE, listOf(navArgument("edit") { type = NavType.BoolType; defaultValue = false })) { e ->
                val editing = e.arguments?.getBoolean("edit") ?: false
                val vm: TasteVm = viewModel(key = "taste-${settings.profileId}-$editing", factory = VmFactory { TasteVm(app) })
                val plex: PlexVm = viewModel(key = "plex-${settings.profileId}", factory = VmFactory { PlexVm(app) })
                val name = settings.profiles.firstOrNull { it.id == settings.profileId }?.name ?: settings.profiles.firstOrNull()?.name ?: "you"
                TasteScreen(
                    vm, plex, name, editing,
                    onClose = { nav.popBackStack() },
                    onOpenDiscover = { nav.navigate(Routes.SEARCH) { popUpTo(Routes.HOME) } },
                )
            }
            composable(Routes.REQUESTS_ROUTE, listOf(navArgument("q") { type = NavType.StringType; nullable = true; defaultValue = null })) { e ->
                val q = e.arguments?.getString("q").orEmpty()
                val vm: RequestsVm = viewModel(key = "requests-$q", factory = VmFactory { RequestsVm(app, q) })
                shell(Routes.REQUESTS) { _ -> RequestsScreen(vm, { nav.navigate(Routes.title(it)) }, { media, id -> nav.navigate(Routes.tmdb(media, id)) }) }
            }
            composable(Routes.MORE) {
                if (app.isTv) {
                    // a TV has no My Stuff: joining a watch party with a code is here
                    shell(Routes.MORE) { header -> MoreScreen(features, header, true) { r -> if (r == JOIN_PARTY) joinCode = "" else nav.navigate(r) } }
                } else {
                    val vm: MyStuffVm = viewModel(key = "mine-${settings.profileId}", factory = VmFactory { MyStuffVm(app) })
                    // back from a title's page: My List may have changed there
                    var first by remember { mutableStateOf(true) }
                    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { if (first) first = false else vm.refreshWaiting() }
                    shell(Routes.MORE) { _ ->
                        MyStuffScreen(
                            vm, features, settings.profile?.name ?: settings.user?.name ?: "You", profile = settings.profile, onGo = { nav.navigate(it) }, onOpenTitle = { nav.navigate(Routes.title(it)) }, onPlay = { nav.navigate(Routes.player(it)) },
                            routes = MyStuffRoutes(
                                Routes.COLLECTIONS, Routes.PLAYLISTS, Routes.YOUTUBE, Routes.RECORDINGS, Routes.WATCHLIST, Routes.DOWNLOADS, Routes.SETTINGS, Routes.PROFILES,
                                Routes::library, Routes::music, Routes::books, Routes::photos, Routes::courses,
                            ),
                            onOpenTmdb = { media, id -> nav.navigate(Routes.tmdb(media, id)) },
                        )
                    }
                }
            }
            composable(Routes.NEWHOT) {
                val vm: NewHotVm = viewModel(key = "newhot-${settings.profileId}", factory = VmFactory { NewHotVm(app) })
                // back from a title's page: its request may have changed there
                var first by remember { mutableStateOf(true) }
                LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { if (first) first = false else vm.refresh() }
                shell(Routes.NEWHOT) { _ ->
                    NewHotScreen(
                        app, vm, chartActions,
                        onOpenTitle = { nav.navigate(Routes.title(it)) }, onPlay = { nav.navigate(Routes.player(it)) },
                    )
                }
            }
            composable(Routes.SETTINGS) {
                val vm: SettingsVm = viewModel(factory = VmFactory { SettingsVm(app) })
                val profiles: ProfileAdminVm = viewModel(factory = VmFactory {
                    ProfileAdminVm(
                        putPin = { id, pin, current -> app.api.setProfilePin(id, pin, current) },
                        putRating = { id, rating -> app.api.setProfileRating(id, rating) },
                        refresh = { app.store.refreshAccount(app.api.me()) },
                        putEdit = { id, name, color, icon -> app.api.editProfile(id, name, color, icon) },
                    )
                })
                val plex: PlexVm = viewModel(key = "plex-${settings.profileId}", factory = VmFactory { PlexVm(app) })
                val youtube: YouTubeVm? = if (features.youtubeEnabled) viewModel(key = "youtube-${settings.profileId}", factory = VmFactory { YouTubeVm(app) }) else null
                val history: HistoryImportVm = viewModel(key = "history-${settings.profileId}", factory = VmFactory { HistoryImportVm(app) })
                shell(Routes.SETTINGS) { _ -> SettingsScreen(vm, profiles, settings, plex, youtube = youtube, history = history, onEditTaste = { nav.navigate(Routes.taste(edit = true)) }) { nav.navigate(Routes.PROFILES) } }
            }
            composable(Routes.PROFILES) {
                ProfileGate(app, settings, onCancel = { nav.popBackStack() }, onDone = { nav.popBackStack() })
            }
            composable(Routes.WATCHLIST) {
                val vm: WatchlistVm = viewModel(key = "watchlist", factory = VmFactory { WatchlistVm(app) })
                LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { vm.reload() }
                shell(Routes.WATCHLIST) { _ -> WatchlistScreen(vm, open) }
            }
            composable(Routes.DOWNLOADS) {
                shell(Routes.DOWNLOADS) { header -> DownloadsScreen(app, header) { nav.navigate(Routes.offlinePlay(it)) } }
            }
            composable(Routes.OFFLINEPLAY, idArg) { e ->
                OfflinePlayerScreen(app, e.arg("id")) { nav.popBackStack() }
            }
            composable(Routes.COLLECTIONS) {
                val vm: CollectionsVm = viewModel(key = "collections", factory = VmFactory { CollectionsVm(app) })
                shell(Routes.COLLECTIONS) { _ ->
                    CollectionsScreen(vm, chartRow = { c -> ChartRow(c, chartActions) }) {
                        nav.navigate(Routes.collection(it.id))
                    }
                }
            }
            composable(Routes.COLLECTION, idArg) { e ->
                val id = e.arg("id")
                val info: LoadVm<CollectionSummary> = viewModel(key = "coll-info-$id", factory = VmFactory { LoadVm { app.api.collection(id) } })
                val vm: PagedListVm<TitleCard> = viewModel(key = "coll-$id", factory = VmFactory { PagedListVm { c -> app.api.collectionTitles(id, c) } })
                CollectionScreen(info.state, vm, onPlay = { shuffle -> playQueue(QueueState.request(collectionId = id, shuffle = shuffle)) }, onOpen = open)
            }
            composable(Routes.PLAYLISTS) {
                val vm: LoadVm<List<PlaylistSummary>> = viewModel(key = "playlists", factory = VmFactory { LoadVm { app.api.playlists() } })
                LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { vm.refresh() }
                shell(Routes.PLAYLISTS) { _ ->
                    PlaylistsScreen(vm, onOpen = { nav.navigate(Routes.playlist(it.id)) }, onCreate = { name -> vm.mutate({ app.api.createPlaylist(name) }) })
                }
            }
            composable(Routes.PLAYLIST, idArg) { e ->
                val id = e.arg("id")
                val vm: LoadVm<PlaylistDetail> = viewModel(key = "playlist-$id", factory = VmFactory { LoadVm { app.api.playlist(id) } })
                PlaylistScreen(
                    vm,
                    onPlay = { shuffle, start -> playQueue(QueueState.request(playlistId = id, shuffle = shuffle, startItemId = start)) },
                    onRemove = { item -> vm.mutate({ app.api.removeFromPlaylist(id, item) }) },
                    onDelete = { scope.launch { runCatching { app.api.deletePlaylist(id) }; nav.popBackStack() } },
                    onOpen = open,
                )
            }
            composable(Routes.LIVE) {
                LiveHome(app, LiveTab.Networks, features, shell, nav)
            }
            composable(Routes.LIVENETWORK, idArg) { e ->
                val id = e.arg("id")
                val vm: NetworkVm = viewModel(key = "livenetwork-$id", factory = VmFactory { NetworkVm(app, id) })
                val nets: NetworksVm = viewModel(factory = VmFactory { NetworksVm(app) })
                LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { vm.refresh() }
                shell(Routes.LIVE) { _ ->
                    LiveNetworkScreen(
                        vm, (nets.state as? Load.Ok)?.value.orEmpty(),
                        onWatch = { nav.navigate(Routes.liveplay(it)) }, onOpenNetwork = { nav.navigate(Routes.liveNetwork(it)) { popUpTo(Routes.LIVE) } },
                        onBack = { nav.popBackStack() },
                    )
                }
            }
            composable(Routes.RECORDINGS) {
                LiveHome(app, LiveTab.Recordings, features, shell, nav)
            }
            composable(Routes.LIVEPLAY, idArg) { e ->
                val id = e.arg("id")
                val vm: LivePlayerVm = viewModel(key = "liveplay-$id", factory = VmFactory { LivePlayerVm(app, id) })
                LivePlayerScreen(vm, vm.channels, onExit = { nav.popBackStack() })
            }
            composable(Routes.YOUTUBE) {
                val vm: YouTubeVm = viewModel(key = "youtube-${settings.profileId}", factory = VmFactory { YouTubeVm(app) })
                shell(Routes.YOUTUBE) { header -> YouTubeScreen(vm, header) { nav.navigate(Routes.ytPlay(it)) } }
            }
            composable(Routes.YTCHANNEL, idArg) { e ->
                val id = e.arg("id")
                val vm: YouTubeChannelVm = viewModel(key = "ytchannel-$id", factory = VmFactory { YouTubeChannelVm(app, id) })
                YouTubeChannelScreen(vm) { nav.navigate(Routes.ytPlay(it)) }
            }
            composable(Routes.YTPLAY, listOf(navArgument("id") { type = NavType.StringType }, navArgument("restart") { type = NavType.BoolType; defaultValue = false })) { e ->
                val id = e.arg("id")
                val restart = e.arguments?.getBoolean("restart") ?: false
                val vm: YouTubePlayerVm = viewModel(key = "ytplay-$id-$restart", factory = VmFactory { YouTubePlayerVm(app, id, restart) })
                YouTubePlayerScreen(vm, onExit = { nav.popBackStack() })
            }
            composable(Routes.MUSIC, idArg) { e ->
                val id = e.arg("id")
                val albums: PagedListVm<AlbumCard> = viewModel(key = "albums-$id", factory = VmFactory { PagedListVm { c -> app.api.albums(id, "title", c) } })
                val artists: PagedListVm<ArtistCard> = viewModel(key = "artists-$id", factory = VmFactory { PagedListVm { c -> app.api.artists(id, c) } })
                val picks: PicksVm = viewModel(key = "music-picks-$id", factory = VmFactory { PicksVm(app, id, books = false) })
                val playlists: MusicPlaylistsVm = viewModel(key = "music-playlists-${settings.profileId}", factory = VmFactory { MusicPlaylistsVm(app) })
                shell(Routes.music(id)) { _ -> MusicScreen(albums, artists, musicActions, picks, playlists) }
            }
            composable(Routes.ALBUM, idArg) { e ->
                val id = e.arg("id")
                val vm: LoadVm<AlbumDetail> = viewModel(key = "album-$id", factory = VmFactory { LoadVm { app.api.album(id) } })
                val playlists: MusicPlaylistsVm = viewModel(key = "music-playlists-${settings.profileId}", factory = VmFactory { MusicPlaylistsVm(app) })
                BackedScreen(app.audio, nav) { AlbumScreen(vm, musicActions, playlists) }
            }
            composable(Routes.MUSIC_PLAYLIST, idArg) { e ->
                val id = e.arg("id")
                val vm: MusicPlaylistVm = viewModel(key = "music-playlist-$id", factory = VmFactory { MusicPlaylistVm(app, id) })
                BackedScreen(app.audio, nav) { MusicPlaylistScreen(vm, musicActions, id) { nav.popBackStack() } }
            }
            composable(Routes.ARTIST, idArg) { e ->
                val id = e.arg("id")
                val vm: LoadVm<ArtistDetail> = viewModel(key = "artist-$id", factory = VmFactory { LoadVm { app.api.artist(id) } })
                BackedScreen(app.audio, nav) { ArtistScreen(vm, musicActions) }
            }
            composable(Routes.NOWPLAYING) { NowPlayingScreen(app.audio, onClose = { nav.popBackStack() }) }
            composable(Routes.PHOTOS, idArg) { e ->
                val id = e.arg("id")
                val vm: PagedListVm<PhotoCard> = viewModel(key = "photos-$id", factory = VmFactory { PagedListVm { c -> app.api.photos(id, c) } })
                var viewer by remember { mutableStateOf<Int?>(null) }
                viewer?.let { PhotoViewer(vm, it) { viewer = null } } ?: shell(Routes.photos(id)) { _ -> PhotosScreen(vm) { viewer = it } }
            }
            composable(Routes.BOOKS, idArg) { e ->
                val id = e.arg("id")
                shell(Routes.books(id)) { _ -> BooksScreen(app, id) { nav.navigate(Routes.BOOK.replace("{id}", it.id)) } }
            }
            composable(Routes.COURSES, idArg) { e ->
                val id = e.arg("id")
                val vm: CoursesVm = viewModel(key = "courses-$id", factory = VmFactory { CoursesVm(app, id) })
                shell(Routes.courses(id)) { _ ->
                    CoursesScreen(vm, features.courses, id, onSwitch = { nav.navigate(Routes.courses(it)) { popUpTo(Routes.HOME) } }, onOpen = { nav.navigate(Routes.course(it.id)) })
                }
            }
            composable(Routes.COURSE, idArg) { e ->
                val id = e.arg("id")
                val vm: CourseVm = viewModel(key = "course-$id", factory = VmFactory { CourseVm(app, id) })
                shell(Routes.course(id)) { _ ->
                    CourseScreen(vm, onPlay = { lesson ->
                        val speed = (vm.state as? Load.Ok)?.value?.speed
                        nav.navigate(Routes.lesson(lesson, id, dev.tachyon.android.data.CourseLogic.speedOf(speed)))
                    })
                }
            }
            composable(Routes.BOOK, idArg) { e ->
                val id = e.arg("id")
                val vm: BookVm = viewModel(key = "book-$id", factory = VmFactory { BookVm(app, id) })
                LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { vm.refresh() }
                BackedScreen(app.audio, nav) { BookScreen(vm, onListen = { nav.navigate(Routes.NOWPLAYING) }, onRead = { b ->
                    // EPUBs open in the built-in reader; PDFs and comics still in the web reader
                    nav.navigate((if (b.kind == "ebook" && b.format.equals("epub", true)) Routes.EPUB else Routes.READER).replace("{id}", id))
                }) }
            }
            composable(Routes.READER, idArg) { e ->
                ReaderWebScreen(settings.serverUrl.orEmpty(), settings.token, settings.profileId, e.arg("id")) { nav.popBackStack() }
            }
            composable(Routes.EPUB, idArg) { e ->
                EpubReaderScreen(app, e.arg("id")) { nav.popBackStack() }
            }
            composable(
                Routes.TMDB,
                listOf(navArgument("media") { type = NavType.StringType }, navArgument("id") { type = NavType.LongType }),
            ) { e ->
                val media = e.arg("media")
                val tmdbId = e.arguments?.getLong("id") ?: 0L
                val vm: TmdbTitleVm = viewModel(key = "tmdb-$media-$tmdbId", factory = VmFactory { TmdbTitleVm(app, media, tmdbId) })
                TmdbTitleScreen(
                    vm,
                    onBack = { nav.popBackStack() },
                    onTrailer = { nav.navigate(Routes.ytPlay(it)) },
                    // the library has it after all: its own page takes this one's place
                    onOpenTitle = { id -> nav.navigate(Routes.title(id)) { popUpTo(Routes.TMDB) { inclusive = true } } },
                    onOpenTmdb = { m, id -> nav.navigate(Routes.tmdb(m, id)) },
                )
            }
            composable(Routes.TITLE, idArg) { e ->
                val id = e.arg("id")
                val vm: TitleVm = viewModel(key = "title-$id", factory = VmFactory { TitleVm(app, id) })
                val actions: TitleActionsVm = viewModel(key = "title-actions-$id", factory = VmFactory { TitleActionsVm(app, id) })
                var first by remember { mutableStateOf(true) }
                LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { if (first) first = false else vm.refresh() }
                TitleScreen(app, vm, actions, onPlay = { id, file -> nav.navigate(Routes.player(id, file = file)) }, onShuffle = { playQueue(QueueState.request(titleId = it, shuffle = true)) }, onDownloads = { nav.navigate(Routes.DOWNLOADS) }, onBack = { nav.popBackStack() }, onTrailer = { nav.navigate(Routes.ytPlay(it)) })
            }
            composable(
                Routes.PLAYER,
                listOf(
                    navArgument("id") { type = NavType.StringType },
                    navArgument("queue") { type = NavType.StringType; nullable = true; defaultValue = null },
                    navArgument("file") { type = NavType.StringType; nullable = true; defaultValue = null },
                    navArgument("course") { type = NavType.StringType; nullable = true; defaultValue = null },
                    navArgument("speed") { type = NavType.StringType; nullable = true; defaultValue = null },
                ),
            ) { e ->
                val id = e.arg("id")
                val queue = e.arguments?.getString("queue")
                val file = e.arguments?.getString("file")
                val course = e.arguments?.getString("course")
                val courseSpeed = dev.tachyon.android.data.CourseLogic.speedOf(e.arguments?.getString("speed")?.toDoubleOrNull())
                // The player and its session live in the holder, so Back can shrink it into a window that plays on.
                val hold = app.videoHold
                val key = "play-$id-$queue-$file"
                val route = Routes.player(id, queue, file, course, e.arguments?.getString("speed")?.toFloatOrNull())
                val vm = remember(key) { hold.vmFor(key, route) { PlayerVm(app, id, queue, file, course, courseSpeed) } }
                LaunchedEffect(key) { hold.expanded() }
                DisposableEffect(key) { onDispose { hold.forget(key) } }
                val tv = LocalIsTv.current
                PlayerScreen(vm, onExit = { nav.popBackStack() }, onMinimise = if (tv) null else ({ nav.popBackStack() }))
            }
        }
        // The small video window over every other screen while a video is minimised (phones and tablets).
        if (!LocalIsTv.current) {
            val route = nav.currentBackStackEntryAsState().value?.destination?.route.orEmpty()
            // another player takes over: the minimised video ends. The full player itself shows the picture instead of the window.
            LaunchedEffect(route) { if (route.startsWith("liveplay") || route.startsWith("ytplay") || route.startsWith("offlineplay")) app.videoHold.close() }
            if (!route.startsWith("player") && !route.startsWith("liveplay") && !route.startsWith("ytplay") && !route.startsWith("offlineplay")) {
                VideoMiniPlayer(app.videoHold, onExpand = { nav.navigate(it) })
            }
        }
        }
        }
    }
}

@Composable
private fun LiveHome(app: AppContainer, tab: LiveTab, features: Features, shell: @Composable (String, @Composable (@Composable () -> Unit) -> Unit) -> Unit, nav: NavHostController) {
    val networks: NetworksVm = viewModel(factory = VmFactory { NetworksVm(app) })
    val channels: ChannelsVm = viewModel(factory = VmFactory { ChannelsVm(app) })
    val guide: GuideVm = viewModel(factory = VmFactory { GuideVm(app) })
    val recordings: RecordingsVm = viewModel(factory = VmFactory { RecordingsVm(app) })
    var first by remember { mutableStateOf(true) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { if (first) first = false else { recordings.refresh(); channels.refresh(); networks.refresh() } }
    shell(if (tab == LiveTab.Recordings) Routes.RECORDINGS else Routes.LIVE) { _ ->
        LiveTvScreen(tab, networks, channels, guide, recordings, onWatch = { nav.navigate(Routes.liveplay(it)) }, onPlayRecording = { nav.navigate(Routes.player(it)) }, onOpenNetwork = { nav.navigate(Routes.liveNetwork(it)) })
    }
}

/** A detail screen with the mini player under it so music keeps its controls on screen. */
@Composable
private fun BackedScreen(hub: dev.tachyon.android.audio.AudioHub, nav: NavHostController, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxSize()) {
        Box(Modifier.weight(1f)) { content() }
        MiniPlayer(hub) { nav.navigate(Routes.NOWPLAYING) }
    }
}

/** What the server offers; navigation entries come from this. */
data class Features(val libraries: List<Library>, val liveEnabled: Boolean, val requestsEnabled: Boolean = false, val youtubeEnabled: Boolean = false) {
    val video get() = libraries.filter { it.kind in VIDEO_KINDS }
    val music get() = libraries.filter { it.kind == "music" }
    val photos get() = libraries.filter { it.kind == "photos" }
    val books get() = libraries.filter { it.kind == "books" }
    val courses get() = libraries.filter { it.kind == "courses" }
}

private data class NavItem(val label: String, val route: String, val match: (String) -> Boolean)

/** Browse's "Join a watch party" on a TV: opens the code dialog, not a page. */
private const val JOIN_PARTY = "join-party"

/** The TV bar (docs/design.md): Search, Home, Shows, Movies, Live TV, New & Hot, My List, Browse. */
private fun tvItems(f: Features): List<NavItem> = buildList {
    add(NavItem("Search", Routes.SEARCH) { it == Routes.SEARCH })
    add(NavItem("Home", Routes.HOME) { it == Routes.HOME })
    val shows = f.video.firstOrNull { it.kind == "shows" }
    val movies = f.video.firstOrNull { it.kind == "movies" }
    shows?.let { l -> add(NavItem("Shows", Routes.library(l.id)) { r -> r == Routes.library(l.id) }) }
    movies?.let { l -> add(NavItem("Movies", Routes.library(l.id)) { r -> r == Routes.library(l.id) }) }
    if (f.liveEnabled) add(NavItem("Live TV", Routes.LIVE) { it == Routes.LIVE })
    add(NavItem("New & Hot", Routes.NEWHOT) { it == Routes.NEWHOT })
    add(NavItem("My List", Routes.WATCHLIST) { it == Routes.WATCHLIST })
    val own = setOfNotNull(Routes.HOME, Routes.SEARCH, Routes.LIVE, Routes.NEWHOT, Routes.WATCHLIST, shows?.let { Routes.library(it.id) }, movies?.let { Routes.library(it.id) })
    // Lit for every page that lives under it: other libraries, Collections, Playlists, YouTube, ...
    add(NavItem("Browse", Routes.MORE) { r -> r !in own && !r.startsWith("title/") && !r.startsWith("player") && !r.startsWith("ytplay") && r != Routes.PROFILES })
}

/** Phone: bottom navigation (Home, Library, Search, Live, Music, More). TV: top navigation. */
@Composable
private fun Shell(
    current: String,
    nav: NavHostController,
    features: Features,
    settings: Settings,
    hub: dev.tachyon.android.audio.AudioHub,
    content: @Composable (header: @Composable () -> Unit) -> Unit,
) {
    val tv = LocalIsTv.current
    fun go(route: String) {
        if (route == current) return
        nav.navigate(route) { popUpTo(Routes.HOME) { saveState = false }; launchSingleTop = true }
    }
    if (tv) {
        val items = tvItems(features)
        Column(Modifier.fillMaxSize()) {
            Row(
                Modifier.padding(horizontal = 48.dp, vertical = 16.dp).fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                Logo()
                Spacer(Modifier.weight(1f))
                // One frosted bar of places; the chosen one is a white pill.
                LazyRow(Modifier.focusGroup().glass(CircleShape, GlassWeight.Thick).padding(4.dp), horizontalArrangement = Arrangement.spacedBy(2.dp), verticalAlignment = Alignment.CenterVertically) {
                    items(items.size) { i ->
                        val it2 = items[i]
                        val sel = it2.match(current)
                        val hl by androidx.compose.animation.animateColorAsState(if (sel) TColors.Text else Color.Transparent, androidx.compose.animation.core.tween(240, easing = TEase), label = "navHl")
                        if (it2.route == Routes.SEARCH) {
                            Box(Modifier.background(if (sel) TColors.Fill else Color.Transparent, CircleShape).tvInsetClickable { go(it2.route) }.padding(horizontal = 12.dp, vertical = 8.dp)) {
                                androidx.compose.material3.Icon(TIcons.Search, contentDescription = "Search", tint = if (sel) TColors.Text else TColors.Ink2, modifier = Modifier.size(18.dp))
                            }
                        } else {
                            Row(Modifier.background(hl, CircleShape).tvInsetClickable(onLight = sel) { go(it2.route) }.padding(horizontal = 16.dp, vertical = 7.dp), verticalAlignment = Alignment.CenterVertically) {
                                Text(it2.label, color = if (sel) TColors.Ground else TColors.Ink2, fontWeight = if (sel) FontWeight.SemiBold else FontWeight.Medium, fontSize = 15.sp, maxLines = 1)
                                if (it2.route == Routes.MORE) androidx.compose.material3.Icon(TIcons.Down, contentDescription = null, tint = if (sel) TColors.Ground else TColors.Ink2, modifier = Modifier.padding(start = 4.dp).size(14.dp))
                            }
                        }
                    }
                }
                Spacer(Modifier.weight(1f))
                androidx.compose.material3.Icon(TIcons.Heart, contentDescription = "Tune your recommendations", tint = TColors.Text, modifier = Modifier.tvClickable(999f, true) { nav.navigate(Routes.TUNE) }.padding(8.dp).size(22.dp))
                Avatar(settings.profile?.name ?: settings.user?.name ?: "?", 34.dp, Modifier.tvClickable(999f, true) { nav.navigate(Routes.PROFILES) }, color = settings.profile?.color?.let { dev.tachyon.android.util.Format.parseColor(it, TColors.Surface2) }, icon = settings.profile?.icon)
            }
            Box(Modifier.weight(1f)) { content { } }
            MiniPlayer(hub) { nav.navigate(Routes.NOWPLAYING) }
        }
    } else {
        val accent = LocalAccent.current
        val mineRoutes = setOf(Routes.MORE, Routes.REQUESTS, Routes.SETTINGS, Routes.WATCHLIST, Routes.COLLECTIONS, Routes.PLAYLISTS, Routes.RECORDINGS, Routes.DOWNLOADS, Routes.YOUTUBE)
        // Home, Live TV, New & Hot, My Stuff, and Search beside them (docs/design.md).
        val bar = buildList {
            add(TabItem("Home", Routes.HOME, TIcons.Home, current == Routes.HOME))
            if (features.liveEnabled) add(TabItem("Live TV", Routes.LIVE, TIcons.Live, current == Routes.LIVE))
            add(TabItem("New & Hot", Routes.NEWHOT, TIcons.Hot, current == Routes.NEWHOT))
            add(TabItem("My Stuff", Routes.MORE, TIcons.Mine, current in mineRoutes || current.startsWith("photos/") || current.startsWith("books/") || current.startsWith("courses/") || current.startsWith("course/") || current.startsWith("library/") || current.startsWith("music/")))
        }
        Box(Modifier.fillMaxSize()) {
            Column(Modifier.fillMaxSize()) {
                Box(Modifier.weight(1f)) {
                    content {
                        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                            Logo()
                            Spacer(Modifier.weight(1f))
                            androidx.compose.material3.Icon(TIcons.Heart, contentDescription = "Tune your recommendations", tint = TColors.Text, modifier = Modifier.tvClickable(999f, false) { nav.navigate(Routes.TUNE) }.padding(8.dp).size(22.dp))
                            Avatar(settings.profile?.name ?: settings.user?.name ?: "?", 40.dp, Modifier.tvClickable(999f, false) { nav.navigate(Routes.PROFILES) }, color = settings.profile?.color?.let { dev.tachyon.android.util.Format.parseColor(it, TColors.Surface2) }, icon = settings.profile?.icon)
                        }
                    }
                }
                MiniPlayer(hub) { nav.navigate(Routes.NOWPLAYING) }
                // Room for the floating bar, except on Home where the billboard runs underneath it.
                Spacer(Modifier.height(if (current == Routes.HOME && !hub.state.hasMedia) 0.dp else 76.dp))
            }
            // Floating frosted tab bar, and Search on its own beside it.
            FloatingTabBar(bar, current == Routes.SEARCH, ::go, Modifier.align(Alignment.BottomCenter).navigationBarsPadding())
        }
    }
}

internal data class TabItem(val label: String, val route: String, val icon: androidx.compose.ui.graphics.vector.ImageVector, val selected: Boolean)

/** The phone's frosted tab bar: icons with labels (they tell a newcomer where things are), and Search beside it. */
@Composable
internal fun FloatingTabBar(bar: List<TabItem>, searchSelected: Boolean, onGo: (String) -> Unit, modifier: Modifier = Modifier) {
    Row(modifier.padding(horizontal = 16.dp, vertical = 16.dp).fillMaxWidth().height(60.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(Modifier.weight(1f).fillMaxHeight().glass(RoundedCornerShape(30.dp), GlassWeight.Thick).padding(horizontal = 6.dp)) {
            bar.forEach { t ->
                val c = if (t.selected) TColors.Text else TColors.Ink3
                Column(
                    Modifier.weight(1f).fillMaxHeight().tvClickable(30f, false) { onGo(t.route) }.semantics { selected = t.selected },
                    horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center,
                ) {
                    androidx.compose.material3.Icon(t.icon, contentDescription = null, tint = c, modifier = Modifier.size(22.dp))
                    Text(t.label, color = c, fontSize = 10.5.sp, fontWeight = if (t.selected) FontWeight.SemiBold else FontWeight.Medium, maxLines = 1, modifier = Modifier.padding(top = 3.dp))
                }
            }
        }
        Box(Modifier.size(60.dp).glass(CircleShape, GlassWeight.Thick).tvClickable(999f, false) { onGo(Routes.SEARCH) }, contentAlignment = Alignment.Center) {
            androidx.compose.material3.Icon(TIcons.Search, contentDescription = "Search", tint = if (searchSelected) TColors.Text else TColors.Ink2, modifier = Modifier.size(22.dp))
        }
    }
}

private data class MoreRow(val label: String, val route: String, val icon: androidx.compose.ui.graphics.vector.ImageVector? = null)

/** Destinations that are not in the bar: the phone's More tab, the TV's Libraries page. */
@Composable
private fun MoreScreen(f: Features, header: @Composable () -> Unit, tv: Boolean, go: (String) -> Unit) {
    val pad = screenPad()
    val rows = buildList<MoreRow> {
        if (tv) {
            add(MoreRow("Join a watch party", JOIN_PARTY))
            // the top bar has the first shows and the first films library; every other one is here
            val pinned = listOfNotNull(f.video.firstOrNull { it.kind == "shows" }, f.video.firstOrNull { it.kind == "movies" })
            f.video.filter { it !in pinned }.forEach { add(MoreRow(it.name, Routes.library(it.id), TIcons.forLibraryKind(it.kind))) }
            f.music.forEach { add(MoreRow(it.name, Routes.music(it.id), TIcons.forLibraryKind(it.kind))) }
            add(MoreRow("Watchlist", Routes.WATCHLIST)); add(MoreRow("Collections", Routes.COLLECTIONS)); add(MoreRow("Playlists", Routes.PLAYLISTS))
            if (f.liveEnabled) add(MoreRow("Recordings", Routes.RECORDINGS))
            f.photos.forEach { add(MoreRow(it.name, Routes.photos(it.id), TIcons.forLibraryKind(it.kind))) }
            f.books.forEach { add(MoreRow(it.name, Routes.books(it.id), TIcons.forLibraryKind(it.kind))) }
            f.courses.forEach { add(MoreRow(it.name, Routes.courses(it.id), TIcons.forLibraryKind(it.kind))) }
            if (f.requestsEnabled) add(MoreRow("Requests", Routes.REQUESTS))
            add(MoreRow("Downloads", Routes.DOWNLOADS))
            add(MoreRow("Settings", Routes.SETTINGS))
            return@buildList
        }
        if (f.youtubeEnabled) add(MoreRow("YouTube", Routes.YOUTUBE, TIcons.Play))
        add(MoreRow("Downloads", Routes.DOWNLOADS)); add(MoreRow("Watchlist", Routes.WATCHLIST)); add(MoreRow("Collections", Routes.COLLECTIONS)); add(MoreRow("Playlists", Routes.PLAYLISTS))
        f.video.drop(1).forEach { add(MoreRow(it.name, Routes.library(it.id), TIcons.forLibraryKind(it.kind))) }
        if (f.liveEnabled) add(MoreRow("Recordings", Routes.RECORDINGS))
        f.music.drop(1).forEach { add(MoreRow(it.name, Routes.music(it.id), TIcons.forLibraryKind(it.kind))) }
        f.photos.forEach { add(MoreRow(it.name, Routes.photos(it.id), TIcons.forLibraryKind(it.kind))) }
        f.books.forEach { add(MoreRow(it.name, Routes.books(it.id), TIcons.forLibraryKind(it.kind))) }
        f.courses.forEach { add(MoreRow(it.name, Routes.courses(it.id), TIcons.forLibraryKind(it.kind))) }
        if (f.requestsEnabled) add(MoreRow("Requests", Routes.REQUESTS))
        add(MoreRow("Settings", Routes.SETTINGS))
    }
    androidx.compose.foundation.lazy.LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        item { header() }
        items(rows.size) { i ->
            val (label, route, icon) = rows[i]
            Row(Modifier.padding(horizontal = pad).fillMaxWidth().tvClickable(12f, false) { go(route) }.glass(RoundedCornerShape(20.dp), GlassWeight.Thin).padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                if (icon != null) androidx.compose.material3.Icon(icon, contentDescription = null, tint = TColors.Ink2, modifier = Modifier.padding(end = 14.dp).size(22.dp))
                Text(label, fontSize = 16.sp, fontWeight = FontWeight.Medium)
            }
        }
    }
}

private fun Modifier.border2(color: Color): Modifier = this.border(2.dp, color, RoundedCornerShape(7.dp))
