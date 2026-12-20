package dev.tachyon.android

import dev.tachyon.android.data.CategoryPage
import dev.tachyon.android.data.CategoryText
import dev.tachyon.android.data.HomeData
import dev.tachyon.android.data.NewHotForYou
import dev.tachyon.android.data.TachyonJson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CategoriesTest {
    @Test
    fun readsACategoryPageWithFieldsLeftOut() {
        val p = TachyonJson.decodeFromString(
            CategoryPage.serializer(),
            """{"id":"heist","name":"Heist","description":"Crews and vaults.","libraryCount":42,"requestCount":18,"narrow":[{"id":"shows","name":"Shows","count":9}],"nextCursor":"24"}""",
        )
        assertEquals(9, p.narrow.first().count)
        assertEquals(emptyList<Any>(), p.toRequest)
        assertEquals("Crews and vaults. 42 in your library.", CategoryText.pageLine(p))
        // the design's wording, with thousands marked on both numbers
        val big = p.copy(libraryCount = 6311, requestCount = 7122, toRequest = listOf(dev.tachyon.android.data.RequestSuggestion(mediaType = "movie", tmdbId = 1, title = "Big")))
        assertEquals("Crews and vaults. 6,311 in your library, 7,122 more you can ask for.", CategoryText.pageLine(big))
    }

    @Test
    fun readsHomeExtrasAndOlderServers() {
        val h = TachyonJson.decodeFromString(
            HomeData.serializer(),
            """{"rows":[],"about":{"category:short":{"subtitle":"Under 90 minutes","category":"short","tags":{"t1":"84 min"}}},"moods":{"after":"category:short","title":"In the mood for something…","tiles":[{"category":"cosy","name":"Cosy","color":"#2B3B2E"}]}}""",
        )
        assertEquals("84 min", h.about["category:short"]?.tags?.get("t1"))
        assertEquals("cosy", h.moods?.tiles?.first()?.category)
        assertNull(h.band)
        assertEquals(emptyMap<String, Any>(), TachyonJson.decodeFromString(HomeData.serializer(), """{"rows":[]}""").about)
    }

    @Test
    fun readsNewHotForYouAndDates() {
        val n = TachyonJson.decodeFromString(
            NewHotForYou.serializer(),
            """{"region":"AU","chips":[{"id":"all","name":"Everything"}],"coming":[{"date":"2026-12-18","title":"Severance","reason":"You watched season 1","titleId":"t9","mediaType":"tv","tmdbId":95396,"action":"remind"}]}""",
        )
        assertEquals("remind", n.coming.first().action)
        assertNull(n.top)
        assertEquals("18", CategoryText.dayParts("2026-12-18").second)
        assertEquals("" to "", CategoryText.dayParts("nope"))
    }

    @Test
    fun shortCounts() {
        assertEquals("999", CategoryText.shortCount(999))
        assertEquals("1.2K", CategoryText.shortCount(1234))
        assertEquals("13K", CategoryText.shortCount(12_600))
    }
}

class PickRequestTest {
    @org.junit.Test
    fun knowsWhatWasAlreadyRequested() {
        val row = dev.tachyon.android.data.TachyonJson.decodeFromString(
            dev.tachyon.android.data.PickRequestRow.serializer(),
            """{"id":"r","title":"Trending to request","after":1,"items":[{"kind":"book","id":"OL1W","title":"Atomic Habits","requested":"searching"},{"kind":"book","id":"OL2W","title":"Dune"}]}""",
        )
        org.junit.Assert.assertEquals(listOf("searching", null), row.items.map { it.requested })
    }

    @Test
    fun pillsAreGenresMoodsAndPlacesWithThePickedFirst() {
        fun g(id: String, vararg ids: String) = dev.tachyon.android.data.CategoryGroup(id, id, ids.map { dev.tachyon.android.data.CategoryRef(it, it, 1) })
        val pills = dev.tachyon.android.data.CategoryPills.pills(listOf(g("genres", "action", "zombies"), g("moods", "dark"), g("length", "under-90"), g("madeIn", "korea")))
        assertEquals(listOf("action", "zombies", "dark", "korea"), pills.map { it.id })
        assertEquals(listOf("dark", "action", "zombies", "korea"), dev.tachyon.android.data.CategoryPills.ordered(pills, listOf("dark")).map { it.id })
        assertEquals(listOf("a", "b"), dev.tachyon.android.data.CategoryPills.toggled(listOf("a"), "b"))
        assertEquals(listOf("b"), dev.tachyon.android.data.CategoryPills.toggled(listOf("a", "b"), "a"))
    }
}

class CategoryTreeTest {
    @org.junit.Test fun aLevelOfTheTreeReadsWithItsBreadcrumbAndFlags() {
        val level = dev.tachyon.android.data.TachyonJson.decodeFromString(
            dev.tachyon.android.data.TreeLevel.serializer(),
            """{"parent":{"id":"thrillers.kw-bank-robbery","name":"Bank robbery","count":7,"hidden":true,"path":[{"id":"thrillers","name":"Thrillers"}]},
               "items":[{"id":"thrillers.kw-bank-robbery.kw-vault","name":"Vault","count":5,"hasChildren":false,"hiddenAbove":true,"newField":1}],"nextCursor":"60"}""",
        )
        org.junit.Assert.assertEquals("Thrillers", level.parent!!.path[0].name)
        org.junit.Assert.assertTrue(level.parent!!.hidden)
        val n = level.items[0]
        org.junit.Assert.assertEquals("Vault", n.name)
        org.junit.Assert.assertTrue(n.hiddenAbove && !n.hidden)
        org.junit.Assert.assertEquals("60", level.nextCursor)
        // the sheet's own refs carry hasChildren, and an older server's leave it off
        val ref = dev.tachyon.android.data.TachyonJson.decodeFromString(dev.tachyon.android.data.CategoryRef.serializer(), """{"id":"anime","name":"Anime","count":3}""")
        org.junit.Assert.assertFalse(ref.hasChildren)
    }
}
