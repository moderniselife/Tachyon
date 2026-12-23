package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

class RequestProgressTest {
    private fun requests(json: String) = TachyonJson.decodeFromString(MediaRequests.serializer(), json).items

    @Test fun readsAFilmDownloading() {
        val r = requests("""{"items":[{"id":"1","title":"Film","status":"sent","progress":{"state":"downloading","label":"Downloading","percent":40,"speedBps":20000000,"etaSecs":120,"episodes":null,"parts":[]}}]}""").first()
        val p = r.progress!!
        assertEquals("Downloading · 40% · 20 MB/s · 2 min left", RequestProgressLogic.line(p))
        assertEquals(0.4f, RequestProgressLogic.fraction(p)!!, 0.0001f)
        assertTrue(RequestProgressLogic.isMoving(p))
        assertNull(RequestProgressLogic.episodes(p))
    }

    @Test fun aSeasonPackIsOneBarWithItsEpisodes() {
        val p = requests("""{"items":[{"id":"2","title":"Show","mediaType":"tv","status":"sent","progress":{"state":"queued","label":"Queued at Real-Debrid","percent":0,"episodes":{"done":3,"total":10},"parts":[{"name":"x"}]}}]}""").first().progress!!
        assertEquals("Queued at Real-Debrid", RequestProgressLogic.line(p))
        assertEquals("3 of 10 episodes in", RequestProgressLogic.episodes(p))
    }

    @Test fun olderServersAndMissingNumbersStillWork() {
        val old = requests("""{"items":[{"id":"3","title":"Old","status":"sent"}]}""").first()
        assertNull(old.progress)
        assertFalse(RequestProgressLogic.isMoving(old.progress))
        val m = TachyonJson.decodeFromString(MusicRequests.serializer(), """{"canManage":false,"requests":[{"id":"4","kind":"album","mbid":"b","title":"T","status":"sent","progress":{"state":"sent","label":"Sent to the download client","percent":null}}]}""")
        val p = m.requests.first().progress!!
        assertNull("no percentage, so no bar", RequestProgressLogic.fraction(p))
        assertEquals("Sent to the download client", RequestProgressLogic.line(p))
        assertEquals("under a minute left", RequestProgressLogic.eta(20.0))
        assertEquals("1 h 15 min left", RequestProgressLogic.eta(4500.0))
        assertEquals("800 KB/s", RequestProgressLogic.speed(800_000.0))
    }
}
