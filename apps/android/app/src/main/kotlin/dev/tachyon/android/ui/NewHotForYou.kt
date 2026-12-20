package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import dev.tachyon.android.data.Art
import dev.tachyon.android.data.CategoryText
import dev.tachyon.android.data.ComingItem
import dev.tachyon.android.data.NewHotForYou
import dev.tachyon.android.data.TopEntry
import kotlinx.coroutines.launch

// New & Hot's For you and Coming soon (GET /new-hot): coming this week for this profile, the
// country's Top 10 for a category chip, what everyone here watches and what just arrived.

data class ForYouActions(
    val openTitle: (String) -> Unit,
    val openTmdb: (String, Long) -> Unit,
    /** remind (My List) or request; true when it worked. */
    val act: suspend (ComingItem) -> Boolean,
)

@Composable
private fun NewHotHead(title: String, subtitle: String, pad: Dp) {
    val tv = LocalIsTv.current
    Column(Modifier.padding(horizontal = pad), verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(title, fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 24.sp else 19.sp, color = TColors.Text, modifier = Modifier.semantics { heading() })
        Text(subtitle, color = TColors.Text.copy(alpha = 0.65f), fontSize = if (tv) 15.sp else 12.5.sp)
    }
}

@Composable
fun NewHotChipBar(data: NewHotForYou, chip: String, onChip: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(data.chips, key = { it.id }) { c -> Chip(c.name, c.id == chip) { onChip(c.id) } }
    }
}

@Composable
private fun ComingActionView(item: ComingItem, actions: ForYouActions) {
    val scope = rememberCoroutineScope()
    var done by remember(item) { mutableStateOf(false) }
    when {
        item.action == "listed" || (item.action == "remind" && done) -> StatusDot(TColors.Ready, "On My List")
        item.action == "requested" || (item.action == "request" && done) -> StatusDot(TColors.Ready, "Requested")
        item.action == "remind" -> SmallPill("Remind me", TIcons.Bell) { scope.launch { done = actions.act(item) } }
        item.action == "request" -> SmallPill("Request", TIcons.Plus) { scope.launch { done = actions.act(item) } }
    }
}

/** Coming this week (or soon): the date, a still, why it's here and what to do about it. */
fun LazyListScope.comingList(items: List<ComingItem>, title: String, subtitle: String, empty: String, actions: ForYouActions, pad: Dp, tv: Boolean) {
    item(key = "coming-head-$title") { NewHotHead(title, subtitle, pad) }
    if (items.isEmpty()) item(key = "coming-empty-$title") { Text(empty, color = TColors.Ink2, modifier = Modifier.padding(horizontal = pad)) }
    // three to a line on a TV, one on a phone
    val lines = items.chunked(if (tv) 3 else 1)
    itemsIndexed(lines, key = { i, _ -> "coming-$title-$i" }) { _, line ->
        Row(Modifier.padding(horizontal = pad).focusGroup(), horizontalArrangement = Arrangement.spacedBy(if (tv) 28.dp else 0.dp)) {
            line.forEach { c -> ComingEntry(c, actions, Modifier.weight(1f)) }
            repeat((if (tv) 3 else 1) - line.size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

@Composable
private fun ComingEntry(c: ComingItem, actions: ForYouActions, modifier: Modifier) {
    val tv = LocalIsTv.current
    val (dow, day) = CategoryText.dayParts(c.date)
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.width(if (tv) 52.dp else 44.dp).padding(top = 4.dp).semantics(mergeDescendants = true) {}, horizontalAlignment = Alignment.CenterHorizontally) {
            Text(dow, color = TColors.Text.copy(alpha = 0.65f), fontSize = if (tv) 14.sp else 12.sp, fontWeight = FontWeight.SemiBold)
            Text(day, color = TColors.Text, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 32.sp else 26.sp)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val open: (() -> Unit)? = c.titleId?.let { id -> { actions.openTitle(id) } } ?: c.tmdbId?.let { t -> { actions.openTmdb(c.mediaType, t) } }
            ArtBox(
                Art(backdrop = c.backdrop, thumb = c.backdrop, bg = "#17181E"), c.title, ArtKind.Backdrop,
                Modifier.fillMaxWidth().aspectRatio(16f / 9f).then(if (open != null) Modifier.tvClickable(12f, tv, open) else Modifier)
                    .semantics { contentDescription = c.title },
                corner = 10.dp, titleSize = if (tv) 18 else 16,
            )
            Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(c.title, color = TColors.Text, fontSize = if (tv) 18.sp else 16.sp, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(c.reason, color = TColors.Text.copy(alpha = 0.68f), fontSize = if (tv) 14.sp else 12.5.sp)
                }
                ComingActionView(c, actions)
            }
            if (c.tags.isNotBlank()) Text(c.tags, color = TColors.Text.copy(alpha = 0.6f), fontSize = 12.sp)
        }
    }
}

/** The country's Top 10 for the chip: four, then all ten. */
fun LazyListScope.topList(top: dev.tachyon.android.data.TopList, all: Boolean, onAll: () -> Unit, actions: ForYouActions, pad: Dp, tv: Boolean) {
    item(key = "top-head") { NewHotHead(top.title, top.subtitle, pad) }
    val shown = if (all) top.items else top.items.take(4)
    val lines = shown.chunked(if (tv) 2 else 1)
    itemsIndexed(lines, key = { i, _ -> "top-$i" }) { _, line ->
        Row(Modifier.padding(horizontal = pad).focusGroup(), horizontalArrangement = Arrangement.spacedBy(if (tv) 40.dp else 0.dp)) {
            line.forEach { TopRow(it, actions, Modifier.weight(1f)) }
            if (tv && line.size == 1) Spacer(Modifier.weight(1f))
        }
    }
    if (top.items.size > 4) item(key = "top-all") {
        Text(
            if (all) "Show fewer" else "See all ${top.items.size}", color = Color(0xFFA8B8FF), fontSize = 14.sp, fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(horizontal = pad).tvClickable(8f, tv, onAll).padding(vertical = 8.dp),
        )
    }
}

@Composable
private fun TopRow(e: TopEntry, actions: ForYouActions, modifier: Modifier) {
    val tv = LocalIsTv.current
    val it = e.item
    val (color, label) = when (e.status) {
        "library" -> TColors.Ready to "In your library"
        "requested" -> Color(0xFFA8B8FF) to "Requested"
        else -> TColors.Text.copy(alpha = 0.6f) to "Not here"
    }
    val h = if (tv) 96.dp else 78.dp
    Row(
        modifier.rememberFocus("top/${e.rank}-${it.mediaType}-${it.tmdbId}").tvClickable(10f, tv) { it.titleId?.let(actions.openTitle) ?: actions.openTmdb(it.mediaType, it.tmdbId) }
            .padding(vertical = 10.dp).semantics(mergeDescendants = true) { contentDescription = "Number ${e.rank}: ${it.title}, $label" },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(verticalAlignment = Alignment.Bottom, modifier = Modifier.height(h)) {
            Box(Modifier.width(if (tv) 68.dp else 56.dp).height(h), contentAlignment = Alignment.BottomEnd) {
                RankNumeral(e.rank, if (e.rank >= 10) h * 0.6f else h, Modifier.wrapContentWidth(unbounded = true))
            }
            Box(Modifier.offset(x = (-12).dp).width(h * (2f / 3f)).height(h).clip(RoundedCornerShape(6.dp)).background(TColors.Fill1)) {
                it.poster?.let { p -> AsyncImage(model = p, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize()) }
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(it.title, color = TColors.Text, fontSize = if (tv) 18.sp else 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(e.detail, color = TColors.Text.copy(alpha = 0.65f), fontSize = if (tv) 14.sp else 12.5.sp, maxLines = 1)
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Box(Modifier.size(6.dp).clip(CircleShape).background(color))
            Text(label, color = color, fontSize = if (tv) 14.sp else 12.5.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
        }
    }
}

/** For you: coming this week, the Top 10 for the chip, what everyone here watches, what just arrived. */
fun LazyListScope.forYou(data: NewHotForYou, allTop: Boolean, onAllTop: () -> Unit, actions: ForYouActions, pad: Dp, tv: Boolean) {
    comingList(
        data.coming, data.comingTitle ?: "Coming this week", data.comingSubtitle ?: "New seasons of shows you watch, and films like the ones you finish",
        "Nothing dated yet for what you watch. Coming soon looks further ahead.", actions, pad, tv,
    )
    data.top?.let { topList(it, allTop, onAllTop, actions, pad, tv) }
    if (data.watching.isNotEmpty()) {
        item(key = "watching-head") { NewHotHead("Everyone here is watching", "Most played on this server this week", pad) }
        item(key = "watching") {
            LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = pad, vertical = if (tv) FocusRoom else 4.dp), horizontalArrangement = Arrangement.spacedBy(if (tv) 12.dp else 8.dp)) {
                items(data.watching, key = { it.card.id }) { w ->
                    val wd = if (tv) 112.dp else 104.dp
                    Column(Modifier.width(wd), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        ArtBox(w.card.art, w.card.title, ArtKind.Poster, Modifier.width(wd).aspectRatio(2f / 3f).rememberFocus(focusKey("wanted", w.card.id)).tvClickable(14f, tv) { actions.openTitle(w.card.id) }, corner = 14.dp, titleSize = 14)
                        Text("${w.people} people · ${w.card.title}", color = TColors.Text.copy(alpha = 0.68f), fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
    if (data.arrived.isNotEmpty()) {
        item(key = "arrived-head") { NewHotHead("Just arrived", "New in your library this week", pad) }
        item(key = "arrived") {
            LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = pad, vertical = if (tv) FocusRoom else 4.dp), horizontalArrangement = Arrangement.spacedBy(if (tv) 12.dp else 8.dp)) {
                items(data.arrived, key = { it.card.id }) { a ->
                    val wd = if (tv) 220.dp else 150.dp
                    Column(Modifier.width(wd), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        ArtBox(a.card.art, a.card.title, ArtKind.Thumb, Modifier.width(wd).aspectRatio(16f / 9f).rememberFocus(focusKey("added", a.card.id)).tvClickable(14f, tv) { actions.openTitle(a.card.id) }, corner = 14.dp, titleSize = 14) {
                            Text(
                                a.tag, color = TColors.Ground, fontSize = 10.5.sp, fontWeight = FontWeight.Bold,
                                modifier = Modifier.padding(6.dp).background(Color(0xFFA8B8FF), CircleShape).padding(horizontal = 7.dp, vertical = 2.dp),
                            )
                        }
                        Text(a.card.title, color = TColors.Text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

