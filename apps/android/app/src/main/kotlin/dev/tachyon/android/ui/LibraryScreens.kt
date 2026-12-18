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
import dev.tachyon.android.data.SearchEntry
import dev.tachyon.android.data.SearchMix
import dev.tachyon.android.data.SearchPill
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
            is Load.Ok -> if (SearchMix.titles(r.value, outside, vm.query).isEmpty() && vm.channels.isEmpty()) Column(Modifier.padding(horizontal = pad), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("No results for \"${vm.query}\".", color = TColors.Muted)
                if (onRequestIt != null) TButton("Request it", { onRequestIt(vm.query.trim()) }, primary = true)
            } else
                LazyVerticalGrid(
                    columns = GridCells.Adaptive(if (tv) 110.dp else 108.dp), modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(start = pad, end = pad, top = 8.dp, bottom = 32.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    // The library's titles and the ones that can only be requested, best match first.
                    val mixed = SearchMix.titles(r.value, outside, vm.query)
                    items(mixed, key = { e -> when (e) { is SearchEntry.Library -> "l-${e.item.id}"; is SearchEntry.Requestable -> "r-${e.item.mediaType}-${e.item.tmdbId}" } }) { e ->
                        when (e) {
                            is SearchEntry.Library -> PosterCard(e.item, { onOpen(e.item) }, Modifier.fillMaxWidth(), pill = SearchPill.Play)
                            is SearchEntry.Requestable -> OutsideCard(e.item) { onOpenTmdb(e.item.mediaType, e.item.tmdbId) }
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

/** Search with the Music, Audiobooks or E-books chip on: what the library has mixed with what can be
 *  requested, best match first, each marked Play, Request or Requested. */
@Composable
private fun KindResults(vm: SearchVm, kind: String, onOpenAlbum: (String) -> Unit, onOpenBook: (BookCard) -> Unit, onOpenArtist: (String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val toRequest = LocalMusicToRequest.current
    val what = if (kind == "music") "music" else if (kind == "audiobook") "audiobooks" else "e-books"
    val q = vm.query.trim()
    LazyVerticalGrid(
        columns = GridCells.Adaptive(if (tv) 110.dp else 108.dp), modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = pad, end = pad, top = 8.dp, bottom = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        if (kind == "music") {
            when (val m = vm.music) {
                null, is Load.Loading -> item(span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.fillMaxWidth().height(80.dp)) { Spinner() } }
                is Load.Err -> item(span = { GridItemSpan(maxLineSpan) }) { Text(m.message, color = TColors.Muted2) }
                is Load.Ok -> {
                    val artists = SearchMix.artists(m.value.artists, vm.askMusic?.artists.orEmpty(), q)
                    val albums = SearchMix.albums(m.value.albums, vm.askMusic?.albums.orEmpty(), q)
                    if (artists.isEmpty() && albums.isEmpty()) item(span = { GridItemSpan(maxLineSpan) }) { Text("No $what match “$q”.", color = TColors.Muted) }
                    items(artists, key = { e -> when (e) { is SearchEntry.Library -> "artist-${e.item.id}"; is SearchEntry.Requestable -> "ask-artist-${e.item.mbid}" } }, span = { GridItemSpan(maxLineSpan) }) { e ->
                        when (e) {
                            is SearchEntry.Library -> ArtistLine(e.item.name, e.item.meta, e.item.art, SearchPill.Play, "${e.item.name}, in the library") { onOpenArtist(e.item.id) }
                            is SearchEntry.Requestable -> {
                                val pill = SearchPill.forRequest(e.item.requested)
                                ArtistLine(e.item.name, listOfNotNull("Artist", e.item.disambiguation, e.item.country).joinToString(" · "), dev.tachyon.android.data.Art(), pill,
                                    "${e.item.name}, ${if (pill == SearchPill.Requested) "requested" else "not in the library, request it"}") { toRequest.openArtist(e.item.mbid) }
                            }
                        }
                    }
                    items(albums, key = { e -> when (e) { is SearchEntry.Library -> "album-${e.item.id}"; is SearchEntry.Requestable -> "ask-album-${e.item.mbid}" } }) { e ->
                        when (e) {
                            is SearchEntry.Library -> SearchTile(e.item.title, e.item.artist, SearchPill.Play, "${e.item.title} by ${e.item.artist}, in the library", 1f, art = e.item.art) { onOpenAlbum(e.item.id) }
                            is SearchEntry.Requestable -> {
                                val pill = SearchPill.forRequest(e.item.requested)
                                SearchTile(e.item.title, e.item.artist, pill, "${e.item.title} by ${e.item.artist}, ${if (pill == SearchPill.Requested) "requested" else "not in the library, request it"}", 1f, cover = e.item.cover) { toRequest.openAlbum(e.item.mbid) }
                            }
                        }
                    }
                }
            }
        } else {
            when (val b = vm.books) {
                null, is Load.Loading -> item(span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.fillMaxWidth().height(80.dp)) { Spinner() } }
                is Load.Err -> item(span = { GridItemSpan(maxLineSpan) }) { Text(b.message, color = TColors.Muted2) }
                is Load.Ok -> {
                    val books = SearchMix.books(b.value, vm.askBooks, q)
                    if (books.isEmpty()) item(span = { GridItemSpan(maxLineSpan) }) { Text("No $what match “$q”.", color = TColors.Muted) }
                    items(books, key = { e -> when (e) { is SearchEntry.Library -> "book-${e.item.id}"; is SearchEntry.Requestable -> "ask-book-${e.item.work}" } }) { e ->
                        when (e) {
                            is SearchEntry.Library -> SearchTile(e.item.title, e.item.author ?: e.item.meta, SearchPill.Play, listOfNotNull(e.item.title, e.item.author, "in the library").joinToString(", "), 2f / 3f, art = e.item.art) { onOpenBook(e.item) }
                            is SearchEntry.Requestable -> {
                                val pill = SearchPill.forRequest(vm.askedBooks[e.item.work] ?: e.item.requested)
                                SearchTile(e.item.title, e.item.author.orEmpty(), pill, listOfNotNull(e.item.title, e.item.author, if (pill == SearchPill.Requested) "requested" else "not in the library, request it").joinToString(", "), 2f / 3f, cover = e.item.cover) {
                                    if (pill != SearchPill.Requested) vm.requestBook(e.item)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ArtistLine(name: String, meta: String, art: dev.tachyon.android.data.Art, pill: SearchPill, description: String, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    Row(
        Modifier.fillMaxWidth().tvClickable(10f, tv, onClick).semantics(mergeDescendants = true) { contentDescription = description }.padding(vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        ArtBox(art, name, ArtKind.Poster, Modifier.size(44.dp), corner = 22.dp, titleSize = 12)
        Column(Modifier.weight(1f)) { Text(name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis); Text(meta, color = TColors.Muted, fontSize = 12.sp, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis) }
        SearchPillChip(pill)
    }
}

/** An album or book cover in the search grid: from the library (its art) or one to request (a cover picture), with its pill. */
@Composable
private fun SearchTile(title: String, subtitle: String, pill: SearchPill, description: String, aspect: Float, art: dev.tachyon.android.data.Art? = null, cover: String? = null, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (art != null) {
            ArtBox(art, title, ArtKind.Poster, Modifier.fillMaxWidth().aspectRatio(aspect).tvClickable(10f, tv, onClick).semantics(mergeDescendants = true) { contentDescription = description }, corner = 10.dp, titleSize = 14) {
                SearchPillChip(pill, Modifier.align(Alignment.BottomStart))
            }
        } else {
            Box(
                Modifier.fillMaxWidth().aspectRatio(aspect).clip(androidx.compose.foundation.shape.RoundedCornerShape(10.dp)).background(TColors.Fill1)
                    .tvClickable(10f, tv, onClick).semantics(mergeDescendants = true) { contentDescription = description },
            ) {
                if (!cover.isNullOrBlank()) coil3.compose.AsyncImage(model = cover, contentDescription = null, contentScale = androidx.compose.ui.layout.ContentScale.Crop, modifier = Modifier.matchParentSize())
                else Text(title, color = TColors.Ink2, fontSize = 12.sp, modifier = Modifier.align(Alignment.Center).padding(8.dp))
                SearchPillChip(pill, Modifier.align(Alignment.BottomStart))
            }
        }
        Text(title, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        if (subtitle.isNotBlank()) Text(subtitle, color = TColors.Muted, fontSize = 11.sp, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
    }
}

/** A search match the library doesn't have: its poster, marked Request (or Requested). */
@Composable
private fun OutsideCard(h: dev.tachyon.android.data.RequestHit, onClick: () -> Unit) =
    OutsideCard(h.title, h.year, h.poster, h.status in setOf("pending", "processing", "partial"), fill = true, onClick = onClick)

/** A title the library doesn't have (a search match, or one Discover suggests to request). */
@Composable
fun OutsideCard(title: String, year: Int?, poster: String?, asked: Boolean, fill: Boolean = false, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    Column((if (fill) Modifier.fillMaxWidth() else Modifier.width(if (tv) 110.dp else 108.dp)), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Box(
            Modifier.fillMaxWidth().aspectRatio(2f / 3f).clip(androidx.compose.foundation.shape.RoundedCornerShape(8.dp)).background(TColors.Fill1)
                .tvClickable(8f, tv) { onClick() }
                .semantics { contentDescription = "${title}${year?.let { ", $it" } ?: ""}, ${if (asked) "requested" else "not in the library, request it"}" },
        ) {
            if (poster != null) coil3.compose.AsyncImage(model = poster, contentDescription = null, contentScale = androidx.compose.ui.layout.ContentScale.Crop, modifier = Modifier.matchParentSize())
            else Text(title, color = TColors.Ink2, fontSize = 12.sp, modifier = Modifier.align(Alignment.Center).padding(8.dp))
            SearchPillChip(if (asked) dev.tachyon.android.data.SearchPill.Requested else dev.tachyon.android.data.SearchPill.Request, Modifier.align(Alignment.BottomStart))
        }
        Text(title, fontSize = 13.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        year?.let { Text(it.toString(), color = TColors.Muted, fontSize = 12.sp) }
    }
}
