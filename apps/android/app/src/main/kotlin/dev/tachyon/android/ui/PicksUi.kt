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

    init { refresh() }

    fun refresh() {
        viewModelScope.launch {
            if (books) book = loading { app.api.bookPicks(library, kind) } else music = loading { app.api.musicPicks(library) }
        }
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
fun MusicPicksSection(vm: PicksVm, openAlbum: (String) -> Unit) {
    when (val p = vm.music) {
        is Load.Loading -> Text("Finding picks…", color = TColors.Muted, fontSize = 13.sp)
        is Load.Err -> Text(p.message, color = TColors.Muted, fontSize = 13.sp)
        is Load.Ok -> Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
            if (p.value.rows.isEmpty()) Text("Play some music and picks for you will show up here.", color = TColors.Muted)
            p.value.rows.forEach { r ->
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    PickTitle(r.title)
                    LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        items(r.items, key = { it.id }) { a -> AlbumTile(a) { openAlbum(a.id) } }
                    }
                }
            }
            if (p.value.suggestedArtists.isNotEmpty()) {
                PickTitle("Artists you might like")
                vm.error?.let { Text(it, color = TColors.Muted, fontSize = 13.sp) }
                LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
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
fun BookPicksSection(vm: PicksVm, onOpen: (BookCard) -> Unit) {
    val p = (vm.book as? Load.Ok)?.value ?: return
    val tv = LocalIsTv.current
    Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
        p.rows.filter { it.id != "books-added" }.forEach { r ->
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                PickTitle(r.title)
                LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(r.items, key = { it.id }) { b ->
                        Column(Modifier.width(110.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            ArtBox(b.art, b.title, ArtKind.Poster, Modifier.fillMaxWidth().aspectRatio(2f / 3f).tvClickable(10f, tv) { onOpen(b) }, corner = 10.dp, titleSize = 14)
                            Text(b.title, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
        }
        if (p.suggestedBooks.isNotEmpty()) {
            PickTitle("More by authors you read")
            vm.error?.let { Text(it, color = TColors.Muted, fontSize = 13.sp) }
            LazyRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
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
