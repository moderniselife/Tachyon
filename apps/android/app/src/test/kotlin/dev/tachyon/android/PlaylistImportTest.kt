package dev.tachyon.android

import dev.tachyon.android.data.ImportLogic
import dev.tachyon.android.data.ImportProgress
import dev.tachyon.android.data.PlaylistImport
import dev.tachyon.android.data.PlaylistImports
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PlaylistImportTest {
    private val json = Json { ignoreUnknownKeys = true }

    @Test fun readsTheServersAnswer() {
        val l = json.decodeFromString(PlaylistImports.serializer(), """
            {"enabled":true,"youtube":true,"limit":{"daily":200,"used":200,"remaining":0,"resumesAt":"2030-01-01T00:00:00Z"},
             "imports":[{"id":"7","playlistId":"3","title":"Road trip","syncMode":"mirror","state":"working","truncated":false,"maxTracks":2000,
               "progress":{"total":800,"ready":52,"requested":148,"queued":600,"finding":0,"notFound":0},
               "progressText":"52 of 800 ready, 148 requested, 600 waiting for tomorrow",
               "limitMessage":"Today's limit of 200 songs is used up.",
               "unmatched":[{"position":4,"title":"Song","artist":"Band","reason":"No match","status":"not_found"}],"extra":1}]}""")
        assertEquals(200, l.limit.daily)
        val i = l.imports.single()
        assertEquals("mirror", i.syncMode)
        assertEquals(600, i.progress.queued)
        assertEquals("No match", i.unmatched.single().reason)
        assertTrue(ImportLogic.busy(l))
    }

    @Test fun anOlderServerWithoutImportsStillDecodes() {
        val l = json.decodeFromString(PlaylistImports.serializer(), "{}")
        assertTrue(l.imports.isEmpty())
        assertFalse(ImportLogic.busy(l))
    }

    @Test fun recognisesLinks() {
        assertTrue(ImportLogic.looksLikePlaylistLink("https://music.youtube.com/playlist?list=PLabc"))
        assertTrue(ImportLogic.looksLikePlaylistLink(" https://www.youtube.com/watch?v=x&list=PLabc "))
        assertFalse(ImportLogic.looksLikePlaylistLink("https://www.youtube.com/watch?v=x"))
        assertFalse(ImportLogic.looksLikePlaylistLink("https://example.com/?list=1"))
    }

    @Test fun saysPlainlyWhatItIsDoing() {
        fun i(state: String, error: String? = null) = PlaylistImport(id = "1", state = state, error = error)
        assertEquals("Reading the playlist…", ImportLogic.status(i("fetching")))
        assertEquals("It is private.", ImportLogic.status(i("failed", "It is private.")))
        assertEquals("Finished", ImportLogic.status(i("done")))
        assertEquals("Add and remove", ImportLogic.syncLabel("mirror"))
        assertEquals(0.5f, ImportLogic.fraction(ImportProgress(total = 10, ready = 5)), 0.001f)
        assertEquals(0f, ImportLogic.fraction(ImportProgress()), 0.001f)
    }
}
