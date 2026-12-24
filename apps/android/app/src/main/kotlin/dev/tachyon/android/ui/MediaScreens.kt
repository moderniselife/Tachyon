package dev.tachyon.android.ui

import android.annotation.SuppressLint
import android.webkit.WebView
import android.webkit.WebViewClient
import dev.tachyon.android.util.Handoff
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.*
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.viewmodel.compose.viewModel
import coil3.compose.AsyncImage
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import dev.tachyon.android.util.Format
import dev.tachyon.android.util.Urls
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.serializer

// ---- photos ----

@Composable
fun PhotosScreen(vm: PagedListVm<PhotoCard>, onOpen: (Int) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val media = LocalMedia.current
    val state = rememberGridPaging(vm::loadMore, vm.items.size)
    val headers = remember(vm.items) { PhotoLogic.headers(vm.items) }
    LazyVerticalGrid(
        state = state, columns = GridCells.Adaptive(if (tv) 120.dp else 104.dp), modifier = Modifier.fillMaxSize().holdSides(),
        contentPadding = PaddingValues(start = pad, end = pad, top = 12.dp, bottom = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) { ScreenTitle("Photos") }
        vm.items.forEachIndexed { i, p ->
            headers[i]?.let { label -> item(key = "h-$i", span = { GridItemSpan(maxLineSpan) }) { Text(label, style = androidx.compose.material3.MaterialTheme.typography.headlineMedium, modifier = Modifier.padding(top = 14.dp, bottom = 4.dp)) } }
            item(key = p.id) {
                AsyncImage(
                    Urls.media(media.base, p.thumb, media.token), p.name, contentScale = ContentScale.Crop,
                    modifier = Modifier.fillMaxWidth().aspectRatio(1f).tvClickable(4f, tv) { onOpen(i) }.clip(RoundedCornerShape(4.dp)).background(TColors.Surface2),
                )
            }
        }
        pagedFooter(vm.loading, vm.error, vm.items.isEmpty(), "No photos yet. The server reads dates in the background.", vm::loadMore)
    }
}

@Composable
fun PhotoViewer(vm: PagedListVm<PhotoCard>, start: Int, onClose: () -> Unit) {
    val media = LocalMedia.current
    val items = vm.items
    LaunchedEffect(items.isEmpty()) { if (items.isEmpty()) onClose() }
    if (items.isEmpty()) return
    val pager = rememberPagerState(initialPage = start.coerceIn(0, items.lastIndex)) { items.size }
    val scope = rememberCoroutineScope()
    val root = remember { FocusRequester() }
    var chrome by remember { mutableStateOf(true) }
    LaunchedEffect(Unit) { runCatching { root.requestFocus() } }
    LaunchedEffect(pager.currentPage) { if (pager.currentPage >= items.size - 6) vm.loadMore() }
    BackHandler(onBack = onClose)
    Box(
        Modifier.fillMaxSize().background(Color.Black).focusRequester(root).focusable().onPreviewKeyEvent { e ->
            if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
            when (e.key) {
                Key.DirectionRight -> { scope.launch { pager.animateScrollToPage((pager.currentPage + 1).coerceAtMost(items.lastIndex)) }; true }
                Key.DirectionLeft -> { scope.launch { pager.animateScrollToPage((pager.currentPage - 1).coerceAtLeast(0)) }; true }
                Key.DirectionCenter, Key.Enter -> { chrome = !chrome; true }
                else -> false
            }
        },
    ) {
        HorizontalPager(pager, Modifier.fillMaxSize()) { i ->
            val p = items[i]
            AsyncImage(
                Urls.media(media.base, PhotoLogic.largeUrl(p.id), media.token), p.name, contentScale = ContentScale.Fit,
                modifier = Modifier.fillMaxSize().tvClickable(0f, false) { chrome = !chrome },
            )
        }
        if (chrome) {
            val p = items[pager.currentPage.coerceIn(0, items.lastIndex)]
            Column(Modifier.align(Alignment.BottomStart).fillMaxWidth().background(Color(0x99000000)).padding(16.dp)) {
                Text(p.name, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(listOfNotNull(p.takenAt.take(10).takeIf { it.isNotBlank() }, p.folder.takeIf { it.isNotBlank() }, "${pager.currentPage + 1} / ${items.size}").joinToString("  ·  "), color = TColors.Muted2, fontSize = 12.sp)
            }
            TButton("Close", onClose, Modifier.align(Alignment.TopEnd).padding(12.dp))
        }
    }
}

// ---- books ----

private val bookKinds = listOf<Pair<String?, String>>(null to "All", "ebook" to "Ebooks", "comic" to "Comics", "audiobook" to "Audiobooks")

@Composable
fun BooksScreen(app: AppContainer, libraryId: String, onOpen: (BookCard) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    var kind by remember { mutableStateOf<String?>(null) }
    val vm: PagedListVm<BookCard> = viewModel(key = "books-$libraryId-$kind", factory = VmFactory { PagedListVm { c -> app.api.books(libraryId, kind, c) } })
    val picks: PicksVm = viewModel(key = "book-picks-$libraryId", factory = VmFactory { PicksVm(app, libraryId, books = true) })
    val state = rememberGridPaging(vm::loadMore, vm.items.size)
    LazyVerticalGrid(
        state = state, columns = GridCells.Adaptive(if (tv) 110.dp else 108.dp), modifier = Modifier.fillMaxSize().holdSides(),
        contentPadding = PaddingValues(start = pad, end = pad, top = 12.dp, bottom = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                ScreenTitle("Books", Modifier.padding(end = 12.dp))
                bookKinds.forEach { (k, label) -> Chip(label, kind == k) { kind = k } }
            }
        }
        if (kind == null) item(span = { GridItemSpan(maxLineSpan) }) { BookPicksSection(picks, onOpen) }
        itemsIndexed(vm.items, key = { _, b -> b.id }) { _, b ->
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                ArtBox(b.art, b.title, ArtKind.Poster, Modifier.fillMaxWidth().aspectRatio(2f / 3f).rememberFocus(focusKey("book", b.id)).tvClickable(10f, tv) { onOpen(b) }, corner = 10.dp, titleSize = 14) {
                    b.progress?.takeIf { it > 0 && !b.finished }?.let { ProgressBar(it.toFloat(), Modifier.align(Alignment.BottomCenter)) }
                }
                Text(b.title, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(b.author ?: b.meta, color = TColors.Muted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        pagedFooter(vm.loading, vm.error, vm.items.isEmpty(), "No books here yet.", vm::loadMore)
    }
}

@Composable
fun BookScreen(vm: BookVm, onListen: () -> Unit, onRead: (BookDetail) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val focus = remember { FocusRequester() }
    LaunchedEffect(vm.state is Load.Ok) { if (tv) runCatching { focus.requestFocus() } }
    LoadView(vm.state, vm::refresh) { b ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            item {
                Row(horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                    ArtBox(b.art, b.title, ArtKind.Poster, Modifier.width(if (tv) 150.dp else 120.dp).aspectRatio(2f / 3f), corner = 10.dp, titleSize = 14)
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        ScreenTitle(b.title)
                        b.author?.let { Text(it, color = LocalAccent.current, fontSize = 15.sp) }
                        b.series?.let { Text(it + (b.seriesIndex?.let { i -> " #${if (i % 1.0 == 0.0) i.toInt() else i}" } ?: ""), color = TColors.Muted2, fontSize = 13.sp) }
                        Text(listOfNotNull(b.format.uppercase().takeIf { it.isNotBlank() }, b.year?.toString(), b.pages?.let { "$it pages" }, Format.runtime(b.durationMs)).joinToString(" · "), color = TColors.Muted, fontSize = 13.sp)
                    }
                }
            }
            item {
                Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (b.kind == "audiobook") {
                        val resumed = AudioQueueLogic.resumeMs(b) > 0
                        TButton(if (resumed) "Resume listening" else "Listen", { vm.listen(b); onListen() }, Modifier.focusRequester(focus), primary = true)
                    } else TButton("Read", { onRead(b) }, Modifier.focusRequester(focus), primary = true)
                    if (!tv) {
                        val context = androidx.compose.ui.platform.LocalContext.current
                        val server = LocalMedia.current.base
                        TButton("Share", { dev.tachyon.android.data.ShareLink.share(context, server, "book", b.id, b.title) })
                    }
                }
            }
            b.progress?.takeIf { it > 0 }?.let { item { Text(if (b.finished) "Finished" else "${(it * 100).toInt()}% complete", color = TColors.Muted, fontSize = 13.sp) } }
            if (!b.description.isNullOrBlank() || !b.descriptionRich.isNullOrEmpty()) item { RichDescription(b.descriptionRich, b.description) }
            if (b.kind == "audiobook" && b.chapters.isNotEmpty()) {
                item { Text("${b.chapters.size} chapters", color = TColors.Muted, fontSize = 13.sp) }
            }
        }
    }
}

/**
 * Fallback reader for ebooks and comics: the web reader in a WebView. The session rides in the URL
 * fragment (`#handoff=<token>&profile=<id>`), which the web app consumes and strips; it is never sent
 * to the server.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun ReaderWebScreen(base: String, token: String?, profileId: String?, bookId: String, onClose: () -> Unit) {
    var web by remember { mutableStateOf<WebView?>(null) }
    BackHandler { web?.takeIf { it.canGoBack() }?.goBack() ?: onClose() }
    AndroidView(
        modifier = Modifier.fillMaxSize().background(Color.Black),
        factory = { ctx ->
            WebView(ctx).apply {
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                webViewClient = WebViewClient()
                web = this
                loadUrl(readerUrl(base, bookId, token, profileId))
            }
        },
        onRelease = { it.destroy() },
    )
}

fun readerUrl(base: String, bookId: String, token: String?, profileId: String?) = Handoff.readerUrl(base, bookId, token, profileId)
