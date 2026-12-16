package dev.tachyon.android

import dev.tachyon.android.data.ChartItem
import dev.tachyon.android.data.ChartRequestState
import dev.tachyon.android.data.Profile
import dev.tachyon.android.data.ProfileStart
import dev.tachyon.android.data.TitleRequest
import dev.tachyon.android.data.TmdbLogic
import dev.tachyon.android.data.WantedItem
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Top 10 titles that aren't here: who asked, Notify me, My List; and the default profile. */
class ListsAndDefaultsTest {
    private val base = ChartItem(rank = 3, mediaType = "movie", tmdbId = 7, title = "Rio")

    @Test fun requestWhenNobodyAsked() {
        val s = ChartRequestState.of(base)
        assertEquals(ChartRequestState.Requested.NONE, s.requested)
        assertEquals("Request", s.primary)
        assertFalse(s.primaryDone)
        assertEquals("Not here yet", ChartRequestState.badge(base))
    }

    @Test fun knowsYouAskedAfterAReload() {
        assertTrue(ChartRequestState.of(base.copy(requested = "mine")).primaryDone)
        assertEquals(ChartRequestState.Requested.MINE, ChartRequestState.of(base, created = "pending").requested)
    }

    @Test fun notifyMeWhenSomeoneElseAsked() {
        val s = ChartRequestState.of(base.copy(requested = "others"))
        assertEquals("Requested · Notify me", s.primary)
        assertFalse(s.primaryDone)
        assertTrue(ChartRequestState.of(base.copy(requested = "others", wanted = true)).primaryDone)
        val raced = ChartRequestState.of(base, created = "watching")
        assertEquals(ChartRequestState.Requested.OTHERS, raced.requested)
        assertTrue(raced.onList)
        assertEquals("Requested", ChartRequestState.badge(base.copy(requested = "others")))
        assertEquals("On your list", ChartRequestState.badge(base.copy(wanted = true)))
    }

    @Test fun requestedPageSaysWhereTheRequestIs() {
        val base = ChartItem(rank = 0, mediaType = "tv", tmdbId = 1, title = "Show", requested = "mine")
        assertEquals("Waiting for approval", ChartRequestState.of(base, requestStatus = "pending").status)
        assertEquals("Downloading", ChartRequestState.of(base, requestStatus = "sent").status)
        assertEquals("Waiting for approval", ChartRequestState.of(base.copy(requested = null), created = "pending").status)
        assertEquals("sent", TmdbLogic.requestStatus(listOf(TitleRequest(status = "sent", mine = true)), true))
        assertNull(TmdbLogic.requestStatus(listOf(TitleRequest(status = "declined", mine = true)), true))
    }

    @Test fun wantedBecomesAChartItem() {
        val w = WantedItem(mediaType = "tv", tmdbId = 9, title = "Silo")
        assertTrue(w.chartItem.wanted)
        assertEquals("Request all seasons", ChartRequestState.of(w.chartItem).primary)
    }

    @Test fun defaultProfileOpensUnlessItNeedsAPin() {
        assertEquals("p2", ProfileStart.of(listOf(Profile("p1", "Joe", hasPin = true), Profile("p2", "Family", isDefault = true)))?.id)
        assertNull(ProfileStart.of(listOf(Profile("p1", "Joe", hasPin = true, isDefault = true))))
        assertNull(ProfileStart.of(listOf(Profile("p1", "Joe"))))
    }
}
