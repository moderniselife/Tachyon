@file:OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package dev.tachyon.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import dev.tachyon.android.data.*
import dev.tachyon.android.util.Urls
import kotlinx.coroutines.delay
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

// The Live TV layout the web app has: the "on now" card, the networks as tiles, then a shelf of
// programme cards per network, and a page per network. Navigation stays the app's own (touch on a
// phone, the D-pad on a TV).

private val clockFmt = DateTimeFormatter.ofPattern("h:mm a", Locale.getDefault())
private fun at(iso: String?): String = Iso.ms(iso)?.let { clockFmt.format(Instant.ofEpochMilli(it).atZone(ZoneId.systemDefault())) } ?: ""

@Composable
private fun networkColour(hex: String?): Color = LiveNetworksLogic.colour(hex)?.let { Color(it) } ?: LocalAccent.current

/** A programme's picture: the server's own art through the server, a guide's address as it is. */
@Composable
private fun programmeUrl(icon: String?): String? {
    if (icon.isNullOrBlank()) return null
    if (icon.startsWith("http://") || icon.startsWith("https://")) return icon
    val media = LocalMedia.current
    return Urls.media(media.base, icon, media.token, 640)
}

/** A channel's logo through the server, or [fallback] without one. */
@Composable
private fun LiveLogo(channelId: String, logo: String?, modifier: Modifier = Modifier, align: Alignment = Alignment.Center, fallback: @Composable () -> Unit = {}) {
    val media = LocalMedia.current
    val url = LiveNetworksLogic.logoPath(channelId, logo)?.let { Urls.media(media.base, it, media.token, 320) }
    var failed by remember(url) { mutableStateOf(false) }
    Box(modifier, contentAlignment = align) {
        if (url == null || failed) fallback()
        else AsyncImage(url, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit, alignment = align, onError = { failed = true })
    }
}

@Composable
private fun NetworkMark(n: LiveNetwork, height: Dp, modifier: Modifier = Modifier, showName: Boolean = false) {
    LiveLogo(n.logoChannelId ?: "", if (n.logoChannelId != null) n.logo else null, modifier.height(height).width(height * (if (showName) 2.4f else 1.4f)), if (showName) Alignment.Center else Alignment.CenterStart) {
        if (showName) Text(n.name, fontWeight = FontWeight.Bold, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
        else Text(n.name.trim().take(1).uppercase().ifEmpty { "·" }, fontWeight = FontWeight.Bold, fontSize = (height.value * 0.5f).sp, color = TColors.Muted2)
    }
}

/** The red LIVE badge. */
@Composable
private fun LiveBadge() {
    Text("LIVE", color = Color.White, fontSize = 11.sp, fontWeight = FontWeight.Bold, letterSpacing = 0.8.sp,
        modifier = Modifier.clip(RoundedCornerShape(4.dp)).background(TColors.Live).padding(horizontal = 6.dp, vertical = 2.dp))
}

@Composable
private fun RedBar(fraction: Float, modifier: Modifier = Modifier, height: Dp = 3.dp) {
    Box(modifier.fillMaxWidth().height(height).background(Color(0x59FFFFFF))) {
        Box(Modifier.fillMaxWidth(fraction.coerceIn(0f, 1f)).fillMaxHeight().background(TColors.Live))
    }
}

/** One channel's airing as a card: picture (or the logo on the network colour), a red progress line,
 *  the title, "channel · until 10:37 pm" and "Then ...". */
@Composable
fun LiveCard(c: Channel, now: Long, onWatch: (String) -> Unit, modifier: Modifier = Modifier, width: Dp? = null, showNumber: Boolean = false) {
    val tv = LocalIsTv.current
    val p = LiveNetworksLogic.airing(c, now)
    val colour = networkColour(c.network?.colour)
    val w = width ?: if (tv) 300.dp else 240.dp
    Column(modifier.width(w).tvClickable(14f, tv) { onWatch(c.id) }, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f).clip(RoundedCornerShape(14.dp)).background(colour.copy(alpha = 0.4f))) {
            val pic = programmeUrl(p?.icon)
            if (pic != null) {
                AsyncImage(pic, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                LiveLogo(c.id, c.logo, Modifier.align(Alignment.BottomStart).padding(8.dp).size(width = 52.dp, height = 30.dp).clip(RoundedCornerShape(6.dp)).background(Color(0xCC000000)).padding(3.dp)) {}
            } else {
                LiveLogo(c.id, c.logo, Modifier.align(Alignment.Center).fillMaxSize(0.6f)) { Text(c.name, fontWeight = FontWeight.Bold, fontSize = 15.sp, maxLines = 2, overflow = TextOverflow.Ellipsis) }
            }
            if (p != null) RedBar(GuideLayout.progress(p, now), Modifier.align(Alignment.BottomCenter))
        }
        Text(p?.title ?: "No guide data", fontWeight = FontWeight.SemiBold, fontSize = if (tv) 16.sp else 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(
            (if (showNumber) "${c.number} · " else "") + c.name + (p?.let { " · until ${at(it.stop)}" } ?: ""),
            color = TColors.Muted2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        c.next?.let { Text("Then ${it.title}", color = TColors.Dim, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
    }
}

/** The big "on now" card: picture, LIVE, the channel's logo, title, when, and Watch live / Record / More on the network. */
@Composable
private fun OnNowBillboard(f: LiveNetworksLogic.Featured, now: Long, canRecord: Boolean, recorded: Boolean, onWatch: (String) -> Unit, onRecord: (Programme) -> Unit, onNetwork: (String) -> Unit, focus: FocusRequester) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val p = f.programme
    val c = f.channel
    val meta = listOfNotNull(p.categories.firstOrNull(), "started ${at(p.start)}", "until ${at(p.stop)}").joinToString(" · ")
    val tail = c.next?.let { ". Then ${it.title} at ${at(it.start)}." } ?: "."
    val colour = networkColour(c.network?.colour)
    Box(Modifier.padding(horizontal = pad).fillMaxWidth().heightIn(min = if (tv) 230.dp else 320.dp).clip(RoundedCornerShape(24.dp)).background(colour.copy(alpha = 0.3f)), contentAlignment = Alignment.BottomStart) {
        programmeUrl(p.icon)?.let { AsyncImage(it, null, Modifier.matchParentSize(), contentScale = ContentScale.Crop) }
        Box(Modifier.matchParentSize().background(Brush.verticalGradient(listOf(Color(0x33000000), Color(0xE6000000)))))
        Column(Modifier.padding(if (tv) 28.dp else 18.dp).padding(top = if (tv) 40.dp else 90.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                LiveBadge()
                LiveLogo(c.id, c.logo, Modifier.size(width = 56.dp, height = 28.dp)) { Text(c.name, fontWeight = FontWeight.Bold, fontSize = 12.sp, maxLines = 1) }
                Text("Channel ${c.number}", color = TColors.Muted2, fontSize = 13.sp)
            }
            Text(p.title, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 34.sp else 26.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(meta + tail, color = TColors.Muted2, fontSize = if (tv) 15.sp else 13.sp, maxLines = 3, overflow = TextOverflow.Ellipsis)
            RedBar(GuideLayout.progress(p, now), Modifier.clip(RoundedCornerShape(2.dp)).widthIn(max = 520.dp), 4.dp)
            FlowRow(Modifier.focusGroup().padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                TButton("Watch live", { onWatch(c.id) }, Modifier.focusRequester(focus), primary = true)
                if (canRecord) TButton(if (recorded || p.recordingState != null) "Recording scheduled" else "Record", { onRecord(p) }, enabled = !recorded && p.recordingState == null)
                c.network?.let { n -> TButton("More on ${n.name}", { onNetwork(n.id) }) }
            }
        }
    }
}

/** A network tile: its logo on its colour, name, counts and a few pictures of what is on. */
@Composable
private fun NetworkTile(n: LiveNetwork, onOpen: (String) -> Unit) {
    val tv = LocalIsTv.current
    val colour = networkColour(n.colour)
    Column(
        Modifier.width(if (tv) 220.dp else 170.dp).tvClickable(16f, tv) { onOpen(n.id) }.clip(RoundedCornerShape(16.dp))
            .background(Brush.verticalGradient(listOf(colour.copy(alpha = 0.45f), colour.copy(alpha = 0.18f)))).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        NetworkMark(n, if (tv) 40.dp else 34.dp, showName = true)
        Text(n.name, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(LiveNetworksLogic.counts(n), color = TColors.Muted2, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (n.thumbs.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            n.thumbs.take(3).forEach { t ->
                val u = programmeUrl(t)
                var bad by remember(u) { mutableStateOf(false) }
                Box(Modifier.weight(1f).aspectRatio(16f / 9f).clip(RoundedCornerShape(4.dp)).background(if (bad || u == null) Color.Transparent else Color(0x33000000))) {
                    if (u != null && !bad) AsyncImage(u, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop, onError = { bad = true })
                }
            }
        }
    }
}

@Composable
private fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(text, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (LocalIsTv.current) 22.sp else 19.sp, modifier = modifier)
}

/** Live TV's front page: Networks. */
@Composable
fun NetworksTab(vm: NetworksVm, channelsVm: ChannelsVm, onWatch: (String) -> Unit, onOpenNetwork: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val billboardFocus = remember { FocusRequester() }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    // keep now/next and the progress lines fresh while the page is open
    LaunchedEffect(Unit) { var n = 0; while (true) { delay(30_000); now = System.currentTimeMillis(); if (++n % 2 == 0) vm.refresh() } }
    val searching = channelsVm.query.isNotBlank()
    LaunchedEffect(vm.message) { if (vm.message != null) { delay(4000); vm.message = null } }
    val state = vm.state
    val networks = (state as? Load.Ok)?.value.orEmpty()
    val shown = networks.filter { it.preview.isNotEmpty() }
    val featured = remember(networks, now / 60_000) { LiveNetworksLogic.pickFeatured(networks.flatMap { it.preview }, now) }
    LaunchedEffect(featured?.channel?.id, searching) { if (tv && featured != null && !searching) runCatching { billboardFocus.requestFocus() } }
    // one list for the whole page, the search field first, so it scrolls away with the rest
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 8.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(if (tv) 18.dp else 16.dp)) {
        item { TTextField(channelsVm.query, channelsVm::onQuery, "Find a channel by name or number", Modifier.padding(horizontal = pad).widthIn(max = 640.dp)) }
        if (searching) {
            val list = channelsVm.state
            when (list) {
                is Load.Err -> item { Box(Modifier.fillMaxWidth().height(260.dp)) { ErrorView(list.message, channelsVm::refresh) } }
                is Load.Loading -> item { Spinner(Modifier.height(200.dp)) }
                is Load.Ok -> channelRows(channelsVm, list.value, onWatch, tv, null, pad)
            }
            return@LazyColumn
        }
        when (state) {
            is Load.Err -> item { Box(Modifier.fillMaxWidth().height(260.dp)) { ErrorView(state.message, vm::refresh) } }
            is Load.Loading -> item { Spinner(Modifier.height(200.dp)) }
            is Load.Ok -> {
                if (networks.isEmpty()) item { Text("No channels yet. Add a tuner on your server.", color = TColors.Muted, modifier = Modifier.padding(pad)) }
                item { Text(LiveNetworksLogic.subtitle(networks), color = TColors.Muted2, fontSize = if (tv) 15.sp else 13.sp, modifier = Modifier.padding(horizontal = pad)) }
                featured?.let { f ->
                    item {
                        OnNowBillboard(f, now, vm.canRecord, f.programme.id in vm.recorded, onWatch, vm::record, onOpenNetwork, billboardFocus)
                        vm.message?.let { Text(it, color = LocalAccent.current, fontSize = 13.sp, modifier = Modifier.padding(horizontal = pad, vertical = 6.dp)) }
                    }
                }
                if (networks.isNotEmpty()) item {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        SectionTitle("Networks", Modifier.padding(horizontal = pad))
                        LazyRow(contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            items(networks, key = { it.id }) { n -> NetworkTile(n, onOpenNetwork) }
                        }
                    }
                }
                items(shown, key = { "shelf-${it.id}" }) { n ->
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Row(Modifier.padding(horizontal = pad), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            NetworkMark(n, 26.dp)
                            SectionTitle(n.name, Modifier.weight(1f, fill = false))
                            Spacer(Modifier.weight(1f))
                            Text(
                                "See all ${"%,d".format(n.channelCount)}" + if (tv) (if (n.channelCount == 1) " channel" else " channels") else "",
                                color = TColors.Text, fontSize = 13.sp, fontWeight = FontWeight.Medium,
                                modifier = Modifier.tvClickable(999f, tv) { onOpenNetwork(n.id) }.clip(CircleShape).background(TColors.Fill).padding(horizontal = 12.dp, vertical = 7.dp),
                            )
                        }
                        LazyRow(Modifier.focusGroup(), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            items(n.preview, key = { it.id }) { c -> LiveCard(c, now, onWatch) }
                        }
                    }
                }
            }
        }
    }
}

/** One network's own page: its channels with what is on now and next, a search and its categories. */
@Composable
fun LiveNetworkScreen(vm: NetworkVm, networks: List<LiveNetwork>, onWatch: (String) -> Unit, onOpenNetwork: (String) -> Unit, onBack: () -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    BackHandler { onBack() }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) { while (true) { delay(30_000); now = System.currentTimeMillis(); vm.refresh() } }
    LaunchedEffect(vm.message) { if (vm.message != null) { delay(4000); vm.message = null } }
    val net = (vm.head as? Load.Ok)?.value ?: networks.firstOrNull { it.id == vm.id }
    val colour = networkColour(net?.colour)
    Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(colour.copy(alpha = 0.22f), Color.Transparent), endY = 700f))) {
        Column(Modifier.fillMaxSize().padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.padding(horizontal = pad).focusGroup(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Chip("‹ Live TV", false, onClick = onBack)
                Text("Networks", color = TColors.Muted2, fontSize = 13.sp)
            }
            Row(Modifier.padding(horizontal = pad), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                net?.let { NetworkMark(it, if (tv) 56.dp else 44.dp, showName = true) }
                Column(Modifier.weight(1f)) {
                    ScreenTitle(net?.name ?: " ")
                    Text(net?.let { "${"%,d".format(it.channelCount)} ${if (it.channelCount == 1) "channel" else "channels"} · ${it.onNowCount} on now" } ?: " ", color = TColors.Muted2, fontSize = 13.sp)
                }
            }
            if (networks.size > 1) Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = pad).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                networks.forEach { n -> Chip(n.name, n.id == vm.id) { if (n.id != vm.id) onOpenNetwork(n.id) } }
            }
            if (vm.categories.size > 1 || (net?.channelCount ?: 0) > 30) {
                TTextField(vm.query, vm::onQuery, "Find a channel in ${net?.name ?: "this network"}", Modifier.padding(horizontal = pad).widthIn(max = 640.dp))
            }
            if (vm.categories.size > 1) Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = pad).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Chip("All", vm.category == null) { vm.chooseCategory(null) }
                vm.categories.take(24).forEach { c -> Chip("${c.name} ${c.count}", vm.category == c.name) { vm.chooseCategory(if (vm.category == c.name) null else c.name) } }
            }
            val head = vm.head
            when {
                head is Load.Err && vm.channels.isEmpty() -> ErrorView(head.message, vm::refresh)
                head is Load.Loading && vm.channels.isEmpty() -> Spinner()
                else -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = pad, end = pad, top = 4.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    item { SectionTitle((vm.category ?: "On now") + if (vm.category != null || vm.query.isNotBlank()) " · ${"%,d".format(vm.total)}" else "") }
                    vm.message?.let { m -> item { Text(m, color = LocalAccent.current, fontSize = 13.sp) } }
                    if (vm.channels.isEmpty()) item { Text(if (vm.query.isNotBlank()) "No channel matches \"${vm.query.trim()}\"." else "No channels here.", color = TColors.Muted) }
                    itemsIndexed(vm.channels, key = { _, c -> c.id }) { i, c ->
                        if (i >= vm.channels.size - 10) LaunchedEffect(vm.channels.size) { vm.loadMore() }
                        OnNowRow(c, now, vm.canRecord, onWatch, vm::record)
                    }
                    if (vm.loadingMore) item { Spinner(Modifier.height(60.dp)) }
                }
            }
        }
    }
}

/** A channel on a network's page: the card, what is airing in words, what is next, and Watch / Record. */
@Composable
private fun OnNowRow(c: Channel, now: Long, canRecord: Boolean, onWatch: (String) -> Unit, onRecord: (Programme) -> Unit) {
    val tv = LocalIsTv.current
    val p = LiveNetworksLogic.airing(c, now)
    val phone = !tv
    val colour = networkColour(c.network?.colour)
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(18.dp)).background(colour.copy(alpha = 0.14f)).padding(10.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        LiveCardArt(c, p, now, Modifier.width(if (phone) 130.dp else 220.dp).tvClickable(12f, tv) { onWatch(c.id) })
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (p != null) LiveBadge()
                Text(if (p != null) "until ${at(p.stop)}" else "No guide data", color = TColors.Muted2, fontSize = 12.sp)
            }
            p?.let { Text(it.title, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 18.sp else 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            p?.let { (it.subtitle ?: it.episodeNum)?.takeIf { s -> s != it.title }?.let { s -> Text(s, color = TColors.Muted2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) } }
            Text("${c.number} · ${c.name}" + (c.region?.let { " · $it" } ?: ""), color = TColors.Muted2, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            c.next?.let { Text("Then at ${at(it.start)} · ${it.title}", color = TColors.Dim, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            Row(Modifier.focusGroup().padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TButton("Watch", { onWatch(c.id) }, primary = true)
                if (canRecord && p != null) TButton(if (p.recordingState != null) "Recording" else "Record", { onRecord(p) }, enabled = p.recordingState == null)
            }
        }
    }
}

/** The 16:9 picture of a channel's airing, with its progress line. */
@Composable
private fun LiveCardArt(c: Channel, p: Programme?, now: Long, modifier: Modifier) {
    val colour = networkColour(c.network?.colour)
    Box(modifier.aspectRatio(16f / 9f).clip(RoundedCornerShape(12.dp)).background(colour.copy(alpha = 0.4f))) {
        val pic = programmeUrl(p?.icon)
        if (pic != null) AsyncImage(pic, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else LiveLogo(c.id, c.logo, Modifier.align(Alignment.Center).fillMaxSize(0.6f)) { Text(c.name, fontWeight = FontWeight.Bold, fontSize = 13.sp, maxLines = 2) }
        if (p != null) RedBar(GuideLayout.progress(p, now), Modifier.align(Alignment.BottomCenter))
    }
}
