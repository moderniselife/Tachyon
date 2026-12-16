package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.Art
import dev.tachyon.android.data.BookCard
import dev.tachyon.android.data.DiscoverPage
import dev.tachyon.android.data.GenreOption
import dev.tachyon.android.data.GenrePicks
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.TasteUpdate
import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.data.loading
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// ---- the onboarding gate: asked once per profile, on whichever device opens first ----

class TasteGateVm(private val app: AppContainer) : ViewModel() {
    var needsOnboarding by mutableStateOf(false)
        private set
    init { viewModelScope.launch { runCatching { app.api.taste() }.onSuccess { needsOnboarding = it.needsOnboarding } } }
    fun handled() { needsOnboarding = false }
}

enum class Feel { Love, Avoid }

class TasteVm(private val app: AppContainer) : ViewModel() {
    enum class Step { Welcome, Plex, Genres, Titles, Done }

    var step by mutableStateOf(Step.Welcome)
    var genres by mutableStateOf<List<GenreOption>>(emptyList())
        private set
    val feel = mutableStateMapOf<String, Feel>()
    val picked = mutableStateListOf<TitleCard>()
    var kind by mutableStateOf("show")
        private set
    var query by mutableStateOf("")
        private set
    var candidates by mutableStateOf<Load<List<TitleCard>>>(Load.Loading)
        private set
    var saving by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
    /** Offer linking Plex after the welcome (this profile hasn't linked it). */
    var offerPlex by mutableStateOf(false)
        private set
    private var job: Job? = null

    val loved get() = feel.values.count { it == Feel.Love }
    val avoided get() = feel.values.count { it == Feel.Avoid }

    fun start(editing: Boolean) {
        if (editing) step = Step.Genres
        viewModelScope.launch { runCatching { app.api.tasteGenres() }.onSuccess { genres = it } }
        if (!editing) viewModelScope.launch { runCatching { app.api.plexWatchStatus() }.onSuccess { offerPlex = !it.linked } }
        viewModelScope.launch {
            runCatching { app.api.taste() }.onSuccess { t ->
                t.genres.love.forEach { feel[it] = Feel.Love }
                t.genres.avoid.forEach { feel[it] = Feel.Avoid }
                t.titles.forEach { c -> if (picked.none { it.id == c.id }) picked.add(c) }
            }
        }
        loadCandidates()
    }

    fun tap(id: String) {
        when (feel[id]) {
            null -> feel[id] = Feel.Love
            Feel.Love -> feel[id] = Feel.Avoid
            Feel.Avoid -> feel.remove(id)
        }
    }

    fun toggle(c: TitleCard) {
        val i = picked.indexOfFirst { it.id == c.id }
        if (i >= 0) picked.removeAt(i) else picked.add(c)
    }

    fun chooseKind(k: String) { kind = k; loadCandidates() }
    fun onQuery(q: String) { query = q; loadCandidates(debounce = true) }

    private fun loadCandidates(debounce: Boolean = false) {
        job?.cancel()
        job = viewModelScope.launch {
            if (debounce) delay(300)
            candidates = loading { app.api.tasteCandidates(kind, query) }
        }
    }

    fun skip(done: () -> Unit) {
        viewModelScope.launch { runCatching { app.api.saveTaste(TasteUpdate(skip = true)) }; done() }
    }

    fun finish() {
        saving = true
        viewModelScope.launch {
            val picks = GenrePicks(feel.filterValues { it == Feel.Love }.keys.toList(), feel.filterValues { it == Feel.Avoid }.keys.toList())
            runCatching { app.api.saveTaste(TasteUpdate(genres = picks, titles = picked.map { it.id }, done = true)) }
                .onSuccess { step = Step.Done }
                .onFailure { error = it.message ?: "Couldn’t save your picks." }
            saving = false
        }
    }
}

@Composable
private fun StepsBar(n: Int) {
    val tv = LocalIsTv.current
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.semantics { contentDescription = "Step $n of 2" }) {
        (1..2).forEach { i ->
            Box(Modifier.width(if (tv) 40.dp else 26.dp).height(4.dp).clip(CircleShape).background(if (i == n) TColors.Text else if (i < n) TColors.Text.copy(alpha = 0.5f) else TColors.Fill))
        }
        Text("Step $n of 2", color = TColors.Dim, fontSize = 13.sp, modifier = Modifier.padding(start = 6.dp))
    }
}

@Composable
private fun BottomBar(title: String, subtitle: String, action: String, enabled: Boolean, onAction: () -> Unit, leading: @Composable () -> Unit = {}) {
    val tv = LocalIsTv.current
    Row(
        Modifier.padding(horizontal = if (tv) 48.dp else 12.dp, vertical = if (tv) 24.dp else 12.dp).widthIn(max = if (tv) 2000.dp else 780.dp).fillMaxWidth()
            .glass(RoundedCornerShape(28.dp), GlassWeight.Thick).padding(start = 18.dp, end = 10.dp, top = 10.dp, bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        leading()
        Column(Modifier.weight(1f)) {
            Text(title, color = TColors.Text, fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
            Text(subtitle, color = TColors.Dim, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        TButton(action, onAction, primary = true, enabled = enabled)
    }
}

@Composable
private fun GenreTile(g: GenreOption, feel: Feel?, onTap: () -> Unit) {
    val tv = LocalIsTv.current
    val label = g.name + when (feel) { Feel.Love -> ", loved"; Feel.Avoid -> ", not for me"; null -> "" }
    Box(
        Modifier.fillMaxWidth().aspectRatio(16f / 10f).semantics { contentDescription = label }.tvClickable(16f, tv, onTap)
            .clip(RoundedCornerShape(16.dp))
            .then(if (feel == Feel.Love) Modifier.background(TColors.Text, RoundedCornerShape(16.dp)).padding(3.dp) else Modifier),
    ) {
        ArtBox(Art(backdrop = g.art), "", ArtKind.Backdrop, Modifier.fillMaxSize().then(if (feel == Feel.Avoid) Modifier.alpha(0.35f) else Modifier), corner = 14.dp, showTitleWhenEmpty = false) {
            Box(Modifier.matchParentSize().background(Brush.verticalGradient(0.3f to Color.Transparent, 1f to TColors.Ground.copy(alpha = 0.88f))))
            Text(
                g.name, color = if (feel == Feel.Avoid) TColors.Muted else TColors.Text, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 18.sp else 17.sp,
                textDecoration = if (feel == Feel.Avoid) TextDecoration.LineThrough else null,
                modifier = Modifier.align(Alignment.BottomStart).padding(12.dp),
            )
            if (feel != null) Box(
                Modifier.align(Alignment.TopEnd).padding(8.dp).size(26.dp).clip(CircleShape).background(if (feel == Feel.Love) TColors.Text else TColors.Ground.copy(alpha = 0.7f)),
                contentAlignment = Alignment.Center,
            ) { Text(if (feel == Feel.Love) "✓" else "✕", color = if (feel == Feel.Love) TColors.Ground else Color(0xFFFF8A7A), fontWeight = FontWeight.Bold, fontSize = 13.sp) }
        }
    }
}

/** The first-run taste onboarding, asked once per profile; also Settings › Your taste. */
@Composable
fun TasteScreen(vm: TasteVm, plex: PlexVm, profileName: String, editing: Boolean, onClose: () -> Unit, onOpenDiscover: () -> Unit) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    LaunchedEffect(Unit) { vm.start(editing) }
    val first = vm.picked.firstOrNull()
    AmbientArt(first?.art ?: vm.genres.firstOrNull { vm.feel[it.id] == Feel.Love }?.let { Art(backdrop = it.art) } ?: vm.genres.firstOrNull()?.let { Art(backdrop = it.art) } ?: Art())
    vm.error?.let { e -> TDialog("Couldn’t save your picks", { vm.error = null }) { Text(e, color = TColors.Muted); TButton("OK", { vm.error = null }, primary = true) } }
    Box(Modifier.fillMaxSize()) {
        when (vm.step) {
            TasteVm.Step.Welcome -> Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = pad, vertical = 32.dp).widthIn(max = 720.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterVertically),
            ) {
                Text("Setting up $profileName’s profile", color = TColors.Muted, fontSize = 15.sp)
                Text("Tell us what you love, $profileName.", fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 56.sp else 40.sp, lineHeight = if (tv) 58.sp else 42.sp, letterSpacing = (-1).sp)
                Text("Pick a few genres, shows and movies. Search turns into a Discover page built around them, on every device this profile signs in to.", color = TColors.Muted2, fontSize = 16.sp, lineHeight = 23.sp)
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.focusGroup()) {
                    TButton("Start", { vm.step = if (vm.offerPlex) TasteVm.Step.Plex else TasteVm.Step.Genres }, primary = true)
                    TButton("Skip for now", { vm.skip(onClose) })
                }
                Text("Change your picks any time in Settings › Your taste. Other profiles on this account get their own.", color = TColors.Dim, fontSize = 13.sp)
            }
            TasteVm.Step.Plex -> Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = pad, vertical = 32.dp).widthIn(max = 720.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterVertically),
            ) {
                Text("Setting up $profileName’s profile", color = TColors.Muted, fontSize = 15.sp)
                val linked = plex.linkedAs
                if (linked == null) {
                    Text("Watched on Plex before?", fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 56.sp else 40.sp, lineHeight = if (tv) 58.sp else 42.sp, letterSpacing = (-1).sp)
                    Text("Link your Plex account and Tachyon brings in what you’ve watched and where you’re up to, from Plex and every Plex server you can still reach. What you finish here gets marked watched on Plex too.", color = TColors.Muted2, fontSize = 16.sp, lineHeight = 23.sp)
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.focusGroup()) {
                        PlexLinkPanel(plex, "Link Plex", primary = true)
                        if (plex.pin == null) TButton("Not now", { vm.step = TasteVm.Step.Genres })
                    }
                    Text("You can link or unlink it any time in Settings › Plex watch history.", color = TColors.Dim, fontSize = 13.sp)
                } else {
                    Text(if (linked.isEmpty()) "Linked." else "Linked as $linked.", fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 56.sp else 40.sp, lineHeight = if (tv) 58.sp else 42.sp, letterSpacing = (-1).sp)
                    Text("Your Plex history is coming in now. It carries on in the background, so keep going.", color = TColors.Muted2, fontSize = 16.sp, lineHeight = 23.sp)
                    TButton("Continue", { vm.step = TasteVm.Step.Genres }, primary = true)
                }
            }
            TasteVm.Step.Genres -> Box(Modifier.fillMaxSize()) {
                LazyVerticalGrid(
                    columns = if (tv) GridCells.Fixed(6) else GridCells.Adaptive(150.dp),
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(start = pad, end = pad, top = 16.dp, bottom = 120.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                TButton("Back", { if (editing) onClose() else vm.step = TasteVm.Step.Welcome })
                                StepsBar(1)
                                Spacer(Modifier.weight(1f))
                                if (!editing) TButton("Skip for now", { vm.skip(onClose) })
                            }
                            Text("What are you in the mood for?", fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 40.sp else 30.sp, lineHeight = if (tv) 42.sp else 32.sp)
                            Text(if (tv) "Select once if you love it. Select again if it’s not for you." else "Tap once if you love it. Tap again if it’s not for you, and we’ll keep it out of the way.", color = TColors.Muted2, fontSize = 15.sp)
                        }
                    }
                    items(vm.genres, key = { it.id }) { g -> GenreTile(g, vm.feel[g.id]) { vm.tap(g.id) } }
                    if (vm.genres.isEmpty()) item(span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.fillMaxWidth().height(120.dp)) { Spinner() } }
                }
                Box(Modifier.align(Alignment.BottomCenter)) {
                    BottomBar(
                        "${vm.loved} loved" + if (vm.avoided > 0) " · ${vm.avoided} not for me" else "",
                        if (vm.loved >= 3) "Nice. Add more or carry on." else "Pick ${3 - vm.loved} more to carry on",
                        "Continue", vm.loved >= 3, { vm.step = TasteVm.Step.Titles },
                    )
                }
            }
            TasteVm.Step.Titles -> Box(Modifier.fillMaxSize()) {
                LazyVerticalGrid(
                    columns = if (tv) GridCells.Fixed(8) else GridCells.Adaptive(100.dp),
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(start = pad, end = pad, top = 16.dp, bottom = 120.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                TButton("Back", { vm.step = TasteVm.Step.Genres })
                                StepsBar(2)
                                Spacer(Modifier.weight(1f))
                                if (!editing) TButton("Skip for now", { vm.skip(onClose) })
                            }
                            Text(if (vm.kind == "movie") "Movies you’ve loved" else "Shows you’ve loved", fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 40.sp else 30.sp)
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.focusGroup()) {
                                Chip("Shows", vm.kind == "show") { vm.chooseKind("show") }
                                Chip("Movies", vm.kind == "movie") { vm.chooseKind("movie") }
                            }
                            TTextField(vm.query, vm::onQuery, if (vm.kind == "movie") "Find a movie you love" else "Find a show you love", Modifier.widthIn(max = 560.dp))
                        }
                    }
                    when (val c = vm.candidates) {
                        is Load.Loading -> item(span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.fillMaxWidth().height(120.dp)) { Spinner() } }
                        is Load.Err -> item(span = { GridItemSpan(maxLineSpan) }) { Text(c.message, color = TColors.Muted) }
                        is Load.Ok -> {
                            items(c.value, key = { it.id }) { card ->
                                val on = vm.picked.any { it.id == card.id }
                                Box(Modifier.fillMaxWidth().aspectRatio(2f / 3f).semantics { contentDescription = card.title + if (on) ", picked" else "" }.tvClickable(14f, tv) { vm.toggle(card) }
                                    .then(if (on) Modifier.background(TColors.Text, RoundedCornerShape(14.dp)).padding(3.dp) else Modifier)) {
                                    ArtBox(card.art, card.title, ArtKind.Poster, Modifier.fillMaxSize().then(if (on) Modifier.alpha(0.85f) else Modifier), corner = 12.dp, titleSize = 13) {
                                        if (on) Box(Modifier.align(Alignment.TopEnd).padding(6.dp).size(24.dp).clip(CircleShape).background(TColors.Text), contentAlignment = Alignment.Center) {
                                            Text("✓", color = TColors.Ground, fontWeight = FontWeight.Bold, fontSize = 12.sp)
                                        }
                                    }
                                }
                            }
                            if (c.value.isEmpty()) item(span = { GridItemSpan(maxLineSpan) }) {
                                Text(if (vm.query.isBlank()) "Nothing to pick from yet." else "Nothing in your library matches “${vm.query}”.", color = TColors.Muted)
                            }
                        }
                    }
                }
                Box(Modifier.align(Alignment.BottomCenter)) {
                    BottomBar(
                        if (vm.picked.size == 1) "1 title picked" else "${vm.picked.size} titles picked",
                        "Shows and movies count together",
                        if (vm.saving) "Saving…" else "Finish", vm.picked.size >= 3 && !vm.saving, vm::finish,
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                            vm.picked.take(5).forEach { ArtBox(it.art, "", ArtKind.Poster, Modifier.width(30.dp).aspectRatio(2f / 3f), corner = 6.dp, showTitleWhenEmpty = false) }
                        }
                    }
                }
            }
            TasteVm.Step.Done -> Column(
                Modifier.fillMaxSize().padding(horizontal = pad, vertical = 32.dp).widthIn(max = 720.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterVertically),
            ) {
                Box(Modifier.size(54.dp).clip(CircleShape).background(TColors.Text), contentAlignment = Alignment.Center) { Text("✓", color = TColors.Ground, fontWeight = FontWeight.Bold, fontSize = 24.sp) }
                Text("You’re set, $profileName.", fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 52.sp else 40.sp, lineHeight = if (tv) 54.sp else 42.sp)
                Text("Discover is built from these now. It keeps learning as you watch: finishing a show counts for more than trying an episode.", color = TColors.Muted2, fontSize = 16.sp, lineHeight = 23.sp)
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.focusGroup()) {
                    TButton("Open Discover", onOpenDiscover, primary = true)
                    TButton("Change picks", { vm.step = TasteVm.Step.Titles })
                }
            }
        }
    }
}

// ---- Discover: Search before anything is typed ----

@Composable
fun DiscoverSection(
    vm: SearchVm, onOpen: (TitleCard) -> Unit, onPlay: (String) -> Unit, onTellTaste: () -> Unit,
    hasMusic: Boolean = false, hasBooks: Boolean = false, onOpenAlbum: (String) -> Unit = {}, onOpenBook: (BookCard) -> Unit = {},
    onOpenTmdb: (String, Long) -> Unit = { _, _ -> },
) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    LaunchedEffect(Unit) { vm.loadDiscover() }
    val page = (vm.discover as? Load.Ok)?.value
    // Films & shows, or the music and book picks (only where the server has those libraries).
    var kind by remember { mutableStateOf("video") }
    val kinds = buildList {
        add("video" to "Films & shows")
        if (hasMusic) add("music" to "Music")
        if (hasBooks) { add("audiobook" to "Audiobooks"); add("ebook" to "E-books") }
    }
    val shown = if (kinds.any { it.first == kind }) kind else "video"
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 96.dp), verticalArrangement = Arrangement.spacedBy(if (tv) 28.dp else 22.dp)) {
        if (kinds.size > 1) LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom)) {
            items(kinds, key = { it.first }) { (k, label) -> Chip(label, shown == k) { kind = k } }
        }
        if (shown == "music") {
            val picks: PicksVm = viewModel(key = "discover-music", factory = VmFactory { PicksVm(vm.app, "", books = false) })
            Box(Modifier.padding(horizontal = pad)) { MusicPicksSection(picks, onOpenAlbum, discover = true) }
            return@Column
        }
        if (shown == "audiobook" || shown == "ebook") {
            val picks: PicksVm = viewModel(key = "discover-$shown", factory = VmFactory { PicksVm(vm.app, "", books = true, kind = shown) })
            Box(Modifier.padding(horizontal = pad)) { BookPicksSection(picks, onOpenBook, discover = true) }
            return@Column
        }
        LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom)) {
            item { Chip("For you", vm.genre == null) { vm.chooseGenre(null) } }
            items(page?.genres.orEmpty(), key = { it.id }) { g -> Chip(g.name, vm.genre == g.id) { vm.chooseGenre(g.id) } }
            item { Chip("Surprise me", false) { vm.surprise() } }
        }
        when (val d = vm.discover) {
            is Load.Loading -> if (page == null) Box(Modifier.fillMaxWidth().height(200.dp)) { Spinner() }
            is Load.Err -> ErrorView(d.message, { vm.loadDiscover() })
            is Load.Ok -> Unit
        }
        page?.let { p -> PickCard(p, vm, onOpen, onPlay, Modifier.padding(horizontal = pad)) }
        if (page != null && !page.personalised) Row(Modifier.padding(horizontal = pad), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("A shuffle of your library for now.", color = TColors.Muted, fontSize = 13.sp)
            SmallPill("Tell us your taste", false, onTellTaste)
        }
        page?.sections()?.forEach { section ->
            if (section is DiscoverPage.Request) key(section.key) {
                val row = section.row
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(Modifier.padding(horizontal = pad), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(row.title, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 22.sp else 19.sp)
                        row.subtitle?.let { Text(it, color = TColors.Dim, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                    }
                    // films and shows the server doesn't have: each opens its details-and-request page
                    LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom)) {
                        items(row.items, key = { "${it.mediaType}-${it.tmdbId}" }) { s ->
                            OutsideCard(s.title, s.year, s.poster, s.requested) { onOpenTmdb(s.mediaType, s.tmdbId) }
                        }
                    }
                }
            }
            val row = (section as? DiscoverPage.Library)?.row ?: return@forEach
            key(row.id) {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(Modifier.padding(horizontal = pad), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(row.title, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 22.sp else 19.sp)
                        row.subtitle?.let { Text(it, color = TColors.Dim, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                    }
                    LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom)) {
                        itemsIndexed(row.items, key = { _, it -> it.id }) { i, c ->
                            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                val open = { vm.recordOpen(c.id); onOpen(c) }
                                if (row.style == "landscape") LandscapeCard(c, open, surface = row.id, slot = i)
                                else PosterCard(c, open, surface = row.id, slot = i)
                                c.reason?.let { Text(it, color = TColors.Muted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.width(if (row.style == "landscape") (if (tv) 180.dp else 208.dp) else (if (tv) 112.dp else 124.dp))) }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PickCard(page: DiscoverPage, vm: SearchVm, onOpen: (TitleCard) -> Unit, onPlay: (String) -> Unit, modifier: Modifier = Modifier) {
    val p = page.pick ?: return
    val tv = LocalIsTv.current
    val card = TitleCard(id = p.id, kind = p.kind, title = p.title, year = p.year, badge = p.badge, art = p.art, meta = p.meta, playable = p.playable)
    Box(modifier.fillMaxWidth().height(if (tv) 300.dp else 240.dp).clip(RoundedCornerShape(24.dp))) {
        ArtBox(p.art, "", ArtKind.Backdrop, Modifier.fillMaxSize(), corner = 24.dp, showTitleWhenEmpty = false) {
            Box(Modifier.matchParentSize().background(Brush.horizontalGradient(0f to TColors.Ground.copy(alpha = 0.9f), 0.6f to TColors.Ground.copy(alpha = 0.3f), 1f to Color.Transparent)))
            Box(Modifier.matchParentSize().background(Brush.verticalGradient(0.5f to Color.Transparent, 1f to TColors.Ground.copy(alpha = 0.6f))))
        }
        Column(Modifier.align(Alignment.BottomStart).padding(if (tv) 28.dp else 16.dp).widthIn(max = 560.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Tonight’s pick", color = TColors.Muted, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            Text(p.title, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 36.sp else 26.sp, lineHeight = if (tv) 38.sp else 28.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(listOf(p.reason, p.meta).filter { it.isNotBlank() }.joinToString(" · "), color = TColors.Muted2, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (tv) p.overview?.let { Text(it, color = TColors.Muted2, fontSize = 14.sp, maxLines = 2, overflow = TextOverflow.Ellipsis) }
            Row(Modifier.focusGroup().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (p.playable) TButton("Play", { onPlay(p.id) }, primary = true)
                TButton("Something else", { vm.nextPick() })
                TButton("More", { vm.recordOpen(p.id); onOpen(card) })
                TButton("Not interested", { vm.notInterested(p.id) })
            }
        }
    }
}
