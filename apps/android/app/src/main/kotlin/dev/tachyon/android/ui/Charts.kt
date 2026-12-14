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
import coil3.compose.AsyncImage
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.Chart
import dev.tachyon.android.data.ChartItem
import kotlinx.coroutines.launch

/** What a chart row does when an entry is chosen: open the library title, or play a trailer. */
data class ChartActions(val openTitle: (String) -> Unit, val playTrailer: (String) -> Unit)

/** A chart as a row of ranked posters, Netflix style. Not in the library: details, trailer, Request. */
@Composable
fun ChartRow(app: AppContainer, chart: Chart, actions: ChartActions) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    var open by remember { mutableStateOf<ChartItem?>(null) }
    Section(chart.name) {
        LazyRow(Modifier.focusGroup(), contentPadding = PaddingValues(horizontal = pad, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            items(chart.items, key = { "${it.mediaType}-${it.tmdbId}" }) { item ->
                ChartCard(item) { if (item.titleId != null) actions.openTitle(item.titleId) else open = item }
            }
        }
    }
    open?.let { item -> ChartItemDialog(app, item, onTrailer = { key -> open = null; actions.playTrailer(key) }) { open = null } }
}

@Composable
private fun ChartCard(item: ChartItem, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    val w = if (tv) 110.dp else 108.dp
    Row(verticalAlignment = Alignment.Bottom) {
        Text(
            "${item.rank}",
            style = TextStyle(fontSize = if (tv) 96.sp else 92.sp, fontWeight = FontWeight.Black, drawStyle = Stroke(width = 5f), color = Color(0xB3FFFFFF)),
            modifier = Modifier.offset(x = 14.dp, y = 14.dp),
        )
        Box(Modifier.width(w).aspectRatio(2f / 3f).tvClickable(14f, tv, onClick).clip(RoundedCornerShape(14.dp)).background(TColors.Fill)) {
            item.poster?.let { AsyncImage(model = it, contentDescription = item.title, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize()) }
            if (item.titleId == null) {
                Text(
                    "Not here yet", color = Color.White, fontSize = 10.sp, fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.align(Alignment.BottomStart).padding(6.dp).background(Color(0xB8000000), RoundedCornerShape(50)).padding(horizontal = 7.dp, vertical = 2.dp),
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
    var requested by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    val status by produceState<dev.tachyon.android.data.RequestsStatus?>(null) { value = runCatching { app.api.requestsStatus() }.getOrNull() }
    TDialog(item.title, onDismiss = onDismiss) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            item.poster?.let {
                AsyncImage(model = it, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.width(90.dp).aspectRatio(2f / 3f).clip(RoundedCornerShape(12.dp)))
            }
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(listOfNotNull(item.year?.toString(), if (item.mediaType == "tv") "Series" else "Film", item.season).joinToString(" · "), color = TColors.Muted, fontSize = 13.sp)
                Text("Not in the library yet", color = TColors.Ink2, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                item.overview?.let { Text(it, color = TColors.Muted2, fontSize = 13.sp, maxLines = 8, overflow = TextOverflow.Ellipsis) }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TButton("Watch trailer", {
                scope.launch {
                    runCatching { app.api.chartTrailer(item) }.onSuccess(onTrailer).onFailure { message = "There's no trailer for this one." }
                }
            })
            if (status?.canRequest == true) {
                TButton(
                    if (requested) "Requested" else if (busy) "Requesting…" else if (item.mediaType == "tv") "Request all seasons" else "Request",
                    {
                        busy = true
                        scope.launch {
                            runCatching { app.api.createRequest(item.mediaType, item.tmdbId) }
                                .onSuccess { requested = true }
                                .onFailure { message = it.message ?: "The request didn't go through." }
                            busy = false
                        }
                    },
                    primary = true, enabled = !requested && !busy,
                )
            }
        }
        when {
            status != null && status?.enabled != true -> Text("Requests aren't set up on this server: ask the admin to add it.", color = TColors.Muted, fontSize = 12.sp)
            requested -> Text("You'll get a notification when it's ready to watch.", color = TColors.Muted, fontSize = 12.sp)
        }
        message?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 12.sp) }
        TButton("Close", onDismiss)
    }
}
