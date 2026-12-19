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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import kotlinx.coroutines.launch

/** Picks for a music or books library, and requests made from them. */
class PicksVm(private val app: AppContainer, private val library: String, private val books: Boolean, val kind: String? = null) : ViewModel() {
    var music by mutableStateOf<Load<MusicPicks>>(Load.Loading); private set
    var book by mutableStateOf<Load<BookPicks>>(Load.Loading); private set
    /** What was requested here: id → status. */
    var asked by mutableStateOf<Map<String, String>>(emptyMap()); private set
    var error by mutableStateOf<String?>(null); private set
    /** The genre chip chosen on Discover (null is "For you") and how far "Something else" has walked. */
    var genre by mutableStateOf<String?>(null); private set
    var pick by mutableStateOf(0); private set

    init { refresh() }

    fun refresh() {
        viewModelScope.launch {
            if (books) book = loading { app.api.bookPicks(library, kind, genre, pick) } else music = loading { app.api.musicPicks(library, genre, pick) }
        }
    }

    fun chooseGenre(g: String?) { genre = g; pick = 0; refresh() }
    fun nextPick() { pick += 1; refresh() }
    fun surprise(genres: List<PicksGenre>) {
        genres.randomOrNull()?.let { genre = it.id }
        pick = (0..11).random()
        refresh()
    }

    fun requestArtist(mbid: String) = ask(mbid) { app.api.requestMusic("artist", mbid, watch = true).status }
    fun requestBook(work: String, kind: String) = ask("$work-$kind") { app.api.requestBook(kind, work).status }

    private fun ask(key: String, call: suspend () -> String) {
        if (asked.containsKey(key)) return
        error = null
        viewModelScope.launch {
            try { asked = asked + (key to call()) } catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (e: Throwable) { error = friendly(e) }
        }
    }
}

@Composable
private fun PickTitle(t: String) = Text(t, fontWeight = FontWeight.SemiBold, fontSize = if (LocalIsTv.current) 20.sp else 18.sp)

/** "For you" in a music library: rows of albums, and artists like yours to request. */
@Composable
fun MusicPicksSection(vm: PicksVm, openAlbum: (String) -> Unit, discover: Boolean = false) {
    when (val p = vm.music) {
        is Load.Loading -> Text("Finding picks…", color = TColors.Muted, fontSize = 13.sp)
        is Load.Err -> Text(p.message, color = TColors.Muted, fontSize = 13.sp)
        is Load.Ok -> Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
            if (discover) {
                PicksChips(p.value.genres, vm)
                p.value.empty?.let { EmptyPicks(it) }
                p.value.pick?.let { h ->
                    PickHeroCard(h.reason, vm::nextPick) { AlbumTile(h.item) { openAlbum(h.item.id) } }
                }
            }
            if (p.value.rows.isEmpty() && p.value.empty == null && p.value.requestRows.isNullOrEmpty()) Text("Play some music and picks for you will show up here.", color = TColors.Muted)
            val wanted = p.value.requestRows
            PickRequestRow.after(wanted, 0, p.value.rows.size).forEach { WantedRowView(it, vm, "music") }
            p.value.rows.forEachIndexed { i, r ->
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    PickTitle(r.title)
                    LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        items(r.items, key = { it.id }) { a -> AlbumTile(a) { openAlbum(a.id) } }
                    }
                }
                PickRequestRow.after(wanted, i + 1, p.value.rows.size).forEach { WantedRowView(it, vm, "music") }
            }
            if (wanted == null && p.value.suggestedArtists.isNotEmpty()) {
                PickTitle(p.value.suggestedTitle ?: "Artists you might like")
                vm.error?.let { Text(it, color = TColors.Muted, fontSize = 13.sp) }
                LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(p.value.suggestedArtists, key = { it.mbid }) { s ->
                        Column(Modifier.width(200.dp).clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(s.name, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            val st = vm.asked[s.mbid]
                            if (st != null) Text(MusicLogic.statusLabel(st), color = LocalAccent.current, fontSize = 13.sp)
                            else TButton("Request their albums", { vm.requestArtist(s.mbid) })
                        }
                    }
                }
            }
        }
    }
}

/** Book picks: more by your authors, next in your series, and books to request. */
@Composable
fun BookPicksSection(vm: PicksVm, onOpen: (BookCard) -> Unit, discover: Boolean = false) {
    val p = (vm.book as? Load.Ok)?.value ?: return
    val tv = LocalIsTv.current
    Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
        if (discover) {
            PicksChips(p.genres, vm)
            p.empty?.let { EmptyPicks(it) }
            p.pick?.let { h ->
                PickHeroCard(h.reason, vm::nextPick) {
                    Column(Modifier.width(110.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        ArtBox(h.item.art, h.item.title, ArtKind.Poster, Modifier.fillMaxWidth().aspectRatio(2f / 3f).rememberFocus(focusKey("pick", h.item.id)).tvClickable(10f, tv) { onOpen(h.item) }, corner = 10.dp, titleSize = 14)
                        Text(h.item.title, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
        val shelves = p.rows.filter { discover || it.id != "books-added" }
        val wanted = p.requestRows
        PickRequestRow.after(wanted, 0, shelves.size).forEach { WantedRowView(it, vm, vm.kind ?: "audiobook") }
        shelves.forEachIndexed { i, r ->
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                PickTitle(r.title)
                LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(r.items, key = { it.id }) { b ->
                        Column(Modifier.width(110.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            ArtBox(b.art, b.title, ArtKind.Poster, Modifier.fillMaxWidth().aspectRatio(2f / 3f).rememberFocus(focusKey("pick", b.id)).tvClickable(10f, tv) { onOpen(b) }, corner = 10.dp, titleSize = 14)
                            Text(b.title, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
            PickRequestRow.after(wanted, i + 1, shelves.size).forEach { WantedRowView(it, vm, vm.kind ?: "audiobook") }
        }
        if (wanted == null && p.suggestedBooks.isNotEmpty()) {
            PickTitle(p.suggestedTitle ?: "More by authors you read")
            vm.error?.let { Text(it, color = TColors.Muted, fontSize = 13.sp) }
            LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                items(p.suggestedBooks, key = { it.work }) { b ->
                    Column(Modifier.width(220.dp).clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(b.title, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        Text(BookLogic.meta(b.author, b.year), color = TColors.Muted2, fontSize = 12.sp)
                        val a = vm.asked["${b.work}-audiobook"]; val e = vm.asked["${b.work}-ebook"]
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            if (vm.kind != "ebook") {
                                if (a != null) Text("Audiobook: " + MusicLogic.statusLabel(a), color = LocalAccent.current, fontSize = 12.sp)
                                else TButton("Audiobook", { vm.requestBook(b.work, "audiobook") })
                            }
                            if (vm.kind != "audiobook") {
                                if (e != null) Text("E-book: " + MusicLogic.statusLabel(e), color = LocalAccent.current, fontSize = 12.sp)
                                else TButton("E-book", { vm.requestBook(b.work, "ebook") })
                            }
                        }
                    }
                }
            }
        }
    }
}

/** A row of artists or books the server doesn't have: pictures, each with a Request button
 *  under it (tapping the picture never sends a request). [form]: "music", "audiobook" or "ebook". */
@Composable
private fun WantedRowView(row: PickRequestRow, vm: PicksVm, form: String) {
    val tv = LocalIsTv.current
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        PickTitle(row.title)
        vm.error?.let { Text(it, color = TColors.Muted, fontSize = 13.sp) }
        LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(vertical = FocusRoom), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            items(row.items, key = { "${it.kind}-${it.id}" }) { item ->
                val artist = item.kind == "artist"
                val w = if (artist) (if (tv) 130.dp else 150.dp) else 110.dp
                val key = if (artist) item.id else "${item.id}-$form"
                val musicNav = LocalMusicToRequest.current
                Column(Modifier.width(w), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    // an artist's picture opens their page: songs, albums and singles to request
                    Box(
                        Modifier.fillMaxWidth().aspectRatio(if (artist) 1f else 2f / 3f)
                            .then(if (artist) Modifier.tvClickable(999f, tv) { musicNav.openArtist(item.id) } else Modifier)
                            .clip(if (artist) androidx.compose.foundation.shape.CircleShape else RoundedCornerShape(10.dp))
                            .background(TColors.Fill1),
                    ) {
                        if (item.image != null) coil3.compose.AsyncImage(model = item.image, contentDescription = null, contentScale = androidx.compose.ui.layout.ContentScale.Crop, modifier = Modifier.matchParentSize())
                        else Text(item.title, color = TColors.Ink2, fontSize = 12.sp, modifier = Modifier.align(Alignment.Center).padding(8.dp))
                    }
                    Text(item.title, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    item.subtitle?.let { Text(it, color = TColors.Muted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                    val st = vm.asked[key] ?: item.requested
                    if (st != null) Text(MusicLogic.statusLabel(st), color = LocalAccent.current, fontSize = 12.sp)
                    // the page already says which (Music, Audiobooks or E-books)
                    else TButton("Request", { if (artist) vm.requestArtist(item.id) else vm.requestBook(item.id, form) })
                }
            }
        }
    }
}

/** Genre chips on Discover's music and book pages (nothing when the server sends none). */
@Composable
private fun PicksChips(genres: List<PicksGenre>, vm: PicksVm) {
    if (genres.isEmpty()) return
    LazyRow(Modifier.holdSides(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = FocusRoom)) {
        item { Chip("For you", vm.genre == null) { vm.chooseGenre(null) } }
        items(genres, key = { it.id }) { g -> Chip(g.name, vm.genre == g.id) { vm.chooseGenre(g.id) } }
        item { Chip("Surprise me", false) { vm.surprise(genres) } }
    }
}

/** What's missing and what to do, in place of a blank page. */
@Composable
private fun EmptyPicks(e: PicksEmpty) {
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(TColors.Surface).padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(e.title, fontWeight = FontWeight.SemiBold)
        Text(e.message, color = TColors.Muted, fontSize = 14.sp)
    }
}

/** Tonight's pick: the item, why it's here, and Something else. */
@Composable
private fun PickHeroCard(reason: String, onNext: () -> Unit, item: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(18.dp)).background(TColors.Surface).padding(12.dp), horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
        item()
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Tonight’s pick", color = TColors.Muted, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            if (reason.isNotBlank()) Text(reason, color = TColors.Ink2, fontSize = 14.sp)
            TButton("Something else", onNext)
        }
    }
}
