package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

class WhatToWatchTest {
    private val json = TachyonJson
    private val pick = """"id":"7","kind":"movie","title":"Arrival","year":2016,"art":{"poster":"/p","backdrop":"/b","bg":"#112233","ink":"#FFFFFF"},"meta":"2016","playable":true"""

    @Test fun pageDecodes() {
        val p = json.decodeFromString(WhatToWatchPage.serializer(), """
            {"picks":[{$pick,"reason":"Because you loved Interstellar. A cozy pick.","detail":"1 h 56 min","overview":"Visitors."}],
             "loosened":["time"],
             "shelves":[{"id":"gems","title":"Hidden gems you never opened","subtitle":"Well reviewed","style":"poster","items":[{$pick,"reason":"Rated 8.4"}]}],
             "personalised":true}
        """.trimIndent())
        assertEquals("1 h 56 min", p.picks[0].detail)
        assertEquals("Arrival", p.picks[0].card().title)
        assertEquals("Rated 8.4", p.shelves[0].items[0].reason)
        assertEquals(listOf("time"), p.loosened)
    }

    @Test fun anOlderOrEmptyAnswerDecodes() {
        val p = json.decodeFromString(WhatToWatchPage.serializer(), "{}")
        assertTrue(p.picks.isEmpty() && p.shelves.isEmpty() && p.loosened.isEmpty())
    }

    @Test fun unansweredQuestionsAreLeftOutOfTheQuery() {
        val q = WtwChoices(kind = "show", time = "weekend", like = listOf("1", "2"), exclude = listOf("9")).query()
        assertEquals("show", q["kind"])
        assertNull(q["mood"])
        assertEquals("weekend", q["time"])
        assertEquals("1,2", q["like"])
        assertEquals("9", q["exclude"])
        assertNull(WtwChoices().query()["like"])
    }

    @Test fun timeChoicesFollowFilmOrShow() {
        assertEquals(listOf("quick", "evening", null), WhatToWatchLogic.times("movie").map { it.value })
        assertEquals(listOf("quick", "weekend", "long", null), WhatToWatchLogic.times("show").map { it.value })
        assertEquals(listOf("quick", "weekend", null), WhatToWatchLogic.times(null).map { it.value })
        assertEquals("Episodes under 30 minutes", WhatToWatchLogic.times("show")[0].caption)
    }

    @Test fun setAsideAnswersAreSaidInPlainWords() {
        assertNull(WhatToWatchLogic.loosenedLine(emptyList()))
        assertEquals("Nothing fit that exactly, so I set aside the time.", WhatToWatchLogic.loosenedLine(listOf("time")))
        assertEquals("Nothing fit that exactly, so I set aside the mood.", WhatToWatchLogic.loosenedLine(listOf("mood")))
        assertEquals("Nothing fit that exactly, so I set aside the time and the mood.", WhatToWatchLogic.loosenedLine(listOf("time", "mood")))
    }

    @Test fun somethingElseWrapsAndPostersSkipTheBigPick() {
        assertEquals(1, WhatToWatchLogic.nextOffset(0, 3))
        assertEquals(0, WhatToWatchLogic.nextOffset(2, 3))
        val picks = (1..6).map { WhatPick(id = "$it", title = "T$it") }
        assertEquals(listOf("2", "3", "4", "5"), WhatToWatchLogic.posters(picks, 0).map { it.id })
        assertEquals(listOf("1", "2", "3", "4"), WhatToWatchLogic.posters(picks, 5).map { it.id })
        assertTrue(WhatToWatchLogic.posters(picks.take(1), 0).isEmpty())
    }
}
