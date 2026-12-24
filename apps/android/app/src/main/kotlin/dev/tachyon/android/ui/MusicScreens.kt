package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.audio.AudioHub
import dev.tachyon.android.audio.AudioState
import dev.tachyon.android.data.*
import dev.tachyon.android.util.Format

class MusicActions(
    val playAlbum: (albumId: String, shuffle: Boolean, startTrackId: String?) -> Unit,
    val playArtist: (artistId: String, shuffle: Boolean) -> Unit,
    val openAlbum: (String) -> Unit,
    val openArtist: (String) -> Unit,
    val playPlaylist: (playlistId: String, shuffle: Boolean, startTrackId: String?) -> Unit = { _, _, _ -> },
    val openPlaylist: (String) -> Unit = {},
)

/** Opens a music playlist from anywhere (the import cards in Requests). */
val LocalOpenMusicPlaylist = androidx.compose.runtime.staticCompositionLocalOf<(String) -> Unit> { {} }

@Composable
fun AlbumTile(a: AlbumCard, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    val size = if (tv) 130.dp else 150.dp
    Column(Modifier.width(size), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        ArtBox(a.art, a.title, ArtKind.Poster, Modifier.size(size).rememberFocus(focusKey("album", a.id)).tvClickable(12f, tv, onClick), titleSize = 14)
        Text(a.title, fontWeight = FontWeight.SemiBold, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(listOfNotNull(a.artist.takeIf { it.isNotBlank() }, a.year?.toString()).joinToString(" · "), color = TColors.Muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
fun MusicScreen(albums: PagedListVm<AlbumCard>, artists: PagedListVm<ArtistCard>, actions: MusicActions, picks: PicksVm? = null, playlists: MusicPlaylistsVm? = null) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    // -1: For you (picks), 0: albums, 1: artists, 2: playlists
    var tab by rememberSaveable { mutableStateOf(if (picks != null) -1 else 0) }
    LaunchedEffect(tab) { if (tab == 2) playlists?.refresh() }
    val albumsState = rememberGridPaging(albums::loadMore, albums.items.size)
    val artistsState = rememberGridPaging(artists::loadMore, artists.items.size)
    val cell = if (tv) 130.dp else 150.dp
    LazyVerticalGrid(
        state = if (tab == 0) albumsState else artistsState,
        columns = GridCells.Adaptive(cell), modifier = Modifier.fillMaxSize().holdSides(),
        contentPadding = PaddingValues(start = pad, end = pad, top = 12.dp, bottom = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                ScreenTitle("Music")
                Row(Modifier.weight(1f).focusGroup().horizontalScroll(androidx.compose.foundation.rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (picks != null) Chip("For you", tab == -1) { tab = -1 }
                    Chip("Albums", tab == 0) { tab = 0 }; Chip("Artists", tab == 1) { tab = 1 }
                    if (playlists != null) Chip("Playlists", tab == 2) { tab = 2 }
                }
            }
        }
        if (tab == -1 && picks != null) {
            item(span = { GridItemSpan(maxLineSpan) }) { MusicPicksSection(picks, actions.openAlbum) }
        } else if (tab == 2 && playlists != null) {
            items((playlists.playlists as? Load.Ok)?.value.orEmpty(), key = { "pl-" + it.id }) { p -> PlaylistTile(p) { actions.openPlaylist(p.id) } }
            item(span = { GridItemSpan(maxLineSpan) }) { MusicPlaylistsHeader(playlists, actions.openPlaylist) }
        } else if (tab == 0) {
            items(albums.items, key = { it.id }) { a -> AlbumTile(a) { actions.openAlbum(a.id) } }
            pagedFooter(albums.loading, albums.error, albums.items.isEmpty(), "No albums yet. The server tags new music in the background.", albums::loadMore)
        } else if (tab == 1) {
            items(artists.items, key = { it.id }) { a ->
                Column(Modifier.width(cell), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    ArtBox(a.art, a.name, ArtKind.Poster, Modifier.size(cell).rememberFocus(focusKey("artist", a.id)).tvClickable(999f, tv) { actions.openArtist(a.id) }, corner = 999.dp, titleSize = 14)
                    Text(a.name, fontWeight = FontWeight.SemiBold, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(a.meta.ifBlank { "${a.albumCount} albums" }, color = TColors.Muted, fontSize = 12.sp, maxLines = 1)
                }
            }
            pagedFooter(artists.loading, artists.error, artists.items.isEmpty(), "No artists yet.", artists::loadMore)
        }
    }
}

@Composable
fun AlbumScreen(vm: LoadVm<AlbumDetail>, actions: MusicActions, playlists: MusicPlaylistsVm? = null) {
    val tv = LocalIsTv.current
    var addTo by remember { mutableStateOf<List<String>?>(null) }
    addTo?.let { ids -> if (playlists != null) AddToPlaylistDialog(playlists, ids) { addTo = null } }
    val pad = screenPad()
    val focus = remember { FocusRequester() }
    LaunchedEffect(vm.state is Load.Ok) { if (tv) runCatching { focus.requestFocus() } }
    LoadView(vm.state, vm::refresh) { a ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            item {
                Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.Bottom) {
                    ArtBox(a.art, a.title, ArtKind.Poster, Modifier.size(if (tv) 160.dp else 130.dp), titleSize = 14)
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        ScreenTitle(a.title)
                        Text(a.artist, color = LocalAccent.current, fontSize = 15.sp, modifier = Modifier.then(if (a.artistId != null) Modifier.tvClickable(6f, tv) { actions.openArtist(a.artistId) } else Modifier))
                        Text(listOfNotNull(a.year?.toString(), a.genre, "${a.trackCount} tracks", Format.runtime(a.durationMs)).joinToString(" · "), color = TColors.Muted, fontSize = 13.sp)
                    }
                }
            }
            item {
                Row(Modifier.focusGroup().padding(vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TButton("Play", { actions.playAlbum(a.id, false, null) }, Modifier.focusRequester(focus), primary = true)
                    TButton("Shuffle", { actions.playAlbum(a.id, true, null) })
                    if (playlists != null) TButton("Add to playlist", { addTo = a.tracks.map { it.id } })
                    if (!tv) {
                        val context = androidx.compose.ui.platform.LocalContext.current
                        val server = LocalMedia.current.base
                        TButton("Share", { dev.tachyon.android.data.ShareLink.share(context, server, "album", a.id, a.title) })
                    }
                }
            }
            items(a.tracks, key = { it.id }) { t ->
                Row(
                    Modifier.fillMaxWidth().focusGroup().clip(RoundedCornerShape(10.dp)).background(TColors.Surface).padding(horizontal = 12.dp, vertical = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically,
                ) {
                    Row(
                        Modifier.weight(1f).tvClickable(10f, tv) { actions.playAlbum(a.id, false, t.id) }.padding(vertical = 6.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text((if (a.discs > 1) "${t.disc}." else "") + (t.track?.toString() ?: "-"), color = TColors.Dim, fontSize = 13.sp, modifier = Modifier.width(36.dp))
                        Column(Modifier.weight(1f)) {
                            Text(t.title, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            if (t.artist.isNotBlank() && t.artist != a.artist) Text(t.artist, color = TColors.Muted, fontSize = 12.sp, maxLines = 1)
                        }
                        t.durationMs?.let { Text(Format.clock(it), color = TColors.Muted, fontSize = 13.sp) }
                    }
                    if (playlists != null) Chip("+ Playlist", false) { addTo = listOf(t.id) }
                }
            }
        }
    }
}

@Composable
fun ArtistScreen(vm: LoadVm<ArtistDetail>, actions: MusicActions) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val focus = remember { FocusRequester() }
    LaunchedEffect(vm.state is Load.Ok) { if (tv) runCatching { focus.requestFocus() } }
    LoadView(vm.state, vm::refresh) { a ->
        LazyVerticalGrid(
            columns = GridCells.Adaptive(if (tv) 130.dp else 150.dp), modifier = Modifier.fillMaxSize().holdSides(),
            contentPadding = PaddingValues(start = pad, end = pad, top = 12.dp, bottom = 32.dp),
            horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    ScreenTitle(a.name)
                    Text("${a.albumCount} albums · ${a.trackCount} tracks", color = TColors.Muted, fontSize = 13.sp)
                    Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        TButton("Play all", { actions.playArtist(a.id, false) }, Modifier.focusRequester(focus), primary = true)
                        TButton("Shuffle", { actions.playArtist(a.id, true) })
                    }
                }
            }
            items(a.albums, key = { it.id }) { al -> AlbumTile(al) { actions.openAlbum(al.id) } }
        }
    }
}

// ---- mini player and Now Playing ----

@Composable
fun MiniPlayer(hub: AudioHub, onOpen: () -> Unit) {
    val s = hub.state
    if (!s.hasMedia) return
    val tv = LocalIsTv.current
    Row(
        Modifier.fillMaxWidth().padding(horizontal = if (tv) 48.dp else 12.dp, vertical = 6.dp).glass(androidx.compose.foundation.shape.RoundedCornerShape(24.dp)).padding(horizontal = 12.dp, vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        ArtBox(Art(poster = s.artUrl), s.title, ArtKind.Poster, Modifier.size(40.dp), corner = 6.dp, showTitleWhenEmpty = false)
        Column(Modifier.weight(1f).tvClickable(8f, tv, onOpen)) {
            Text(s.title, fontWeight = FontWeight.SemiBold, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(s.chapterTitle ?: s.subtitle, color = TColors.Muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        TButton(if (s.playing) "Pause" else "Play", hub::toggle)
        TButton("Next", hub::next)
    }
}

@Composable
fun NowPlayingScreen(hub: AudioHub, onClose: () -> Unit) {
    val s = hub.state
    val tv = LocalIsTv.current
    val pad = screenPad()
    val focus = remember { FocusRequester() }
    LaunchedEffect(s.hasMedia) { if (tv) runCatching { focus.requestFocus() } }
    if (!s.hasMedia) {
        Column(Modifier.fillMaxSize().padding(pad), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
            Text("Nothing playing.", color = TColors.Muted); Spacer(Modifier.height(12.dp)); TButton("Back", onClose)
        }
        return
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(18.dp), verticalAlignment = Alignment.CenterVertically) {
                ArtBox(Art(poster = s.artUrl), s.title, ArtKind.Poster, Modifier.size(if (tv) 200.dp else 140.dp), titleSize = 16)
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(s.title, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 30.sp else 24.sp, maxLines = 3, overflow = TextOverflow.Ellipsis)
                    Text(s.subtitle, color = TColors.Muted2, fontSize = 16.sp)
                    s.chapterTitle?.let { Text(it, color = LocalAccent.current, fontSize = 14.sp) }
                }
            }
        }
        item { AudioSeek(s, hub::seekTo) }
        item {
            Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                if (s.bookId != null) TButton("-30s", { hub.seekBy(-30_000) })
                TButton("Previous", hub::previous)
                TButton(if (s.playing) "Pause" else "Play", hub::toggle, Modifier.focusRequester(focus), primary = true)
                TButton("Next", hub::next)
                if (s.bookId != null) TButton("+30s", { hub.seekBy(30_000) })
                TButton("Stop", { hub.stop(); onClose() })
            }
        }
        if (s.bookId != null && hub.chapters.isNotEmpty()) {
            item { Text("Chapters", style = androidx.compose.material3.MaterialTheme.typography.headlineMedium) }
            val current = AudioQueueLogic.chapterAt(hub.chapters, s.positionMs)
            items(hub.chapters, key = { it.index }) { ch ->
                Row(
                    Modifier.fillMaxWidth().tvClickable(10f, tv) { hub.seekToChapter(ch) }.clip(RoundedCornerShape(10.dp))
                        .background(if (ch.index == current?.index) LocalAccent.current.copy(alpha = 0.2f) else TColors.Surface).padding(12.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(ch.title.ifBlank { "Chapter ${ch.index + 1}" }, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    Text(Format.clock(ch.startMs), color = TColors.Muted, fontSize = 12.sp)
                }
            }
        } else if (s.titles.size > 1) {
            item { Text("Queue", style = androidx.compose.material3.MaterialTheme.typography.headlineMedium) }
            itemsIndexed(s.titles) { i, t ->
                Row(
                    Modifier.fillMaxWidth().tvClickable(10f, tv) { hub.skipTo(i) }.clip(RoundedCornerShape(10.dp))
                        .background(if (i == s.index) LocalAccent.current.copy(alpha = 0.2f) else TColors.Surface).padding(12.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Text("${i + 1}", color = TColors.Dim, fontSize = 12.sp, modifier = Modifier.width(28.dp))
                    Text(t, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
        item { TButton("Close", onClose) }
    }
}

@Composable
private fun AudioSeek(s: AudioState, onSeek: (Long) -> Unit) {
    val tv = LocalIsTv.current
    val accent = LocalAccent.current
    var width by remember { mutableIntStateOf(1) }
    var focused by remember { mutableStateOf(false) }
    var drag by remember { mutableStateOf<Float?>(null) }
    val frac = drag ?: PlaybackLogic.fraction(s.positionMs, s.durationMs)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Box(
            Modifier.fillMaxWidth().height(28.dp).onSizeChanged { width = it.width.coerceAtLeast(1) }.onFocusChanged { focused = it.isFocused }
                .pointerInput(s.durationMs) { detectTapGestures { o -> if (s.durationMs > 0) onSeek((o.x / size.width * s.durationMs).toLong()) } }
                .pointerInput(s.durationMs) {
                    detectHorizontalDragGestures(
                        onDragStart = { o -> drag = (o.x / size.width).coerceIn(0f, 1f) },
                        onDragEnd = { drag?.let { if (s.durationMs > 0) onSeek((it * s.durationMs).toLong()) }; drag = null },
                        onDragCancel = { drag = null },
                    ) { c, _ -> drag = (c.position.x / size.width).coerceIn(0f, 1f) }
                },
            contentAlignment = Alignment.CenterStart,
        ) {
            Box(Modifier.fillMaxWidth().height(4.dp).clip(CircleShape).background(Color0x40))
            Box(Modifier.fillMaxWidth(frac).height(4.dp).clip(CircleShape).background(accent))
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(Format.clock((frac * s.durationMs).toLong()), color = TColors.Muted, fontSize = 12.sp)
            Text(Format.clock(s.durationMs), color = TColors.Muted, fontSize = 12.sp)
        }
    }
}

private val Color0x40 = androidx.compose.ui.graphics.Color(0x40FFFFFF)
