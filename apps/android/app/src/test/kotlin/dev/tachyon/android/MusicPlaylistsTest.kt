package dev.tachyon.android

import dev.tachyon.android.data.MusicPlaylistDetail
import dev.tachyon.android.data.MusicPlaylistLogic
import dev.tachyon.android.data.MusicPlaylistList
import dev.tachyon.android.data.MusicQueueRequest
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MusicPlaylistsTest {
    private val json = Json { ignoreUnknownKeys = true; explicitNulls = false }

    @Test fun readsTheList() {
        val l = json.decodeFromString(MusicPlaylistList.serializer(), """{"items":[{"id":"3","name":"Road trip","description":null,"trackCount":2,"durationMs":400000,"covers":["/a","/b"],"updatedAt":"x","new":1}]}""")
        assertEquals("Road trip", l.items.single().name)
        assertEquals(2, l.items.single().covers.size)
    }

    @Test fun readsAnImportedPlaylistWithSongsOnTheirWay() {
        val d = json.decodeFromString(MusicPlaylistDetail.serializer(), """
            {"id":"3","name":"Road trip","trackCount":1,"durationMs":1,"covers":[],"updatedAt":"x","importId":"7","waiting":148,
             "items":[{"itemId":"9","id":"t1","title":"Song","artist":"Band","artistId":"a","album":"Al","albumId":"al","disc":1,"durationMs":1000}]}""")
        assertEquals("7", d.importId)
        assertEquals("9", d.items.single().itemId)
        assertTrue(MusicPlaylistLogic.shouldPoll(d))
        assertEquals("148 songs still on their way. They join this playlist by themselves when they arrive.", MusicPlaylistLogic.waitingText(d.waiting))
    }

    @Test fun anOrdinaryPlaylistHasNothingWaiting() {
        val d = json.decodeFromString(MusicPlaylistDetail.serializer(), """{"id":"3","name":"Mine"}""")
        assertNull(d.importId)
        assertFalse(MusicPlaylistLogic.shouldPoll(d))
        assertNull(MusicPlaylistLogic.waitingText(0))
    }

    @Test fun movesAnEntryAndIgnoresBadMoves() {
        assertEquals(listOf("b", "a", "c"), MusicPlaylistLogic.moved(listOf("a", "b", "c"), 1, 0))
        assertEquals(listOf("a", "c", "b"), MusicPlaylistLogic.moved(listOf("a", "b", "c"), 1, 2))
        assertEquals(listOf("a", "b"), MusicPlaylistLogic.moved(listOf("a", "b"), 0, 5))
    }

    @Test fun queueRequestCarriesThePlaylist() {
        val s = json.encodeToString(MusicQueueRequest.serializer(), MusicQueueRequest(playlistId = "3", shuffle = true))
        assertTrue(s.contains("\"playlistId\":\"3\""))
    }

    @Test fun countsInPlainWords() {
        assertEquals("1 track", MusicPlaylistLogic.countText(1))
        assertEquals("0 tracks", MusicPlaylistLogic.countText(0))
    }
}
