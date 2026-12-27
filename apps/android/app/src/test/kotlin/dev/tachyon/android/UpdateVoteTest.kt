package dev.tachyon.android

import dev.tachyon.android.data.ServerNotice
import dev.tachyon.android.data.UpdateChoice
import dev.tachyon.android.data.UpdateNotice
import dev.tachyon.android.util.UpdateVote
import java.time.ZoneId
import java.util.Locale
import org.junit.Assert.*
import org.junit.Test






class UpdateVoteTest {
    // 1_800_000_000 = 2027-01-15 08:00:00 UTC = 19:00 in Sydney (UTC+11 in January)
    private val t0 = 1_800_000_000L
    private val utc = ZoneId.of("UTC")
    private val sydney = ZoneId.of("Australia/Sydney")
    private val us = Locale.US
    private val choices = listOf(
        UpdateChoice("now", "Now", t0, 0),
        UpdateChoice("1h", "In 1 hour", t0 + 3600, 1),
        UpdateChoice("night", "Tonight at 3 am", t0 + 7 * 3600, 2),
        UpdateChoice("tomorrow", "Tomorrow", t0 + 24 * 3600, 0),
    )
    private val voting = UpdateNotice("voting", t0 + 3000, null, listOf("Fix subtitles"), choices, null)

    @Test fun clockShowsTheViewersOwnZone() {
        assertEquals("8:00 AM", UpdateVote.clock(t0, utc, us))
        assertEquals("7:00 PM", UpdateVote.clock(t0, sydney, us))
    }

    @Test fun nightAndTomorrowCarryLocalTime() {
        assertEquals("Now", UpdateVote.choiceText(choices[0], utc, us))
        assertEquals("In 1 hour", UpdateVote.choiceText(choices[1], utc, us))
        assertEquals("Tonight · 3:00 PM", UpdateVote.choiceText(choices[2], utc, us)) // 08:00 + 7 h
    }

    @Test fun buttonsShowVoteCounts() {
        assertEquals("Now", UpdateVote.buttonText(choices[0], utc, us))
        assertEquals("In 1 hour · 1", UpdateVote.buttonText(choices[1], utc, us))
        assertEquals("Tonight · 3:00 PM · 2", UpdateVote.buttonText(choices[2], utc, us))
        assertEquals("Tonight · 2:00 AM · 2", UpdateVote.buttonText(choices[2], sydney, us))
        assertEquals("Tomorrow · 8:00 AM", UpdateVote.choiceText(choices[3], utc, us))
        assertEquals("Tomorrow · 7:00 PM", UpdateVote.choiceText(choices[3], sydney, us))
    }

    @Test fun linesCountDownAndNameTheDecidedTime() {
        assertTrue(UpdateVote.line(voting, t0, utc, us).endsWith("Voting closes in 50 min."))
        assertTrue(UpdateVote.line(voting, t0 + 2990, utc, us).endsWith("Voting closes in 1 min."))
        val decided = voting.copy(state = "decided", installAt = t0 + 3600, decided = "1h")
        assertEquals("The update goes in at 9:00 AM, or earlier if nobody is watching. You'll get a 30 second warning.", UpdateVote.line(decided, t0, utc, us))
        assertTrue(UpdateVote.line(decided, t0, sydney, us).startsWith("The update goes in at 8:00 PM"))
    }

    @Test fun urgentSaysFiveMinutesAndHasNoVote() {
        val urgent = voting.copy(state = "urgent", installAt = t0 + 300)
        assertTrue(UpdateVote.line(urgent, t0).startsWith("An urgent fix is going in, in 5 minutes."))
        assertTrue(UpdateVote.line(urgent, t0 + 270).startsWith("An urgent fix is going in, in 30 s."))
        assertTrue(UpdateVote.line(urgent, t0 + 400).startsWith("An urgent fix is going in."))
        assertFalse(UpdateVote.canVote(urgent, t0))
    }

    @Test fun votingIsOnlyOpenWhileItLasts() {
        assertTrue(UpdateVote.canVote(voting, t0))
        assertFalse(UpdateVote.canVote(voting, t0 + 3001))
        assertFalse(UpdateVote.canVote(voting.copy(state = "decided"), t0))
        assertFalse(UpdateVote.canVote(voting.copy(choices = emptyList()), t0))
        assertFalse(UpdateVote.canVote(null, t0))
    }

    @Test fun selectedIsOurVoteOtherwiseTheDecidedOne() {
        assertEquals("1h", UpdateVote.selected(voting, "1h"))
        assertNull(UpdateVote.selected(voting, null))
        assertNull(UpdateVote.selected(voting, "gone"))
        assertEquals("night", UpdateVote.selected(voting.copy(state = "decided", decided = "night"), null))
    }

    @Test fun olderServerSendsNoUpdate() {
        val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
        val old = json.decodeFromString(ServerNotice.serializer(), """{"restartAt":null}""")
        assertNull(old.update)
        val n = json.decodeFromString(ServerNotice.serializer(), """{"restartAt":null,"update":{"state":"voting","closesAt":5,"installAt":null,"summary":["a"],"choices":[{"id":"now","label":"Now","at":7,"votes":2}],"decided":null,"extra":1}}""")
        assertEquals(2, n.update!!.choices[0].votes)
        assertEquals(7L, n.update!!.choices[0].at)
    }
}
