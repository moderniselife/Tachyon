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
