package dev.tachyon.android.ui

import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.ui.focus.onFocusChanged
import kotlinx.coroutines.launch
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.layout
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.Hero
import dev.tachyon.android.data.HomeData
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.util.Format

data class HomeActions(
    val play: (String) -> Unit,
    val open: (TitleCard) -> Unit,
    val openId: (String) -> Unit,
    /** Draws a streaming chart row (Top 10 on Netflix ...); none in previews. */
    val chartRow: (@Composable (dev.tachyon.android.data.Chart) -> Unit)? = null,
)

@Composable
fun HomeScreen(vm: HomeVm, actions: HomeActions, header: @Composable () -> Unit) = HomeContent(vm.state, vm::refresh, actions, header)

@Composable
internal fun HomeContent(state: Load<HomeData>, onRetry: () -> Unit, actions: HomeActions, header: @Composable () -> Unit) {
    val tv = LocalIsTv.current
    LoadView(state, onRetry = onRetry) { data ->
        val pad = if (tv) 48.dp else 20.dp
        val heroFocus = remember { FocusRequester() }
        LaunchedEffect(data.hero?.id) { if (tv && data.hero != null) runCatching { heroFocus.requestFocus() } }
        AmbientArt(data.hero?.art)
        val inset = LocalTopInset.current
        val list = androidx.compose.foundation.lazy.rememberLazyListState()
        val scope = androidx.compose.runtime.rememberCoroutineScope()
        LazyColumn(Modifier.fillMaxSize().extendUp(inset), state = list, contentPadding = PaddingValues(top = if (data.hero == null) inset else 0.dp, bottom = if (tv) 32.dp else 120.dp), verticalArrangement = Arrangement.spacedBy(if (tv) 4.dp else 22.dp)) {
            if (data.hero == null) item { header() }
            data.hero?.let { hero ->
                item {
                    // Coming back up to the billboard's buttons, show all of it: bringing just the
                    // focused button into view left its top cut off on TVs.
                    val whole = Modifier.onFocusChanged { f ->
                        if (tv && f.hasFocus && (list.firstVisibleItemIndex > 0 || list.firstVisibleItemScrollOffset > 0)) {
                            scope.launch { list.animateScrollToItem(0) }
                        }
                    }
                    Box(Modifier.overlapBottom(48.dp).then(whole)) { Billboard(hero, actions, if (tv) heroFocus else null, header) }
                }
            }
            if (data.hero == null && data.rows.isEmpty()) {
                item { Text("Nothing here yet. Add a library on your server.", color = TColors.Muted, modifier = Modifier.padding(pad)) }
            }
            // Continue watching (when there is one), then what's hot on the streaming services, then the rest
            // One Top 10 (the server's country) under the billboard; the rest are in New & Hot.
            val chartRow = actions.chartRow
            if (chartRow != null) items(data.charts.filter { it.items.isNotEmpty() }.take(1), key = { "chart-${it.id}" }) { chartRow(it) }
            rowItems(data.rows, pad, tv, actions)
        }
    }
}

private fun androidx.compose.foundation.lazy.LazyListScope.rowItems(rows: List<dev.tachyon.android.data.Row>, pad: androidx.compose.ui.unit.Dp, tv: Boolean, actions: HomeActions) {
            items(rows, key = { it.id }) { row ->
                if (row.items.isNotEmpty()) {
                    Section(row.title) {
                        LazyRow(
                            Modifier.focusGroup(),
                            contentPadding = PaddingValues(horizontal = pad, vertical = if (tv) FocusRoom else 8.dp),
                            horizontalArrangement = Arrangement.spacedBy(if (tv) 12.dp else 12.dp),
                        ) {
                            itemsIndexed(row.items, key = { _, it -> it.id }) { i, c ->
                                if (row.landscape) LandscapeCard(c, { actions.open(c) }, surface = row.id, slot = i)
                                else PosterCard(c, { actions.open(c) }, surface = row.id, slot = i)
                            }
                        }
                    }
                }
            }
}

private fun Hero.resumeLine(): String {
    val n = next
    return when {
        n != null && (n.positionMs ?: 0) > 0 -> "Resume ${n.code ?: ""}".trim() + (n.durationMs?.let { d -> " · ${Format.left(d, n.positionMs)}" } ?: "")
        n != null -> "Play ${n.code ?: ""}".trim()
        else -> "Play"
    }
}

/** Grows this node upward by [by] (into the status bar) while keeping its bottom edge fixed. */
fun Modifier.extendUp(by: androidx.compose.ui.unit.Dp): Modifier = this.layout { m, c ->
    val up = by.roundToPx()
    val p = m.measure(c.copy(minHeight = c.minHeight + up, maxHeight = if (c.hasBoundedHeight) c.maxHeight + up else c.maxHeight))
    layout(p.width, p.height - up) { p.place(0, -up) }
}

/** Lets the next item tuck [by] under this one's bottom edge (the first row overlaps the billboard). */
private fun Modifier.overlapBottom(by: androidx.compose.ui.unit.Dp): Modifier = this.layout { m, c ->
    val p = m.measure(c)
    val h = (p.height - by.roundToPx()).coerceAtLeast(0)
    layout(p.width, h) { p.place(0, 0) }
}

/** Full-bleed billboard: backdrop under the status bar, bottom-left scrim, display title, Play + More info. */
@Composable
private fun Billboard(hero: Hero, a: HomeActions, focus: FocusRequester?, header: @Composable () -> Unit) {
    val tv = LocalIsTv.current
    val inset = LocalTopInset.current
    val screenH = androidx.compose.ui.platform.LocalConfiguration.current.screenHeightDp
    val height = (if (tv) screenH * 0.62f else screenH * 0.66f).dp.coerceAtLeast(300.dp)
    val pad = if (tv) 48.dp else 20.dp
    val target = hero.next?.id ?: hero.id.takeIf { hero.kind == "movie" }
    Box(Modifier.fillMaxWidth()) {
        ArtBox(
            hero.art, hero.title, ArtKind.Backdrop,
            // The art fades out into the ambient wash below rather than ending on a hard edge.
            Modifier.fillMaxWidth().height(height + inset)
                .graphicsLayer { compositingStrategy = androidx.compose.ui.graphics.CompositingStrategy.Offscreen }
                .drawWithContent {
                    drawContent()
                    drawRect(Brush.verticalGradient(0.5f to Color.Black, 1f to Color.Transparent), blendMode = androidx.compose.ui.graphics.BlendMode.DstIn)
                },
            corner = 0.dp, showTitleWhenEmpty = false,
        ) {
            Box(Modifier.matchParentSize().background(Brush.horizontalGradient(listOf(TColors.Ground.copy(alpha = 0.78f), Color.Transparent), endX = if (tv) 1800f else 1100f)))
            Box(Modifier.matchParentSize().background(Brush.verticalGradient(0.45f to Color.Transparent, 1f to TColors.Ground.copy(alpha = 0.6f))))
        }
        Column(
            Modifier.align(Alignment.BottomStart).padding(start = pad, end = if (tv) 400.dp else pad, bottom = 72.dp).fillMaxWidth(if (tv) 0.6f else 1f),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            BadgePill(hero.badge)
            Text(
                hero.title, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 56.sp else 40.sp, lineHeight = if (tv) 58.sp else 42.sp,
                letterSpacing = (-1.2).sp, maxLines = 2, overflow = TextOverflow.Ellipsis, color = TColors.Text,
            )
            val meta = listOfNotNull(hero.label.takeIf { it.isNotBlank() }, hero.meta.takeIf { it.isNotBlank() }).joinToString(" · ")
            if (meta.isNotBlank()) Text(meta, color = TColors.Ink2, fontSize = 14.sp)
            hero.overview?.let { Text(it, color = TColors.Ink2, fontSize = if (tv) 15.sp else 14.sp, lineHeight = 21.sp, maxLines = 3, overflow = TextOverflow.Ellipsis) }
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.padding(top = 6.dp).focusGroup()) {
                TButton(hero.resumeLine(), { if (target != null) a.play(target) else a.openId(hero.id) }, if (focus != null) Modifier.focusRequester(focus) else Modifier, primary = true)
                TButton("More info", { a.openId(hero.id) })
            }
        }
        Box(Modifier.align(Alignment.TopStart).padding(top = inset)) { header() }
    }
}
