package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.data.TitleDetail
import dev.tachyon.android.data.TitleLogic
import dev.tachyon.android.data.TmdbLogic
import dev.tachyon.android.data.Version
import dev.tachyon.android.util.Format
import dev.tachyon.android.util.Versions

@Composable
fun TitleScreen(app: dev.tachyon.android.AppContainer, vm: TitleVm, actions: TitleActionsVm, onPlay: (String, String?) -> Unit, onShuffle: (String) -> Unit, onDownloads: () -> Unit, onBack: () -> Unit, onTrailer: (String) -> Unit = {}) {
    LoadView(vm.detail, onRetry = { vm.refresh() }) { d ->
        LaunchedEffect(d) { actions.sync(d) }
        TitleBody(
            vm.watchedOverride?.let { d.copy(watched = it) } ?: d, vm.episodes, vm.selectedSeason?.id, actions.inWatchlist, actions.favorite, vm.notice ?: actions.message,
            onPlay, onShuffle, onBack,
            onToggleWatched = vm::toggleWatched, onSelectSeason = vm::selectSeason,
            onToggleWatchlist = actions::toggleWatchlist, onToggleFavorite = actions::toggleFavorite,
            onAddToPlaylist = { actions.loadPlaylists(); actions.message = null },
            playlistPicker = { dismiss -> PlaylistPicker(actions, onDismiss = dismiss) },
            connectionTest = { id, dismiss -> ConnectionTestDialog(app, id, dismiss) },
            download = { id, dur, pos, bytes, fileId, compact -> DownloadAction(app, id, dur, pos, bytes, fileId, compact, onOpenDownloads = onDownloads) },
            onWrongLanguage = actions::markWrongLanguage,
            problems = actions.problems, onLoadProblems = actions::loadProblems, onReport = actions::report,
            episodeMarks = EpisodeMarks(vm.loved, vm.ratings, vm::toggleLove, vm::rate),
            notInLibrary = { NotInLibrary(d, vm) },
            gapsFor = { n -> vm.missing?.seasons?.firstOrNull { it.number == n && !it.wholeSeasonMissing }?.missing.orEmpty() },
            missingEpisodeRow = { season, ep ->
                val ref = dev.tachyon.android.data.EpisodeRef(season, ep.episode)
                val m = vm.missing
                SeasonRequestRow(
                    "S%02d E%02d · %s".format(season, ep.episode, ep.name ?: "Episode ${ep.episode}"), "Not in your library",
                    requested = (m?.isEpisodeRequested(season, ep.episode) == true) || ref in vm.requestedEpisodes,
                    busy = vm.requestingEpisode == ref, compact = true,
                    leading = {
                        Box(Modifier.width(96.dp).aspectRatio(16f / 9f).clip(androidx.compose.foundation.shape.RoundedCornerShape(8.dp)).background(TColors.Fill1)) {
                            ep.still?.let { coil3.compose.AsyncImage(model = it, contentDescription = null, contentScale = androidx.compose.ui.layout.ContentScale.Crop, modifier = Modifier.matchParentSize().then(Modifier.graphicsLayer { alpha = 0.45f })) }
                        }
                    },
                ) { vm.requestEpisode(season, ep.episode) }
            },
            disliked = actions.disliked, onToggleDislike = actions::toggleDislike,
            onTrailer = { actions.trailer(onTrailer) },
        )
    }
}

/** Seasons the library doesn't have: whole aired ones, and ones not out yet (the next one of a
 *  show still running, too), each with a Request button. */
@Composable
private fun NotInLibrary(d: TitleDetail, vm: TitleVm) {
    val m = vm.missing ?: return
    val have = d.seasons.mapNotNull { it.number }.toSet()
    val absent = m.seasons.filter { it.wholeSeasonMissing && it.number !in have }
    val coming = m.upcomingSeasons.filter { it.number !in have }
    if (absent.isEmpty() && coming.isEmpty()) return
    Column(Modifier.padding(top = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Not in your library", fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
        absent.forEach { s ->
            SeasonRequestRow(s.name ?: "Season ${s.number}", "${s.episodeCount} episode${if (s.episodeCount == 1) "" else "s"} out",
                m.isRequested(s.number) || s.number in vm.requested, vm.requesting == s.number) { vm.requestSeason(s.number) }
        }
        coming.forEach { s ->
            val detail = when {
                !s.airDate.isNullOrEmpty() -> "Starts ${s.airDate}. Request it and it's fetched when it airs."
                s.announced -> "No date yet. Request it and it's fetched when it airs."
                else -> "Not announced yet. Request it and it's fetched when it airs."
            }
            SeasonRequestRow(s.name ?: "Season ${s.number}", detail, m.isRequested(s.number) || s.number in vm.requested, vm.requesting == s.number) { vm.requestSeason(s.number) }
        }
        vm.requestError?.let { Text(it, color = TColors.Ink2, fontSize = 13.sp) }
    }
}

/** One season (or episode) with its Request button, or "Requested". [onOpen] makes the words a button too (a season that opens its episodes). */
@Composable
internal fun SeasonRequestRow(
    title: String, detail: String, requested: Boolean, busy: Boolean,
    modifier: Modifier = Modifier,
    leading: (@Composable () -> Unit)? = null,
    compact: Boolean = false,
    showRequest: Boolean = true,
    onOpen: (() -> Unit)? = null,
    onRequest: () -> Unit,
) {
    Row(modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        leading?.invoke()
        Column(Modifier.weight(1f).then(if (onOpen != null) Modifier.tvClickable(10f, LocalIsTv.current, onOpen) else Modifier)) {
            Text(title, fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
            if (detail.isNotBlank()) Text(detail, color = TColors.Ink2, fontSize = 13.sp)
        }
        // On a TV the button stays one focusable thing through Request, Requesting and Requested (one call site,
        // never swapped for text), so the D-pad's focus stays on it and the person can keep going down the list.
        val tv = LocalIsTv.current
        if (requested && !tv) Text("Requested", color = TColors.Ink2, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
        else if (showRequest || requested) {
            val label = if (requested) "Requested" else if (busy) "Requesting…" else "Request"
            val click = if (requested || busy) ({}) else onRequest
            if (compact) SmallPill(label, false, click) else TButton(label, click, enabled = !requested)
        }
    }
}

/** The profile's hearts and stars on episodes, and how to change them. */
class EpisodeMarks(
    val loved: List<String> = emptyList(),
    val ratings: Map<String, Int> = emptyMap(),
    val onLove: (String) -> Unit = {},
    val onRate: (String, Int?) -> Unit = { _, _ -> },
)

@Composable
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
internal fun TitleBody(
    d: TitleDetail,
    episodes: Load<List<TitleCard>>,
    selectedSeasonId: String?,
    inWatchlist: Boolean?,
    favorite: Boolean?,
    message: String?,
    onPlay: (String, String?) -> Unit,
    onShuffle: (String) -> Unit,
    onBack: () -> Unit,
    onToggleWatched: (String, Boolean) -> Unit,
    onSelectSeason: (TitleCard) -> Unit,
    onToggleWatchlist: () -> Unit,
    onToggleFavorite: () -> Unit,
    onAddToPlaylist: () -> Unit,
    playlistPicker: @Composable (onDismiss: () -> Unit) -> Unit,
    connectionTest: @Composable (titleId: String, onDismiss: () -> Unit) -> Unit = { _, _ -> },
    download: @Composable (id: String, durationMs: Long?, positionMs: Long?, originalBytes: Long?, fileId: String?, compact: Boolean) -> Unit,
    onWrongLanguage: (targetId: String, label: String) -> Unit = { _, _ -> },
    problems: List<dev.tachyon.android.data.IssueProblem> = emptyList(),
    onLoadProblems: () -> Unit = {},
    onReport: (targetId: String, problem: dev.tachyon.android.data.IssueProblem, note: String?) -> Unit = { _, _, _ -> },
    onTrailer: (() -> Unit)? = null,
    episodeMarks: EpisodeMarks = EpisodeMarks(),
    notInLibrary: (@Composable () -> Unit)? = null,
    /** The selected season's aired episodes the library doesn't have, and the row drawn for one. */
    gapsFor: (seasonNumber: Int?) -> List<dev.tachyon.android.data.MissingEpisode> = { emptyList() },
    missingEpisodeRow: @Composable (season: Int, ep: dev.tachyon.android.data.MissingEpisode) -> Unit = { _, _ -> },
    disliked: Boolean? = null,
    onToggleDislike: () -> Unit = {},
) {
    var picker by remember { mutableStateOf(false) }
    var rating by remember { mutableStateOf<TitleCard?>(null) }
    rating?.let { ep ->
        val current = dev.tachyon.android.data.Stars.of(episodeMarks.ratings[ep.id])
        TDialog("Rate ${ep.code ?: ep.title}", { rating = null }) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                (5 downTo 1).forEach { n ->
                    TButton("★".repeat(n) + "☆".repeat(5 - n), { episodeMarks.onRate(ep.id, n); rating = null }, selected = current == n)
                }
                if (current > 0) TButton("Clear rating", { episodeMarks.onRate(ep.id, null); rating = null })
                TButton("Cancel", { rating = null })
            }
        }
    }
    var versionPicker by remember { mutableStateOf(false) }
    var more by remember { mutableStateOf(false) }
    var testingConnection by remember { mutableStateOf(false) }
    var reporting by remember { mutableStateOf(false) }
    var reportFor by remember { mutableStateOf("") }
    var picked by remember(d.id) { mutableStateOf<String?>(null) }
    val multi = d.versions.size > 1
    val chosen = if (multi) Versions.resolve(d.versions, picked) else null
    // Only a version that is not the server's default needs to be sent.
    val pickedFile = chosen?.fileId?.takeIf { it != Versions.default(d.versions)?.fileId }
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val focus = remember { FocusRequester() }
    LaunchedEffect(d.id) { if (tv) runCatching { focus.requestFocus() } }
    val playTarget = d.next?.id ?: d.id.takeIf { d.kind == "movie" || d.kind == "episode" }
    val isMovie = d.kind == "movie" || d.kind == "episode"
    val watched = d.watched || (d.progress ?: 0.0) >= 0.9

    val screenH = androidx.compose.ui.platform.LocalConfiguration.current.screenHeightDp.dp
    val inset = LocalTopInset.current
    val sheetTop = if (tv) 96.dp else screenH * 0.55f
    val sheetShape = RoundedCornerShape(topStart = 32.dp, topEnd = 32.dp)
    AmbientArt(d.art)
    Box(Modifier.fillMaxSize()) {
        // Backdrop full-bleed at the top, under the status bar.
        if (tv) {
            // On a TV the artwork fills the screen, lightly blurred all over, with no dark sheet.
            ArtBox(d.art, d.title, ArtKind.Backdrop, Modifier.fillMaxSize().blur(14.dp), corner = 0.dp, showTitleWhenEmpty = false) {}
            // Auto contrast: as dark as this art needs for white text (episodes run the full width) to stay
            // readable: a light touch on dark art, heavy on bright or white art.
            val scrim = rememberArtScrim(d.art)
            Box(Modifier.fillMaxSize().background(TColors.Ground.copy(alpha = scrim)))
        } else {
            ArtBox(d.art, d.title, ArtKind.Backdrop, Modifier.fillMaxWidth().offset(y = -inset).height(sheetTop + 48.dp + inset), corner = 0.dp, showTitleWhenEmpty = false) {
                Box(Modifier.matchParentSize().background(Brush.verticalGradient(0.55f to Color.Transparent, 1f to TColors.Ground.copy(alpha = 0.7f))))
            }
        }
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            Spacer(Modifier.height(sheetTop))
            Box(Modifier.fillMaxWidth()) {
                Column(
                    Modifier.fillMaxWidth().heightIn(min = screenH - sheetTop).then(if (tv) Modifier else Modifier.glass(sheetShape, GlassWeight.Thick)).padding(horizontal = pad).padding(top = 24.dp, bottom = 120.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    val posterW = if (tv) 120.dp else 104.dp
                    val hasPoster = d.art.poster != null
                    Row(Modifier.fillMaxWidth().heightIn(min = if (hasPoster) 112.dp else 0.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        if (hasPoster) Spacer(Modifier.width(posterW))
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            BadgePill(d.badge)
                            Text(d.title, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 44.sp else 30.sp, lineHeight = if (tv) 46.sp else 32.sp, letterSpacing = (-0.9).sp)
                            val meta = listOfNotNull(
                                d.year?.toString(), TmdbLogic.certification(d.certifications), Format.runtime(d.runtimeMs),
                                d.seasonCount?.let { "$it season${if (it == 1) "" else "s"}" },
                                d.episodeCount?.let { "$it episodes" },
                                d.genres.take(3).joinToString(", ").takeIf { it.isNotBlank() },
                            ).joinToString(" · ")
                            if (meta.isNotBlank()) Text(meta, color = TColors.Ink2, fontSize = 14.sp)
                            d.ratings?.line?.takeIf { it.isNotBlank() }?.let { Text("★ $it", color = TColors.Muted2, fontSize = 13.sp, fontWeight = FontWeight.SemiBold) }
                        }
                    }
                if (d.tags.isNotEmpty()) LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        items(d.tags) { t -> Text(t, color = TColors.Muted2, fontSize = 12.sp, modifier = Modifier.clip(RoundedCornerShape(6.dp)).background(TColors.Fill).padding(horizontal = 8.dp, vertical = 4.dp)) }
                    }
                    d.facts.tagline?.takeIf { it.isNotBlank() }?.let { Text(it, color = TColors.Ink2, fontSize = 15.sp, fontStyle = androidx.compose.ui.text.font.FontStyle.Italic) }
                    RichDescription(d.overviewRich, d.overview, Modifier.widthIn(max = 640.dp), maxBlocks = if (tv) 3 else Int.MAX_VALUE, maxLinesPerBlock = if (tv) 4 else 8)
                    if (d.readyCount != null && d.episodeCount != null && d.readyCount > 0) {
                        Text("${d.readyCount} ready to start instantly", color = LocalAccent.current, fontSize = 12.sp)
                    }
                    if (picker) playlistPicker { picker = false }
                    if (versionPicker) VersionPicker(d.versions, chosen?.fileId, onPick = { picked = it }, onDismiss = { versionPicker = false })
                    message?.let { Text(it, color = LocalAccent.current, fontSize = 13.sp) }
                    FlowRow(Modifier.focusGroup().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (playTarget != null && d.playable) {
                            TButton(TitleLogic.heroLabel(d.next, "Play"), { onPlay(playTarget, pickedFile) }, Modifier.focusRequester(focus), primary = true)
                        }
                        // Play and Mark watched; Watchlist, Favourite and Download as icons; the rest under More.
                        // Done at once, with a tick and a line above ("Marked as watched"); pressing again undoes it.
                        val tick: (@Composable () -> Unit)? = if (watched) ({ TIconGlyph(TIcon.Check, LocalAccent.current, 18.dp) }) else null
                        if (isMovie) TButton(if (watched) "Watched" else "Mark watched", { onToggleWatched(d.id, !watched) }, selected = watched, leading = tick)
                        else TButton(if (watched) "All watched" else "Mark all watched", { onToggleWatched(d.id, !watched) }, selected = watched, leading = tick)
                        if (onTrailer != null && (d.kind == "movie" || d.kind == "show")) TButton("Watch trailer", { onTrailer() })
                        val onList = inWatchlist == true
                        TIconButton(if (onList) TIcon.Check else TIcon.Plus, if (onList) "Remove from watchlist" else "Add to watchlist", { onToggleWatchlist() }, selected = onList)
                        TIconButton(if (favorite == true) TIcon.HeartFilled else TIcon.Heart, if (favorite == true) "Loved. Remove the heart" else "Love this", { onToggleFavorite() }, selected = favorite == true)
                        if (isMovie || d.kind == "show") {
                            TIconButton(if (disliked == true) TIcon.ThumbDownFilled else TIcon.ThumbDown, if (disliked == true) "Not for you. Tachyon won't suggest it. Undo" else "Not for me", { onToggleDislike() }, selected = disliked == true)
                        }
                        if (isMovie && d.playable) {
                            download(d.id, d.runtimeMs, null, (chosen ?: Versions.default(d.versions))?.size, pickedFile, false)
                        } else if (d.kind == "show" && d.next != null) {
                            download(d.next.id, d.next.durationMs, d.next.positionMs, null, null, false)
                        }
                        TIconButton(TIcon.More, "More", { more = true })
                    }
                    if (more) {
                        val targets = buildList {
                            when (d.kind) {
                                "movie" -> add(d.id to "this film")
                                "episode" -> add(d.id to "this episode")
                                else -> {
                                    val s = d.seasons.firstOrNull { it.id == selectedSeasonId }
                                    if (s != null) add(s.id to (s.number?.let { "season $it" } ?: "this season"))
                                    add(d.id to "the whole show")
                                }
                            }
                        }
                        TDialog("More", { more = false }) {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                if (chosen != null) TButton("Version: ${chosen.label}", { more = false; versionPicker = true })
                                if (d.kind == "show") TButton("Shuffle", { more = false; onShuffle(d.id) })
                                TButton("Add to playlist", { more = false; onAddToPlaylist(); picker = true })
                                if (playTarget != null && (d.playable || d.next != null)) TButton("Test playback connection", { more = false; testingConnection = true })
                                if (d.playable || d.next != null) {
                                    Text("Wrong language", color = TColors.Muted, fontSize = 12.sp, modifier = Modifier.padding(top = 6.dp, start = 4.dp))
                                    targets.forEach { (tid, label) ->
                                        TButton(label.replaceFirstChar { it.uppercase() }, { more = false; onWrongLanguage(tid, label) })
                                    }
                                }
                                TButton("Report a problem", { more = false; onLoadProblems(); reportFor = if (targets.size == 1) targets[0].first else ""; reporting = true })
                                TButton("Close", { more = false })
                            }
                        }
                    }
                    if (testingConnection && playTarget != null) connectionTest(playTarget) { testingConnection = false }
                    if (reporting) {
                        val targetsR = buildList {
                            when (d.kind) {
                                "movie" -> add(d.id to "this film")
                                "episode" -> add(d.id to "this episode")
                                else -> {
                                    val s = d.seasons.firstOrNull { it.id == selectedSeasonId }
                                    if (s != null) add(s.id to (s.number?.let { "season $it" } ?: "this season"))
                                    add(d.id to "the whole show")
                                }
                            }
                        }
                        ReportDialog(
                            targetsR, reportFor, problems, onPickTarget = { reportFor = it },
                            onSend = { tid, p, note -> reporting = false; onReport(tid, p, note) }, onDismiss = { reporting = false },
                        )
                    }

                    if (d.seasons.isNotEmpty()) LazyRow(Modifier.holdSides().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(horizontal = FocusRoom, vertical = FocusRoom)) {
                        items(d.seasons, key = { it.id }) { s -> Chip(s.title, selectedSeasonId == s.id) { onSelectSeason(s) } }
                    }
                    when (val eps = episodes) {
                        is Load.Loading -> if (d.seasons.isNotEmpty() || d.kind == "season") Box(Modifier.fillMaxWidth().height(120.dp)) { Spinner() }
                        is Load.Err -> Text(eps.message, color = TColors.Ink2)
                        is Load.Ok -> {
                            // the library's episodes, with the aired ones it doesn't have in their places
                            val seasonNumber = d.seasons.firstOrNull { it.id == selectedSeasonId }?.number
                            val gaps = gapsFor(seasonNumber)
                            TitleLogic.slots(eps.value, gaps).forEach { (ep, gap) ->
                                if (ep != null) key(ep.id) {
                                    EpisodeRow(
                                        ep, onPlay = { onPlay(ep.id, null) }, onToggle = { onToggleWatched(ep.id, !ep.watched) }, onDownload = { download(ep.id, ep.durationMs, ep.positionMs, null, null, true) },
                                        loved = ep.id in episodeMarks.loved, stars = dev.tachyon.android.data.Stars.of(episodeMarks.ratings[ep.id]),
                                        onLove = { episodeMarks.onLove(ep.id) }, onRate = { rating = ep },
                                    )
                                } else if (gap != null && seasonNumber != null) key("missing-${gap.episode}") { missingEpisodeRow(seasonNumber, gap) }
                            }
                        }
                    }
                    notInLibrary?.invoke()
                    AboutSection(dev.tachyon.android.data.TmdbLogic.factRows(d.facts), d.facts.imdbId)
                }
                if (d.art.poster != null) {
                    ArtBox(d.art, d.title, ArtKind.Poster, Modifier.padding(start = pad).offset(y = (-56).dp).width(if (tv) 120.dp else 104.dp).aspectRatio(2f / 3f), corner = 14.dp, showTitleWhenEmpty = false)
                }
            }
        }
        if (!tv) {
            TButton("Back", onBack, Modifier.padding(12.dp).align(Alignment.TopStart))
            // Share sits opposite the back button, not in the row of buttons (TVs have no share sheet).
            val context = androidx.compose.ui.platform.LocalContext.current
            val server = LocalMedia.current.base
            TIconButton(TIcon.Share, "Share ${d.title}", { dev.tachyon.android.data.ShareLink.share(context, server, "title", d.id, d.title) }, Modifier.padding(12.dp).align(Alignment.TopEnd))
        }
    }
}

@Composable
fun EpisodeRow(
    ep: TitleCard, onPlay: () -> Unit, onToggle: () -> Unit, modifier: Modifier = Modifier, onDownload: (@Composable () -> Unit)? = null,
    loved: Boolean = false, stars: Int = 0, onLove: (() -> Unit)? = null, onRate: (() -> Unit)? = null,
) {
    val tv = LocalIsTv.current
    // One glass card: the still, the words, and the episode's own actions under them. On a TV it is
    // more compact (one line of story, no credits),
    // and it barely grows when focused, so a full-width row never spills off the screen.
    val pills: @Composable () -> Unit = {
        Row(Modifier.padding(top = if (tv) 0.dp else 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (onDownload != null) onDownload()
            SmallPill(if (ep.watched) "✓ Watched" else "Mark watched", ep.watched, onToggle)
            if (onLove != null) SmallPill(if (loved) "♥ Loved" else "♡ Love", loved, onLove)
            if (onRate != null) SmallPill(if (stars > 0) "★".repeat(stars) else "☆ Rate", stars > 0, onRate)
        }
    }
    val still: @Composable () -> Unit = {
        ArtBox(ep.art, ep.code ?: ep.title, ArtKind.Thumb, Modifier.width(if (tv) 112.dp else 124.dp).aspectRatio(16f / 9f), corner = 10.dp, titleSize = 14) {
            ep.progress?.takeIf { it > 0 && !ep.watched }?.let { ProgressBar(it.toFloat(), Modifier.align(Alignment.BottomCenter), 3.dp) }
        }
    }
    val words: @Composable (Modifier) -> Unit = { m ->
        Column(m, verticalArrangement = Arrangement.spacedBy(if (tv) 2.dp else 3.dp)) {
            Text(listOfNotNull(ep.code, ep.title).joinToString("  "), fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 13.sp else 15.sp, lineHeight = if (tv) 17.sp else 19.sp, maxLines = if (tv) 1 else 2, overflow = TextOverflow.Ellipsis)
            val sub = listOfNotNull(Format.runtime(ep.durationMs), ep.rating?.let { "★ %.1f".format(it) }, if (ep.ready) "Ready" else null, if (ep.watched) null else Format.left(ep.durationMs, ep.positionMs)).joinToString(" · ")
            if (sub.isNotBlank()) Text(sub, color = TColors.Muted, fontSize = if (tv) 11.sp else 12.sp, lineHeight = 16.sp)
            ep.overview?.let { Text(it, color = TColors.Muted2, fontSize = if (tv) 11.sp else 12.sp, lineHeight = if (tv) 15.sp else 17.sp, maxLines = if (tv) 1 else 2, overflow = TextOverflow.Ellipsis) }
            if (!tv) ep.credits?.line?.takeIf { it.isNotBlank() }?.let { Text(it, color = TColors.Dim, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            if (!tv) pills()
        }
    }
    if (tv) {
        // On a TV the story is one focus target (Enter plays) and the actions are their own, so the D-pad
        // reaches Download, Mark watched, Love and Rate; one focusable row around them would swallow
        // every key. The actions sit beside the story, not under it: Up and Down then go from episode to
        // episode, and Right and Left move between the story and its buttons.
        Row(modifier.fillMaxWidth().glass(RoundedCornerShape(16.dp), GlassWeight.Thin).padding(6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.weight(1f).tvClickable(12f, true, grow = 1.015f, onClick = onPlay).padding(2.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                still()
                words(Modifier.weight(1f))
            }
            Row(Modifier.focusGroup().padding(end = 4.dp)) { pills() }
        }
    } else {
        Row(
            modifier.fillMaxWidth().tvClickable(16f, false, grow = null, onClick = onPlay).glass(RoundedCornerShape(16.dp), GlassWeight.Thin).padding(8.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            still()
            words(Modifier.weight(1f))
        }
    }
}

@Composable
private fun PlaylistPicker(actions: TitleActionsVm, onDismiss: () -> Unit) {
    var name by remember { mutableStateOf("") }
    TDialog("Add to playlist", onDismiss) {
        androidx.compose.foundation.lazy.LazyColumn(Modifier.heightIn(max = 220.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            items(actions.playlists, key = { it.id }) { p ->
                Text(p.name + "  ·  ${p.count}", fontSize = 14.sp, modifier = Modifier.fillMaxWidth().tvClickable(10f, LocalIsTv.current) { actions.addToPlaylist(p.id); onDismiss() }
                    .clip(RoundedCornerShape(10.dp)).background(TColors.Fill).padding(12.dp))
            }
        }
        TTextField(name, { name = it }, "New playlist")
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton("Create", { actions.createPlaylist(name); onDismiss() }, primary = true, enabled = name.isNotBlank())
            TButton("Cancel", onDismiss)
        }
    }
}

/** Versions of a movie or episode, grouped by edition. */
@Composable
private fun VersionPicker(versions: List<Version>, selected: String?, onPick: (String) -> Unit, onDismiss: () -> Unit) {
    val tv = LocalIsTv.current
    val groups = Versions.groupByEdition(versions)
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    TDialog("Version", onDismiss) {
        LazyColumn(Modifier.heightIn(max = 320.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            groups.forEach { g ->
                if (groups.size > 1) item(key = "g-${g.edition}") { Text(g.name, color = TColors.Muted, fontSize = 12.sp, modifier = Modifier.padding(top = 6.dp, start = 4.dp)) }
                items(g.versions, key = { it.fileId }) { v ->
                    val on = v.fileId == selected
                    Text(
                        Versions.text(v) + if (v.preferred) "  ·  default" else "",
                        fontSize = 14.sp,
                        modifier = Modifier.fillMaxWidth().then(if (on) Modifier.focusRequester(first) else Modifier)
                            .tvClickable(10f, tv) { onPick(v.fileId); onDismiss() }
                            .clip(RoundedCornerShape(10.dp)).background(if (on) LocalAccent.current.copy(alpha = 0.2f) else TColors.Fill).padding(12.dp),
                    )
                }
            }
        }
        TButton("Cancel", onDismiss)
    }
}


/** "Report a problem": what it's about (when there's a choice), then what's wrong; "Something
 *  else" asks for a few words. */
@Composable
private fun ReportDialog(
    targets: List<Pair<String, String>>,
    chosen: String,
    problems: List<dev.tachyon.android.data.IssueProblem>,
    onPickTarget: (String) -> Unit,
    onSend: (String, dev.tachyon.android.data.IssueProblem, String?) -> Unit,
    onDismiss: () -> Unit,
) {
    var other by remember { mutableStateOf<dev.tachyon.android.data.IssueProblem?>(null) }
    var note by remember { mutableStateOf("") }
    TDialog("Report a problem", onDismiss) {
        Column(Modifier.heightIn(max = 520.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (chosen.isEmpty()) {
                Text("What is it about?", color = TColors.Muted, fontSize = 12.sp, modifier = Modifier.padding(start = 4.dp))
                targets.forEach { (tid, label) -> TButton(label.replaceFirstChar { it.uppercase() }, { onPickTarget(tid) }) }
            } else if (other != null) {
                TTextField(note, { note = it }, "Describe the problem")
                TButton("Send report", { if (note.isNotBlank()) onSend(chosen, other!!, note) }, primary = true)
            } else if (problems.isEmpty()) {
                Spinner()
            } else {
                problems.groupBy { it.heading }.forEach { (heading, items) ->
                    Text(heading, color = TColors.Muted, fontSize = 12.sp, modifier = Modifier.padding(top = 6.dp, start = 4.dp))
                    items.forEach { p -> TButton(p.label, { if (p.key == "other") other = p else onSend(chosen, p, null) }) }
                }
            }
            TButton("Cancel", onDismiss)
        }
    }
}
