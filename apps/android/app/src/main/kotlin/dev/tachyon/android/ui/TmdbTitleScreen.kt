package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import dev.tachyon.android.data.ChartRequestState
import dev.tachyon.android.data.TmdbLogic
import dev.tachyon.android.data.TmdbMore
import dev.tachyon.android.data.TmdbPerson
import dev.tachyon.android.data.TmdbSeason
import dev.tachyon.android.data.TmdbTitle
import dev.tachyon.android.util.Format

/**
 * The full page for a title the library doesn't have (a chart entry, a search match, something on
 * My List waiting to arrive): the same look as a title we do have, with Request, Trailer and My List,
 * and for a show every season with its episodes, each one requestable.
 */
@Composable
fun TmdbTitleScreen(
    vm: TmdbTitleVm,
    onBack: () -> Unit,
    onTrailer: (String) -> Unit,
    /** The library has it after all: open its own page. */
    onOpenTitle: (String) -> Unit,
    onOpenTmdb: (String, Long) -> Unit,
) {
    LoadView(vm.detail, onRetry = { vm.refresh() }) { t ->
        val inLibrary = t.titleId
        LaunchedEffect(inLibrary) { if (inLibrary != null) onOpenTitle(inLibrary) }
        if (inLibrary != null) Spinner() else TmdbBody(vm, t, onBack, onTrailer, onOpenTitle, onOpenTmdb)
    }
}

/** A picture from TMDB (an absolute address, so no library token goes with it), on a dark card. */
@Composable
private fun RemoteImage(url: String?, description: String?, modifier: Modifier = Modifier, shape: Shape = RoundedCornerShape(8.dp)) {
    Box(modifier.clip(shape).background(TColors.Fill1)) {
        if (url != null) AsyncImage(model = url, contentDescription = description, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize())
    }
}

@Composable
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
private fun TmdbBody(
    vm: TmdbTitleVm,
    t: TmdbTitle,
    onBack: () -> Unit,
    onTrailer: (String) -> Unit,
    onOpenTitle: (String) -> Unit,
    onOpenTmdb: (String, Long) -> Unit,
) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val st = vm.state
    val canAsk = vm.canRequest || st.requested != ChartRequestState.Requested.NONE
    val focus = remember { FocusRequester() }
    LaunchedEffect(t.tmdbId, canAsk) { if (tv) runCatching { focus.requestFocus() } }
    var open by remember(t.tmdbId) { mutableStateOf(setOf<Int>()) }

    val screenH = androidx.compose.ui.platform.LocalConfiguration.current.screenHeightDp.dp
    val inset = LocalTopInset.current
    val sheetTop = if (tv) 96.dp else screenH * 0.55f
    val sheetShape = RoundedCornerShape(topStart = 32.dp, topEnd = 32.dp)
    Box(Modifier.fillMaxSize()) {
        if (tv) {
            // On a TV the artwork fills the screen, lightly blurred, under a scrim that keeps white text readable.
            RemoteImage(t.backdrop ?: t.poster, null, Modifier.fillMaxSize().blur(14.dp), RectangleShape)
            Box(Modifier.fillMaxSize().background(TColors.Ground.copy(alpha = 0.8f)))
        } else {
            RemoteImage(t.backdrop ?: t.poster, t.title, Modifier.fillMaxWidth().offset(y = -inset).height(sheetTop + 48.dp + inset), RectangleShape)
            Box(Modifier.fillMaxWidth().offset(y = -inset).height(sheetTop + 48.dp + inset).background(Brush.verticalGradient(0.55f to Color.Transparent, 1f to TColors.Ground.copy(alpha = 0.7f))))
        }
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            Spacer(Modifier.height(sheetTop))
            Box(Modifier.fillMaxWidth()) {
                Column(
                    Modifier.fillMaxWidth().heightIn(min = screenH - sheetTop).then(if (tv) Modifier else Modifier.glass(sheetShape, GlassWeight.Thick)).padding(horizontal = pad).padding(top = 24.dp, bottom = 120.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    val posterW = if (tv) 120.dp else 104.dp
                    val hasPoster = t.poster != null
                    Row(Modifier.fillMaxWidth().heightIn(min = if (hasPoster) 112.dp else 0.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        if (hasPoster) Spacer(Modifier.width(posterW))
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(t.title, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 44.sp else 30.sp, lineHeight = if (tv) 46.sp else 32.sp, letterSpacing = (-0.9).sp)
                            val meta = listOfNotNull(
                                t.year?.toString(), TmdbLogic.certification(t.certifications), Format.runtime(t.runtimeMs),
                                t.seasonCount?.takeIf { t.isShow && it > 0 }?.let { "$it season${if (it == 1) "" else "s"}" },
                                t.genres.take(3).joinToString(", ").takeIf { it.isNotBlank() },
                            ).joinToString(" · ")
                            if (meta.isNotBlank()) Text(meta, color = TColors.Ink2, fontSize = 14.sp)
                            (t.rating ?: t.ratings?.tmdb)?.let { Text("★ %.1f TMDB".format(it), color = TColors.Muted2, fontSize = 13.sp, fontWeight = FontWeight.SemiBold) }
                        }
                    }
                    StatusDot(if ((st.requested != ChartRequestState.Requested.NONE || st.onList) && vm.requestStatus != "pending") TColors.Ready else TColors.Wait, st.status)
                    FlowRow(Modifier.focusGroup().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (canAsk) TButton(
                            if (vm.busy == "all") "One moment…" else st.primary, { vm.requestAll() },
                            Modifier.focusRequester(focus), primary = true, enabled = !st.primaryDone && vm.busy == null,
                        )
                        TButton("Trailer", { vm.trailer(onTrailer) }, if (canAsk) Modifier else Modifier.focusRequester(focus), primary = !canAsk)
                        TButton(if (st.onList) "✓ My List" else "+ My List", { vm.setList(!st.onList) }, enabled = vm.busy == null)
                    }
                    vm.message?.let { Text(it, color = TColors.Wait, fontSize = 13.sp) }
                    if (vm.status != null && vm.status?.enabled != true) {
                        Text("Requests aren't set up on this server: ask the admin to add it.", color = TColors.Ink2, fontSize = 12.5.sp)
                    } else if (st.requested == ChartRequestState.Requested.NONE && !st.onList) {
                        Text("My List: you'll get a notification when it arrives.", color = TColors.Ink2, fontSize = 12.5.sp)
                    }
                    t.facts.tagline?.takeIf { it.isNotBlank() }?.let { Text(it, color = TColors.Ink2, fontSize = 15.sp, fontStyle = FontStyle.Italic) }
                    t.overview?.let { Text(it, color = TColors.Muted2, fontSize = 15.sp, lineHeight = 22.sp, maxLines = if (tv) 6 else Int.MAX_VALUE, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 640.dp)) }

                    if (t.isShow && t.seasons.isNotEmpty()) {
                        Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Text("Seasons", fontWeight = FontWeight.SemiBold, fontSize = 18.sp, modifier = Modifier.weight(1f))
                            if (vm.wholeRequested) Text("Requested", color = TColors.Ink2, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                            else if (vm.canRequest) TButton(if (vm.busy == "all") "Requesting…" else "Request all", { vm.requestAll() }, enabled = vm.busy == null)
                        }
                        t.seasons.forEach { s ->
                            key(s.number) {
                                SeasonBlock(vm, s, s.number in open) { open = if (s.number in open) open - s.number else open + s.number }
                            }
                        }
                    }
                    if (t.cast.isNotEmpty()) PeopleRow("Cast", t.cast)
                    if (t.crew.isNotEmpty()) PeopleRow("Crew", t.crew)
                    val rows = buildList<Pair<String, String>> {
                        t.originalTitle?.takeIf { it.isNotBlank() }?.let { add("Original title" to it) }
                        t.firstAired?.takeIf { it.isNotBlank() }?.let { add((if (t.isShow) "First aired" else "Released") to it) }
                        if (t.isShow) t.lastAired?.takeIf { it.isNotBlank() }?.let { add("Last aired" to it) }
                        t.episodeCount?.takeIf { t.isShow && it > 0 }?.let { add("Episodes" to it.toString()) }
                        addAll(TmdbLogic.factRows(t.facts))
                        if (t.keywords.isNotEmpty()) add("Keywords" to t.keywords.take(8).joinToString(", "))
                    }
                    AboutSection(rows, t.facts.imdbId)
                    if (t.moreLikeThis.isNotEmpty()) MoreLikeThis(t.moreLikeThis, onOpenTitle, onOpenTmdb)
                }
                if (t.poster != null) {
                    RemoteImage(t.poster, t.title, Modifier.padding(start = pad).offset(y = (-56).dp).width(if (tv) 120.dp else 104.dp).aspectRatio(2f / 3f), RoundedCornerShape(14.dp))
                }
            }
        }
        if (!tv) TButton("Back", onBack, Modifier.padding(12.dp).align(Alignment.TopStart))
    }
}

/** A season: tap it to see its episodes; Request asks for the whole season. */
@Composable
private fun SeasonBlock(vm: TmdbTitleVm, s: TmdbSeason, expanded: Boolean, onToggle: () -> Unit) {
    val name = TmdbLogic.seasonName(s)
    val report = vm.report?.seasons?.firstOrNull { it.number == s.number }
    val detail = listOfNotNull(
        TmdbLogic.episodes(s.episodeCount).takeIf { s.episodeCount > 0 },
        s.airDate?.takeIf { it.isNotBlank() },
    ).joinToString(" · ")
    Column(Modifier.fillMaxWidth().glass(RoundedCornerShape(16.dp), GlassWeight.Thin).padding(8.dp)) {
        SeasonRequestRow(
            name, detail, vm.seasonRequested(s.number), vm.busy == "S${s.number}",
            modifier = Modifier.semantics { contentDescription = "$name, ${if (expanded) "showing" else "hiding"} its episodes" },
            leading = {
                Icon(if (expanded) TIcons.Down else TIcons.Chevron, contentDescription = null, tint = TColors.Ink2, modifier = Modifier.size(16.dp))
                if (s.poster != null) RemoteImage(s.poster, null, Modifier.width(44.dp).aspectRatio(2f / 3f), RoundedCornerShape(6.dp))
            },
            showRequest = vm.canRequest,
            onOpen = onToggle,
        ) { vm.requestSeason(s.number) }
        if (expanded) {
            Column(Modifier.padding(top = 4.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                s.overview?.takeIf { it.isNotBlank() }?.let { Text(it, color = TColors.Muted2, fontSize = 13.sp, lineHeight = 19.sp) }
                if (report != null) {
                    report.missing.forEach { ep ->
                        key(ep.episode) {
                            SeasonRequestRow(
                                "E${ep.episode}  ${ep.name.orEmpty()}".trim(), ep.airDate.orEmpty(),
                                vm.episodeRequested(s.number, ep.episode), vm.busy == "S${s.number}E${ep.episode}",
                                leading = { RemoteImage(ep.still, null, Modifier.width(if (LocalIsTv.current) 150.dp else 112.dp).aspectRatio(16f / 9f), RoundedCornerShape(8.dp)) },
                                compact = true, showRequest = vm.canRequest,
                            ) { vm.requestEpisode(s.number, ep.episode) }
                        }
                    }
                } else if (vm.report != null) {
                    // Nothing aired yet: the season can be asked for ahead of time and is fetched when it airs.
                    Text(if (s.airDate.isNullOrBlank()) "Not out yet. Request it and it's fetched when it airs." else "Starts ${s.airDate}. Request it and it's fetched when it airs.", color = TColors.Ink2, fontSize = 13.sp)
                } else if (!vm.canRequest) {
                    Text("Episodes can be listed once requests are available for this profile.", color = TColors.Ink2, fontSize = 13.sp)
                } else {
                    Box(Modifier.fillMaxWidth().height(48.dp)) { Spinner() }
                }
            }
        }
    }
}

/** Cast or crew: a round photo, the name and the part (or job). */
@Composable
private fun PeopleRow(title: String, people: List<TmdbPerson>) {
    val tv = LocalIsTv.current
    Column(Modifier.padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(title, fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
        LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(horizontal = FocusRoom, vertical = FocusRoom)) {
            items(people) { p ->
                val sub = listOfNotNull(p.character, p.job).firstOrNull { it.isNotBlank() }
                // A TV can only scroll a row whose items take focus.
                Column(
                    Modifier.width(84.dp).then(if (tv) Modifier.tvClickable(12f, true) {} else Modifier).semantics { contentDescription = listOfNotNull(p.name, sub).joinToString(", ") },
                    horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Box(Modifier.size(72.dp).clip(CircleShape).background(TColors.Fill1), contentAlignment = Alignment.Center) {
                        if (p.photo != null) AsyncImage(model = p.photo, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize())
                        else Text(p.name.take(1).uppercase(), color = TColors.Ink2, fontWeight = FontWeight.SemiBold, fontSize = 22.sp)
                    }
                    Text(p.name, fontSize = 12.5.sp, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis, lineHeight = 16.sp)
                    if (sub != null) Text(sub, color = TColors.Ink2, fontSize = 11.5.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, lineHeight = 15.sp)
                }
            }
        }
    }
}

/** Other things like this one: what the library has opens its page, the rest opens this kind of page. */
@Composable
private fun MoreLikeThis(items: List<TmdbMore>, onOpenTitle: (String) -> Unit, onOpenTmdb: (String, Long) -> Unit) {
    val tv = LocalIsTv.current
    val w = if (tv) 110.dp else 104.dp
    Column(Modifier.padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text("More like this", fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
        LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(horizontal = FocusRoom, vertical = FocusRoom)) {
            items(items, key = { "${it.mediaType}-${it.tmdbId}" }) { m ->
                Column(Modifier.width(w), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    RemoteImage(
                        m.poster, null,
                        Modifier.fillMaxWidth().aspectRatio(2f / 3f).tvClickable(8f, tv) { m.titleId?.let(onOpenTitle) ?: onOpenTmdb(m.mediaType, m.tmdbId) }
                            .semantics { contentDescription = "${m.title}${m.year?.let { ", $it" } ?: ""}${if (m.titleId != null) ", in your library" else ", not in your library"}" },
                    )
                    Text(m.title, fontSize = 13.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    m.year?.let { Text(it.toString(), color = TColors.Muted, fontSize = 12.sp) }
                }
            }
        }
    }
}

/** "About": label and value rows (status, network, languages...) and a link to IMDb. Nothing at all when there is nothing to say. */
@Composable
internal fun AboutSection(rows: List<Pair<String, String>>, imdbId: String?) {
    if (rows.isEmpty() && imdbId.isNullOrBlank()) return
    val uri = LocalUriHandler.current
    val tv = LocalIsTv.current
    // On a TV the lines are focus stops: with nothing to focus below the buttons, the D-pad had no way
    // down the page, and the page only scrolls to what has focus.
    val stop = if (tv) Modifier.padding(horizontal = 8.dp).focusRing(8f, true, 1f).focusable().padding(vertical = 4.dp) else Modifier
    Column(Modifier.padding(top = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("About", fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
        rows.forEach { (label, value) ->
            Column(Modifier.widthIn(max = 640.dp).then(stop).semantics(mergeDescendants = true) { contentDescription = "$label: $value" }) {
                Text(label, color = TColors.Muted, fontSize = 12.sp)
                Text(value, color = TColors.Muted2, fontSize = 14.sp, lineHeight = 19.sp)
            }
        }
        if (!imdbId.isNullOrBlank()) {
            Column(Modifier.then(if (tv) Modifier.padding(horizontal = 8.dp) else Modifier).tvClickable(8f, tv) { runCatching { uri.openUri(TmdbLogic.imdbUrl(imdbId)) } }.semantics(mergeDescendants = true) { contentDescription = "Open $imdbId on IMDb" }) {
                Text("IMDb", color = TColors.Muted, fontSize = 12.sp)
                Text(imdbId, color = LocalAccent.current, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            }
        }
    }
}
