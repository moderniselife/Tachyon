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
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.em
import coil3.compose.AsyncImage
import dev.tachyon.android.data.Chart
import dev.tachyon.android.data.ChartItem
import dev.tachyon.android.data.ChartRequestState

/**
 * What a chart row does when an entry is chosen: open the library title, open the full page for a
 * title the library doesn't have (`openTmdb`: media type and TMDB id), or play a trailer.
 */
data class ChartActions(val openTitle: (String) -> Unit, val openTmdb: (String, Long) -> Unit, val playTrailer: (String) -> Unit)

/** A chart as a row of ranked posters, Netflix style. Not in the library: its full page, with Request and the trailer. */
@Composable
fun ChartRow(chart: Chart, actions: ChartActions, onSeeAll: (() -> Unit)? = null) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    Section(chart.name, onTitle = onSeeAll) {
        LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            items(chart.items, key = { "${it.rank}-${it.mediaType}-${it.tmdbId}" }) { item ->
                ChartCard(item) { if (item.titleId != null) actions.openTitle(item.titleId) else actions.openTmdb(item.mediaType, item.tmdbId) }
            }
        }
    }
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
        Box(Modifier.offset(x = -(w * if (item.rank >= 10) 0.05f else 0.18f)).width(w).aspectRatio(2f / 3f).rememberFocus("chart/${item.rank}-${item.mediaType}-${item.tmdbId}").tvClickable(8f, tv, onClick).clip(RoundedCornerShape(8.dp)).background(TColors.Fill1)) {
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
