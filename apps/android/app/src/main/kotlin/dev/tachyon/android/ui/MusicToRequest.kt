package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.lifecycle.viewModelScope
import coil3.compose.AsyncImage
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.MusicAlbum
import dev.tachyon.android.data.MusicAlbumPage
import dev.tachyon.android.data.MusicArtistPage
import dev.tachyon.android.data.MusicLogic
import dev.tachyon.android.data.MusicSong
import dev.tachyon.android.data.loading
import kotlinx.coroutines.launch

// An artist's or album's page for music the server doesn't have (Discover and Search open these):
// their most played songs, albums and singles, and Request for each album or single song.

/** Opens an artist's or album's page to request from (set up in Root, used by Discover and Search). */
data class MusicToRequestNav(val openArtist: (String) -> Unit = {}, val openAlbum: (String) -> Unit = {})
val LocalMusicToRequest = compositionLocalOf { MusicToRequestNav() }

class MusicToRequestVm(private val app: AppContainer, val mbid: String, val album: Boolean) : androidx.lifecycle.ViewModel() {
    var artist by mutableStateOf<Load<MusicArtistPage>>(Load.Loading); private set
    var albumPage by mutableStateOf<Load<MusicAlbumPage>>(Load.Loading); private set
    /** What was asked for on this page: "artist", "album" or a song's id, to its status. */
    var asked by mutableStateOf<Map<String, String>>(emptyMap()); private set
    var pending by mutableStateOf<String?>(null); private set
    var error by mutableStateOf<String?>(null); private set

    init { refresh() }

    fun refresh() {
        viewModelScope.launch {
            if (album) albumPage = loading { app.api.musicAlbumPage(mbid) } else artist = loading { app.api.musicArtistPage(mbid) }
        }
    }

    fun request(kind: String, id: String, key: String) {
        if (pending != null) return
        pending = key
        error = null
        viewModelScope.launch {
            runCatching { app.api.requestMusic(kind, id, watch = kind == "artist") }
                .onSuccess { asked = asked + (key to it.status) }
                .onFailure { error = it.message ?: "Request failed." }
            pending = null
        }
    }
}

@Composable
private fun MusicArt(url: String?, size: Dp, round: Boolean = false) {
    Box(Modifier.size(size).clip(if (round) CircleShape else RoundedCornerShape(8.dp)).background(TColors.Surface2)) {
        if (!url.isNullOrBlank()) AsyncImage(model = url, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.matchParentSize())
    }
}

/** In the library, already asked for (its status), or a Request button. */
@Composable
private fun RequestState(inLibrary: Boolean, requested: String?, label: String, busy: Boolean, primary: Boolean = false, onRequest: () -> Unit) {
    when {
        inLibrary -> Text("In your library", color = TColors.Ready, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
        requested != null -> Text(MusicLogic.statusLabel(requested), color = LocalAccent.current, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
        primary -> TButton(if (busy) "Requesting…" else label, onRequest, primary = true, enabled = !busy)
        else -> SmallPill(if (busy) "Requesting…" else label, TIcons.Plus, onRequest)
    }
}

@Composable
private fun SongLine(vm: MusicToRequestVm, song: MusicSong, n: Int, withAlbum: Boolean) {
    val tv = LocalIsTv.current
    Row(
        Modifier.fillMaxWidth().padding(vertical = if (tv) 10.dp else 8.dp).semantics(mergeDescendants = false) {},
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("$n", color = TColors.Ink3, fontSize = if (tv) 18.sp else 14.sp, modifier = Modifier.width(if (tv) 36.dp else 24.dp))
        if (withAlbum) MusicArt(song.cover, if (tv) 64.dp else 44.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(song.title, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 18.sp else 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val meta = song.meta(withAlbum)
            if (meta.isNotEmpty()) Text(meta, color = TColors.Ink2, fontSize = if (tv) 14.sp else 12.5.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        RequestState(song.inLibrary, vm.asked[song.id] ?: song.requested, "Request", vm.pending == song.id) { vm.request("track", song.id, song.id) }
    }
}

@Composable
private fun AlbumCard(a: MusicAlbum, onOpen: () -> Unit) {
    val tv = LocalIsTv.current
    val w = if (tv) 180.dp else 140.dp
    val tag = if (a.inLibrary) "In your library" else a.requested?.let(MusicLogic::statusLabel)
    Column(Modifier.width(w).tvClickable(10f, tv, onOpen).semantics(mergeDescendants = true) { contentDescription = listOfNotNull(a.title, a.year?.toString(), tag).joinToString(", ") }, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Box {
            MusicArt(a.cover, w)
            tag?.let { CardTag(it, Modifier.align(Alignment.BottomStart)) }
        }
        Text(a.title, fontWeight = FontWeight.SemiBold, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(listOfNotNull(a.year?.toString(), a.type.takeIf { it != "Album" && it.isNotBlank() }).joinToString(" · "), color = TColors.Ink2, fontSize = 12.sp, maxLines = 1)
    }
}

@Composable
private fun AlbumsRow(title: String, albums: List<MusicAlbum>) {
    if (albums.isEmpty()) return
    val nav = LocalMusicToRequest.current
    val pad = screenPad()
    Section(title) {
        LazyRow(Modifier.focusGroup(), contentPadding = PaddingValues(horizontal = pad, vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            items(albums, key = { it.mbid }) { a -> AlbumCard(a) { nav.openAlbum(a.mbid) } }
        }
    }
}

@Composable
private fun Header(image: String?, round: Boolean, title: String, meta: String, action: @Composable () -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val art = @Composable { MusicArt(image, if (tv) 200.dp else 140.dp, round) }
    val text = @Composable {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(title, fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 44.sp else 30.sp, lineHeight = if (tv) 46.sp else 32.sp, modifier = Modifier.semantics { heading() })
            if (meta.isNotEmpty()) Text(meta, color = TColors.Ink2, fontSize = if (tv) 17.sp else 14.sp)
            Box(Modifier.padding(top = 4.dp)) { action() }
        }
    }
    if (tv) Row(Modifier.padding(horizontal = pad), horizontalArrangement = Arrangement.spacedBy(24.dp), verticalAlignment = Alignment.Bottom) { art(); text() }
    else Column(Modifier.padding(horizontal = pad), verticalArrangement = Arrangement.spacedBy(16.dp)) { art(); text() }
}

@Composable
fun MusicArtistToRequestScreen(vm: MusicToRequestVm) {
    val pad = screenPad()
    val tv = LocalIsTv.current
    when (val s = vm.artist) {
        Load.Loading -> Spinner()
        is Load.Err -> ErrorView(s.message, vm::refresh)
        is Load.Ok -> {
            val p = s.value
            LazyColumn(Modifier.fillMaxSize().focusGroup(), contentPadding = PaddingValues(top = LocalTopInset.current + 16.dp, bottom = if (tv) 40.dp else 120.dp), verticalArrangement = Arrangement.spacedBy(20.dp)) {
                item {
                    Header(p.artist.image, true, p.artist.name, listOfNotNull("Artist", p.artist.disambiguation, p.artist.country).joinToString(" · ")) {
                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            val asked = vm.asked["artist"] ?: p.requested
                            RequestState(false, asked, "Request every album", vm.pending == "artist", primary = true) { vm.request("artist", p.artist.mbid, "artist") }
                            if (asked == null) Text("And new ones as they come out", color = TColors.Ink2, fontSize = 12.5.sp)
                            vm.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
                        }
                    }
                }
                if (p.songs.isNotEmpty()) {
                    item { Text("Popular songs", style = androidx.compose.material3.MaterialTheme.typography.headlineMedium, modifier = Modifier.padding(horizontal = pad)) }
                    itemsIndexed(p.songs, key = { _, it -> it.id }) { i, song -> Box(Modifier.padding(horizontal = pad)) { SongLine(vm, song, i + 1, true) } }
                }
                item { AlbumsRow("Albums", p.albums) }
                item { AlbumsRow("Singles and EPs", p.singles) }
                item { AlbumsRow("Live, compilations and soundtracks", p.otherAlbums) }
                if (p.songs.isEmpty() && p.albums.isEmpty() && p.singles.isEmpty() && p.otherAlbums.isEmpty()) {
                    item { Text("MusicBrainz lists nothing by them yet.", color = TColors.Ink2, modifier = Modifier.padding(horizontal = pad)) }
                }
            }
        }
    }
}

@Composable
fun MusicAlbumToRequestScreen(vm: MusicToRequestVm) {
    val pad = screenPad()
    val tv = LocalIsTv.current
    when (val s = vm.albumPage) {
        Load.Loading -> Spinner()
        is Load.Err -> ErrorView(s.message, vm::refresh)
        is Load.Ok -> {
            val p = s.value
            val meta = listOfNotNull(p.album.artist.ifBlank { null }, p.album.year?.toString(), p.album.type.ifBlank { null }, p.songs.size.takeIf { it > 0 }?.let { "$it songs" }).joinToString(" · ")
            LazyColumn(Modifier.fillMaxSize().focusGroup(), contentPadding = PaddingValues(top = LocalTopInset.current + 16.dp, bottom = if (tv) 40.dp else 120.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                item {
                    Header(p.album.cover, false, p.album.title, meta) {
                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            RequestState(p.album.inLibrary, vm.asked["album"] ?: p.album.requested, "Request album", vm.pending == "album", primary = true) { vm.request("album", p.album.mbid, "album") }
                            vm.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
                        }
                    }
                }
                if (p.songs.isNotEmpty()) {
                    item { Text("Songs", style = androidx.compose.material3.MaterialTheme.typography.headlineMedium, modifier = Modifier.padding(horizontal = pad)) }
                    itemsIndexed(p.songs, key = { i, it -> "${it.id}-$i" }) { i, song -> Box(Modifier.padding(horizontal = pad)) { SongLine(vm, song, song.position ?: (i + 1), false) } }
                }
            }
        }
    }
}
