package dev.tachyon.android

import dev.tachyon.android.data.AlbumCard
import dev.tachyon.android.data.MusicAlbum
import dev.tachyon.android.data.RequestHit
import dev.tachyon.android.data.SearchChips
import dev.tachyon.android.data.SearchEntry
import dev.tachyon.android.data.SearchMix
import dev.tachyon.android.data.SearchPill
import dev.tachyon.android.data.TitleCard
import org.junit.Assert.assertEquals
import org.junit.Test

class SearchMixTest {
    @Test fun scoresExactStartsWithContains() {
        assertEquals(0, SearchMix.score("ted", "Ted"))
        assertEquals(1, SearchMix.score("ted", "Ted: The Animated Series"))
        assertEquals(2, SearchMix.score("ted", "Bill & Ted"))
        assertEquals(3, SearchMix.score("ted", "Something else"))
        assertEquals(0, SearchMix.score("amelie", "Amélie"))
    }

    @Test fun rankKeepsTheIncomingOrderOnATie() {
        assertEquals(listOf("Ted", "Ted Lasso", "Ted: The Animated Series", "Ted (request)", "Bill and Ted"),
            SearchMix.rank(listOf("Ted Lasso", "Ted: The Animated Series", "Bill and Ted", "Ted", "Ted (request)"), "ted") { it })
        assertEquals(listOf("b", "a"), SearchMix.rank(listOf("b", "a"), "zzz") { it })
    }

    @Test fun mixesTitlesBestMatchFirstAndDropsWhatTheLibraryHas() {
        val out = SearchMix.titles(
            listOf(TitleCard(id = "7", title = "Ted Lasso")),
            listOf(RequestHit("tv", 1, "Ted: The Animated Series"), RequestHit("movie", 2, "Ted"), RequestHit("movie", 3, "Ted Lasso", titleId = "7")),
            "ted",
        )
        assertEquals(listOf("Ted", "Ted Lasso", "Ted: The Animated Series"), out.map {
            when (it) { is SearchEntry.Library -> it.item.title; is SearchEntry.Requestable -> it.item.title }
        })
        assertEquals(listOf(false, true, false), out.map { it is SearchEntry.Library })
    }

    @Test fun albumsTheLibraryAlreadyHasAreNotOfferedAgain() {
        val out = SearchMix.albums(
            listOf(AlbumCard(id = "a", title = "OK Computer", artist = "Radiohead")),
            listOf(MusicAlbum(mbid = "x", title = "OK Computer", artist = "Radiohead"), MusicAlbum(mbid = "y", title = "Kid A", artist = "Radiohead"), MusicAlbum(mbid = "z", title = "Amnesiac", artist = "Radiohead", inLibrary = true)),
            "radiohead",
        )
        assertEquals(2, out.size)
    }

    @Test fun pillSaysRequestedOnceAsked() {
        assertEquals(SearchPill.Requested, SearchPill.forRequest("pending"))
        assertEquals(SearchPill.Request, SearchPill.forRequest("none"))
        assertEquals(SearchPill.Request, SearchPill.forRequest(null))
    }

    @Test fun filmsRequestInOneTapShowsOpenTheirPage() {
        assertEquals(true, SearchChips.requestsInOneTap("movie"))
        assertEquals(false, SearchChips.requestsInOneTap("tv"))
    }

    @Test fun playChipStartsAFilmItselfAndAShowAtItsNextEpisode() {
        assertEquals("m1", SearchChips.playTargetId("movie", "m1", null))
        assertEquals("e5", SearchChips.playTargetId("show", "s1", "e5"))
        assertEquals("s1", SearchChips.playTargetId("show", "s1", null))
    }
}
