package dev.tachyon.android

import dev.tachyon.android.data.MusicAlbum
import dev.tachyon.android.data.MusicLogic
import dev.tachyon.android.data.MusicRequest
import dev.tachyon.android.data.MusicSearch
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Test

class MusicLogicTest {
    private val json = Json { ignoreUnknownKeys = true }

    @Test fun readsTheServersSearchAnswer() {
        val s = json.decodeFromString(MusicSearch.serializer(), """{"artists":[{"mbid":"a","name":"Radiohead","country":"GB"}],
            "albums":[{"mbid":"b","title":"OK Computer","artist":"Radiohead","year":1997,"type":"Album","studio":true,"cover":"x","inLibrary":false,"requested":null}]}""")
        assertEquals("Radiohead", s.artists[0].name)
        assertEquals("Radiohead · 1997 · Album", MusicLogic.albumMeta(s.albums[0]))
    }

    @Test fun labelsAndOwnList() {
        assertEquals("Downloading", MusicLogic.statusLabel("sent"))
        assertEquals("In your library", MusicLogic.statusLabel("available"))
        val artist = MusicRequest(id = "1", kind = "artist", mbid = "a", title = "Radiohead", status = "approved")
        val child = MusicRequest(id = "2", kind = "album", mbid = "b", title = "OK Computer", status = "sent", parentId = "1")
        assertEquals(2, MusicLogic.own(listOf(artist, child)).size)
        assertEquals("EP", MusicLogic.albumMeta(MusicAlbum(mbid = "c", title = "x", type = "EP")))
    }
}

class BookLogicTest {
    private val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }

    @Test fun readsBooksAndLabels() {
        val s = json.decodeFromString(dev.tachyon.android.data.BookSearch.serializer(), """{"books":[{"work":"OL893415W","title":"Dune","author":"Frank Herbert","year":1965,"cover":null,"inLibrary":false}]}""")
        assertEquals("Frank Herbert · 1965", dev.tachyon.android.data.BookLogic.meta(s.books[0].author, s.books[0].year))
        assertEquals("E-book", dev.tachyon.android.data.BookLogic.kindLabel("ebook"))
        val st = json.decodeFromString(dev.tachyon.android.data.RequestsStatus.serializer(), """{"enabled":true,"canRequest":true,"music":true,"books":true}""")
        assertEquals(true, st.books)
    }
}

class PicksExtrasTest {
    private val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }

    @Test fun readsGenresEmptyStateAndOlderServers() {
        val old = json.decodeFromString(dev.tachyon.android.data.MusicPicks.serializer(), """{"rows":[],"suggestedArtists":[]}""")
        assertEquals(null, old.pick)
        assertEquals(0, old.genres.size)
        val p = json.decodeFromString(
            dev.tachyon.android.data.BookPicks.serializer(),
            """{"rows":[],"suggestedBooks":[],"suggestedTitle":"Trending to request","canRequest":true,
               "genres":[{"id":"fantasy","name":"Fantasy"}],"pick":null,
               "empty":{"title":"No audiobooks yet","message":"Request one below.","canRequest":true}}""",
        )
        assertEquals("Fantasy", p.genres[0].name)
        assertEquals("No audiobooks yet", p.empty?.title)
        assertEquals("Trending to request", p.suggestedTitle)
    }
}

class PickRequestRowsTest {
    private val json = dev.tachyon.android.data.TachyonJson

    @org.junit.Test fun requestRowsSitAfterTheirLibraryRow() {
        val p = json.decodeFromString<dev.tachyon.android.data.BookPicks>(
            """{"rows":[{"id":"a","title":"A","items":[]},{"id":"b","title":"B","items":[]}],
               "requestRows":[{"id":"t","title":"Trending to request","after":1,"items":[{"kind":"book","id":"OL1W","title":"Dune","subtitle":"Frank Herbert · 1965","image":"https://c/1.jpg"}]},
                              {"id":"late","title":"Later","after":9,"items":[]}]}""",
        )
        val rows = p.requestRows
        org.junit.Assert.assertEquals(listOf("t"), dev.tachyon.android.data.PickRequestRow.after(rows, 1, 2).map { it.id })
        org.junit.Assert.assertEquals(listOf("late"), dev.tachyon.android.data.PickRequestRow.after(rows, 2, 2).map { it.id })
        org.junit.Assert.assertTrue(dev.tachyon.android.data.PickRequestRow.after(rows, 0, 2).isEmpty())
        org.junit.Assert.assertNull("older servers send none", json.decodeFromString<dev.tachyon.android.data.BookPicks>("""{"rows":[]}""").requestRows)
    }
}
