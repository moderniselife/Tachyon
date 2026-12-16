package dev.tachyon.android.ui

import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.background
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.BookCard
import dev.tachyon.android.data.Library
import dev.tachyon.android.data.LibraryFilters
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.TitleCard

@Composable
fun LibraryScreen(vm: LibraryVm, libraries: List<Library>, libraryId: String, onSwitch: (String) -> Unit, onOpen: (TitleCard) -> Unit) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val state = rememberLazyGridState()
    val nearEnd by remember { derivedStateOf {
        val info = state.layoutInfo
        val last = info.visibleItemsInfo.lastOrNull()?.index ?: 0
        info.totalItemsCount > 0 && last >= info.totalItemsCount - 12
    } }
    LaunchedEffect(nearEnd, vm.items.size) { if (nearEnd) vm.loadMore() }

    LazyVerticalGrid(
        state = state,
        columns = GridCells.Adaptive(if (tv) 110.dp else 108.dp),
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = pad, end = pad, top = 12.dp, bottom = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (libraries.size > 1) {
                    LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = FocusRoom, horizontal = FocusRoom)) {
                        items(libraries, key = { it.id }) { l -> Chip(l.name + if (l.countLabel.isNotBlank()) "  ${l.countLabel}" else "", l.id == libraryId) { onSwitch(l.id) } }
                    }
                } else Text(vm.name ?: "Library", style = androidx.compose.material3.MaterialTheme.typography.headlineMedium)
                LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = FocusRoom, horizontal = FocusRoom)) {
                    // Binge ready and Returning describe shows; a film is neither.
                    val movies = libraries.firstOrNull { it.id == libraryId }?.kind == "movies"
                    items(LibraryFilters.all.filter { !movies || (it.first != "binge-ready" && it.first != "returning") }, key = { it.first }) { (k, label) -> Chip(label, vm.filter == k) { vm.applyFilter(k) } }
                }
                LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = FocusRoom, horizontal = FocusRoom), verticalAlignment = Alignment.CenterVertically) {
                    item { Text("Sort", color = TColors.Muted, fontSize = 13.sp, modifier = Modifier.padding(end = 4.dp)) }
                    items(LibraryFilters.sorts, key = { it.first }) { (k, label) -> Chip(label, vm.sort == k) { vm.applySort(k) } }
                }
            }
        }
        items(vm.items, key = { it.id }) { c -> PosterCard(c, { onOpen(c) }, Modifier.fillMaxWidth()) }
        if (vm.loading) item(span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.fillMaxWidth().height(64.dp)) { Spinner() } }
        vm.error?.let { err -> item(span = { GridItemSpan(maxLineSpan) }) { Column { Text(err, color = TColors.Muted2); TButton("Try again", vm::loadMore, primary = true) } } }
        if (vm.items.isEmpty() && !vm.loading && vm.error == null) item(span = { GridItemSpan(maxLineSpan) }) {
            Text("Nothing matches this filter.", color = TColors.Muted, modifier = Modifier.padding(vertical = 24.dp))
        }
    }
}

@Composable
fun SearchScreen(vm: SearchVm, onOpen: (TitleCard) -> Unit, onRequestIt: ((String) -> Unit)? = null, onPlay: (String) -> Unit = {}, onTellTaste: () -> Unit = {}, onWatchChannel: (String) -> Unit = {}, onOpenTmdb: (String, Long) -> Unit = { _, _ -> }, hasMusic: Boolean = false, hasBooks: Boolean = false, onOpenAlbum: (String) -> Unit = {}, onOpenBook: (BookCard) -> Unit = {}, onOpenArtist: (String) -> Unit = {}) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    // what the library doesn't have, only where requests are on
    val outside = if (onRequestIt != null) vm.outside else emptyList()
    // What Search looks through: Music, Audiobooks and E-books only where the server has them.
    val kinds = buildList {
        add("video" to "Films & shows")
        if (hasMusic) add("music" to "Music")
        if (hasBooks) { add("audiobook" to "Audiobooks"); add("ebook" to "E-books") }
    }
    val kind = if (kinds.any { it.first == vm.kind }) vm.kind else "video"
    val placeholder = when (kind) {
        "music" -> "Search artists and albums"
        "audiobook" -> "Search audiobooks and authors"
        "ebook" -> "Search e-books and authors"
        else -> "Search titles"
    }
    Column(Modifier.fillMaxSize().padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        TTextField(
            vm.query, vm::onQuery, placeholder,
            Modifier.padding(horizontal = pad).widthIn(max = 640.dp),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { vm.onQuery(vm.query) }),
        )
        // the chips stay while typing: the search keeps to the chosen kind
        if (kinds.size > 1) LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom)) {
            items(kinds, key = { it.first }) { (k, label) -> Chip(label, kind == k) { vm.chooseKind(k) } }
        }
        if (vm.query.isNotBlank() && kind != "video") {
            KindResults(vm, kind, onOpenAlbum, onOpenBook, onOpenArtist)
            return@Column
        }
        when (val r = vm.results) {
            null -> DiscoverSection(vm, onOpen, onPlay, onTellTaste, hasMusic, hasBooks, onOpenAlbum, onOpenBook, onOpenTmdb, kind = kind)
            is Load.Loading -> Spinner()
            is Load.Err -> ErrorView(r.message, { vm.onQuery(vm.query) })
            is Load.Ok -> if (r.value.isEmpty() && vm.channels.isEmpty() && outside.isEmpty()) Column(Modifier.padding(horizontal = pad), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("No results for \"${vm.query}\".", color = TColors.Muted)
                if (onRequestIt != null) TButton("Request it", { onRequestIt(vm.query.trim()) }, primary = true)
            } else
                LazyVerticalGrid(
                    columns = GridCells.Adaptive(if (tv) 110.dp else 108.dp), modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(start = pad, end = pad, top = 8.dp, bottom = 32.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    items(r.value, key = { it.id }) { c -> PosterCard(c, { onOpen(c) }, Modifier.fillMaxWidth()) }
                    if (outside.isNotEmpty()) {
                        item(key = "outside", span = { GridItemSpan(maxLineSpan) }) {
                            Column(Modifier.padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text("Not in the library", fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
                                LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(FocusRoom)) {
                                    items(outside, key = { "${it.mediaType}-${it.tmdbId}" }) { h -> OutsideCard(h) { onOpenTmdb(h.mediaType, h.tmdbId) } }
                                }
                            }
                        }
                    }
                    if (vm.channels.isNotEmpty()) {
                        item(key = "live-head", span = { GridItemSpan(maxLineSpan) }) {
                            Text(
                                "Live TV" + if (vm.channelTotal > vm.channels.size) "  ·  ${vm.channelTotal} channels" else "",
                                fontWeight = FontWeight.SemiBold, fontSize = 18.sp, modifier = Modifier.padding(top = 12.dp),
                            )
                        }
                        items(vm.channels, key = { "live-${it.id}" }, span = { GridItemSpan(maxLineSpan) }) { c ->
                            ChannelCard(c, onWatchChannel, Modifier.fillMaxWidth())
                        }
                    }
                }
        }
    }
}

/** Search with the Music, Audiobooks or E-books chip on: what the library has, then what can be
 *  requested (the same rows as the Requests screen). */
@Composable
private fun KindResults(vm: SearchVm, kind: String, onOpenAlbum: (String) -> Unit, onOpenBook: (BookCard) -> Unit, onOpenArtist: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    var status by remember { mutableStateOf(dev.tachyon.android.data.RequestsStatus()) }
    LaunchedEffect(Unit) { status = runCatching { vm.app.api.requestsStatus() }.getOrDefault(dev.tachyon.android.data.RequestsStatus()) }
    val musicReq: MusicRequestsVm = viewModel(key = "search-music-requests", factory = VmFactory { MusicRequestsVm(vm.app) })
    val bookReq: BookRequestsVm = viewModel(key = "search-book-requests", factory = VmFactory { BookRequestsVm(vm.app) })
    LaunchedEffect(kind, vm.query) {
        if (kind == "music") musicReq.onQuery(vm.query)
        else { if (bookReq.kind != kind) bookReq.chooseKind(kind); bookReq.onQuery(vm.query) }
    }
    val what = if (kind == "music") "music" else if (kind == "audiobook") "audiobooks" else "e-books"
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = pad, end = pad, top = 8.dp, bottom = 32.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (kind == "music") {
            when (val m = vm.music) {
                null, is Load.Loading -> item { Box(Modifier.fillMaxWidth().height(80.dp)) { Spinner() } }
                is Load.Err -> item { Text(m.message, color = TColors.Muted2) }
                is Load.Ok -> {
                    if (m.value.artists.isEmpty() && m.value.albums.isEmpty()) item { Text("No $what on the server matches “${vm.query.trim()}”.", color = TColors.Muted) }
                    items(m.value.artists, key = { "artist-${it.id}" }) { a ->
                        Row(Modifier.fillMaxWidth().tvClickable(10f, tv) { onOpenArtist(a.id) }.padding(vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                            ArtBox(a.art, a.name, ArtKind.Poster, Modifier.size(44.dp), corner = 22.dp, titleSize = 12)
                            Column { Text(a.name, fontWeight = FontWeight.SemiBold); Text(a.meta, color = TColors.Muted, fontSize = 12.sp) }
                        }
                    }
                    if (m.value.albums.isNotEmpty()) item(key = "albums") {
                        LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(vertical = FocusRoom)) {
                            items(m.value.albums, key = { it.id }) { a -> AlbumTile(a) { onOpenAlbum(a.id) } }
                        }
                    }
                }
            }
            if (status.music) musicRequestItems(musicReq, resultsOnly = true)
        } else {
            when (val b = vm.books) {
                null, is Load.Loading -> item { Box(Modifier.fillMaxWidth().height(80.dp)) { Spinner() } }
                is Load.Err -> item { Text(b.message, color = TColors.Muted2) }
                is Load.Ok -> {
                    if (b.value.isEmpty()) item { Text("No $what on the server match “${vm.query.trim()}”.", color = TColors.Muted) }
                    else item(key = "books") {
                        LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(vertical = FocusRoom)) {
                            items(b.value, key = { it.id }) { book ->
                                Column(Modifier.width(if (tv) 110.dp else 108.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    ArtBox(book.art, book.title, ArtKind.Poster, Modifier.fillMaxWidth().aspectRatio(2f / 3f).tvClickable(10f, tv) { onOpenBook(book) }, corner = 10.dp, titleSize = 14)
                                    Text(book.title, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                                    Text(book.author ?: book.meta, color = TColors.Muted, fontSize = 11.sp, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                                }
                            }
                        }
                    }
                }
            }
            if (status.books) bookRequestItems(bookReq, resultsOnly = true)
        }
    }
}

/** A search match the library doesn't have: its poster, marked Request (or Requested). */
@Composable
private fun OutsideCard(h: dev.tachyon.android.data.RequestHit, onClick: () -> Unit) =
    OutsideCard(h.title, h.year, h.poster, h.status in setOf("pending", "processing", "partial"), onClick)

/** A title the library doesn't have (a search match, or one Discover suggests to request). */
@Composable
fun OutsideCard(title: String, year: Int?, poster: String?, asked: Boolean, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    Column(Modifier.width(if (tv) 110.dp else 108.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Box(
            Modifier.fillMaxWidth().aspectRatio(2f / 3f).clip(androidx.compose.foundation.shape.RoundedCornerShape(8.dp)).background(TColors.Fill1)
                .tvClickable(8f, tv) { onClick() }
                .semantics { contentDescription = "${title}${year?.let { ", $it" } ?: ""}, not in the library" },
        ) {
            if (poster != null) coil3.compose.AsyncImage(model = poster, contentDescription = null, contentScale = androidx.compose.ui.layout.ContentScale.Crop, modifier = Modifier.matchParentSize())
            else Text(title, color = TColors.Ink2, fontSize = 12.sp, modifier = Modifier.align(Alignment.Center).padding(8.dp))
            Text(if (asked) "Requested" else "Request", color = TColors.Text, fontSize = 10.sp, fontWeight = FontWeight.SemiBold,
                modifier = Modifier.align(Alignment.BottomStart).padding(6.dp).background(TColors.Ground.copy(alpha = 0.78f), androidx.compose.foundation.shape.CircleShape).padding(horizontal = 7.dp, vertical = 3.dp))
        }
        Text(title, fontSize = 13.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        year?.let { Text(it.toString(), color = TColors.Muted, fontSize = 12.sp) }
    }
}
