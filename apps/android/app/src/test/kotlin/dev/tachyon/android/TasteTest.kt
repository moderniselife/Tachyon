package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

class TasteTest {
    private val json = TachyonJson
    private val card = """"id":"7","kind":"movie","title":"Arrival","year":2016,"art":{"poster":"/p","backdrop":"/b","bg":"#112233","ink":"#FFFFFF"},"meta":"2016","playable":true"""

    @Test fun discoverPageDecodes() {
        val p = json.decodeFromString(DiscoverPage.serializer(), """
            {"pick":{$card,"reason":"Because you liked Interstellar","overview":"Visitors.","logo":null},
             "genres":[{"id":"scifi","name":"Sci-fi","art":"/b"}],
             "rows":[{"id":"hidden","title":"Hidden in your library","subtitle":"Well reviewed","style":"landscape","items":[{$card,"reason":"Because you love sci-fi"}]}],
             "personalised":true}
        """.trimIndent())
        assertEquals("Because you liked Interstellar", p.pick?.reason)
        assertEquals("landscape", p.rows[0].style)
        assertEquals("Because you love sci-fi", p.rows[0].items[0].reason)
        assertTrue(p.personalised)
    }

    @Test fun requestRowsSitAmongTheLibraryRows() {
        val p = json.decodeFromString<DiscoverPage>(
            """{"pick":null,"genres":[],"personalised":true,
              "rows":[{"id":"a","title":"A","style":"poster","items":[]},{"id":"b","title":"B","style":"poster","items":[]}],
              "requestRows":[{"id":"r","title":"More like Arrival","subtitle":"Not on the server yet: ask for one","after":1,
                "items":[{"mediaType":"movie","tmdbId":329865,"title":"Dune","year":2021,"poster":"https://image.tmdb.org/t/p/w342/d.jpg","requested":true},
                         {"mediaType":"tv","tmdbId":95396,"title":"Severance"}]}]}""",
        )
        assertEquals(listOf("library-a", "request-r", "library-b"), p.sections().map { it.key })
        assertTrue(p.requestRows[0].items[0].requested)
        assertFalse("missing means not requested", p.requestRows[0].items[1].requested)
        assertTrue("an older server sends none", json.decodeFromString<DiscoverPage>("""{"rows":[]}""").requestRows.isEmpty())
    }

    @Test fun tasteUpdateLeavesOutWhatDidNotChange() {
        val s = json.encodeToString(TasteUpdate.serializer(), TasteUpdate(skip = true))
        assertTrue(s.contains("\"skip\":true"))
        assertFalse("a skip doesn't wipe the genres", s.contains("genres"))
        assertFalse(s.contains("titles"))
    }

    @Test fun episodeRatingAndCredits() {
        val e = json.decodeFromString(TitleCard.serializer(), """{"id":"e1","kind":"episode","title":"Woe's Hollow","rating":8.4,"credits":{"directors":["Ben Stiller"],"guestStars":[{"name":"Christopher Walken","character":"Burt"}]}}""")
        assertEquals(8.4, e.rating!!, 0.001)
        assertEquals("Directed by Ben Stiller · Guest starring Christopher Walken", e.credits?.line)
    }

    @Test fun ratingsAndStars() {
        val r = json.decodeFromString(ExternalRatings.serializer(), """{"tmdb":8.4,"rottenTomatoes":92}""")
        assertEquals("TMDB 8.4 · Rotten Tomatoes 92%", r.line)
        assertEquals(0, Stars.of(null))
        assertEquals(5, Stars.of(10))
        assertEquals(4, Stars.of(7))
        assertEquals(6, Stars.toRating(3))
    }
}
