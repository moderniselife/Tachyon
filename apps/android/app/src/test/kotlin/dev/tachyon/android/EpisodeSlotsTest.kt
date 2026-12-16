package dev.tachyon.android

import dev.tachyon.android.data.MissingEpisode
import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.data.TitleLogic
import org.junit.Assert.assertEquals
import org.junit.Test

class EpisodeSlotsTest {
    private fun ep(n: Int) = TitleCard(id = "e$n", kind = "episode", title = "Ep $n", episodeNumber = n)

    @Test
    fun missingEpisodesSitInTheirPlaces() {
        // the library has only episode 5 of 8 (The Secret Lives of Mormon Wives: Orange County)
        val slots = TitleLogic.slots(listOf(ep(5)), listOf(1, 2, 3, 4, 6, 7, 8).map { MissingEpisode(it) })
        assertEquals(listOf("g1", "g2", "g3", "g4", "e5", "g6", "g7", "g8"), slots.map { (e, g) -> e?.id ?: "g${g!!.episode}" })
    }

    @Test
    fun aMissingEpisodeTheLibraryHasAfterAllIsNotShownTwice() {
        val slots = TitleLogic.slots(listOf(ep(1), ep(2)), listOf(MissingEpisode(2), MissingEpisode(3)))
        assertEquals(listOf("e1", "e2", "g3"), slots.map { (e, g) -> e?.id ?: "g${g!!.episode}" })
    }
}
