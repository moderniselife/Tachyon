package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.em
import coil3.compose.AsyncImage
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.Chart
import dev.tachyon.android.data.ChartItem
import dev.tachyon.android.data.ChartRequestState
import kotlinx.coroutines.launch

/** What a chart row does when an entry is chosen: open the library title, or play a trailer. */
data class ChartActions(val openTitle: (String) -> Unit, val playTrailer: (String) -> Unit)

/** A chart as a row of ranked posters, Netflix style. Not in the library: details, trailer, Request. */
@Composable
fun ChartRow(app: AppContainer, chart: Chart, actions: ChartActions, onSeeAll: (() -> Unit)? = null) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    var open by remember { mutableStateOf<ChartItem?>(null) }
    Section(chart.name, onTitle = onSeeAll) {
        LazyRow(Modifier.focusGroup(), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            items(chart.items, key = { "${it.rank}-${it.mediaType}-${it.tmdbId}" }) { item ->
                ChartCard(item) { if (item.titleId != null) actions.openTitle(item.titleId) else open = item }
            }
        }
    }
    open?.let { item -> ChartItemDialog(app, item, onTrailer = { key -> open = null; actions.playTrailer(key) }) { open = null } }
}

/** A Netflix-style Top 10 numeral: heavy, as tall as [height], dark inside with a grey outline. */
@Composable
fun RankNumeral(n: Int, height: androidx.compose.ui.unit.Dp, modifier: Modifier = Modifier) {
    val size = with(androidx.compose.ui.platform.LocalDensity.current) { (height * 1.12f).toSp() }
    Text(
        "$n",
        style = TextStyle(
            fontFamily = Display, fontSize = size, fontWeight = FontWeight.ExtraBold, letterSpacing = (-0.06).em,
            drawStyle = Stroke(width = with(androidx.compose.ui.platform.LocalDensity.current) { (height / 60f).toPx().coerceAtLeast(3f) }),
            color = Color(0x73FFFFFF), lineHeight = size,
            platformStyle = androidx.compose.ui.text.PlatformTextStyle(includeFontPadding = false),
        ),
        maxLines = 1,
        modifier = modifier.offset(y = height * 0.14f),
    )
}

@Composable
private fun ChartCard(item: ChartItem, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    val w = if (tv) 110.dp else 104.dp
    val h = w * 1.5f
    Row(verticalAlignment = Alignment.Bottom, modifier = Modifier.height(h)) {
        RankNumeral(item.rank, h, Modifier.offset(x = 0.dp).padding(end = 0.dp))
        Box(Modifier.offset(x = -(w * if (item.rank >= 10) 0.05f else 0.18f)).width(w).aspectRatio(2f / 3f).tvClickable(8f, tv, onClick).clip(RoundedCornerShape(8.dp)).background(TColors.Fill1)) {
            item.poster?.let { AsyncImage(model = it, contentDescription = item.title, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize()) }
            if (item.titleId == null) {
                Text(
                    ChartRequestState.badge(item), color = TColors.Text, fontSize = 10.sp, fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.align(Alignment.BottomStart).padding(6.dp).background(Color(0xC70B0C10), RoundedCornerShape(50)).padding(horizontal = 7.dp, vertical = 2.dp),
                )
            }
        }
    }
}

/** Something the library doesn't have: what it is, its trailer, and Request. */
@Composable
fun ChartItemDialog(app: AppContainer, item: ChartItem, onTrailer: (String) -> Unit, onDismiss: () -> Unit) {
    val scope = rememberCoroutineScope()
    var message by remember { mutableStateOf<String?>(null) }
    // what Request answered (`watching`: someone else had asked, so it's on the list) and what the list button did
    var created by remember { mutableStateOf<String?>(null) }
    var listed by remember { mutableStateOf<Boolean?>(null) }
    var busy by remember { mutableStateOf(false) }
    val st = ChartRequestState.of(item, created, listed)
    val setList: (Boolean) -> Unit = { on ->
        busy = true
        scope.launch {
            runCatching { app.api.setWanted(item, on) }
                .onSuccess { listed = on }
                .onFailure { message = it.message ?: "Your list didn't change." }
            busy = false
        }
    }
    val status by produceState<dev.tachyon.android.data.RequestsStatus?>(null) { value = runCatching { app.api.requestsStatus() }.getOrNull() }
    TDialog(item.title, onDismiss = onDismiss) {
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.Top) {
            Box(Modifier.width(84.dp).aspectRatio(2f / 3f).clip(RoundedCornerShape(8.dp)).background(TColors.Fill1)) {
                item.poster?.let { AsyncImage(model = it, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize()) }
            }
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(listOfNotNull(item.year?.toString(), item.season ?: if (item.mediaType == "tv") "Series" else "Film").joinToString(" · "), color = TColors.Ink2, fontSize = 13.5.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                StatusDot(if (st.requested != ChartRequestState.Requested.NONE || st.onList) TColors.Ready else TColors.Wait, st.status)
            }
        }
        item.overview?.takeIf { it.isNotBlank() }?.let { Text(it, color = TColors.Ink2, fontSize = 14.sp, lineHeight = 20.sp, maxLines = 5, overflow = TextOverflow.Ellipsis) }
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (status?.canRequest == true || st.requested != ChartRequestState.Requested.NONE) {
                TButton(
                    if (busy) "One moment…" else st.primary,
                    {
                        if (st.requested == ChartRequestState.Requested.OTHERS) setList(true) else {
                            busy = true
                            scope.launch {
                                runCatching { app.api.createRequest(item.mediaType, item.tmdbId) }
                                    .onSuccess { created = it.status }
                                    .onFailure { message = it.message ?: "The request didn't go through." }
                                busy = false
                            }
                        }
                    },
                    Modifier.fillMaxWidth(),
                    primary = true, enabled = !st.primaryDone && !busy,
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TButton(if (st.onList) "✓ My List" else "+ My List", { setList(!st.onList) }, Modifier.weight(1f), enabled = !busy)
                TButton("Trailer", {
                    scope.launch {
                        runCatching { app.api.chartTrailer(item) }.onSuccess(onTrailer).onFailure { message = "There's no trailer for this one." }
                    }
                }, Modifier.weight(1f))
            }
            TButton("Close", onDismiss, Modifier.fillMaxWidth())
        }
        when {
            status != null && status?.enabled != true -> Text("Requests aren't set up on this server: ask the admin to add it.", color = TColors.Ink2, fontSize = 12.5.sp)
            st.requested == ChartRequestState.Requested.NONE && !st.onList -> Text("My List: you'll get a notification when it arrives.", color = TColors.Ink2, fontSize = 12.5.sp)
        }
        message?.let { Text(it, color = TColors.Wait, fontSize = 12.5.sp) }
    }
}
