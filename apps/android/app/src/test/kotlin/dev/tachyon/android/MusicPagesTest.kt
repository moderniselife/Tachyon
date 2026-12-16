package dev.tachyon.android

import dev.tachyon.android.data.MusicArtistPage
import dev.tachyon.android.data.TachyonJson
import org.junit.Assert.assertEquals
import org.junit.Test

class MusicPagesTest {
    @Test
    fun readsAnArtistsPage() {
        val p = TachyonJson.decodeFromString(
            MusicArtistPage.serializer(),
            """{"artist":{"mbid":"a","name":"Daft Punk","country":"FR"},"songs":[{"id":"dz:1","title":"Get Lucky","artist":"Daft Punk","album":"Random Access Memories","seconds":369,"inLibrary":false}],
               "albums":[{"mbid":"b","title":"Discovery","artist":"Daft Punk","year":2001,"type":"Album","studio":true,"cover":"","inLibrary":true}]}""",
        )
        assertEquals("Random Access Memories · 6:09", p.songs.first().meta(true))
        assertEquals("6:09", p.songs.first().meta(false))
        assertEquals(true, p.albums.first().inLibrary)
        assertEquals(emptyList<Any>(), p.singles)
    }
}
