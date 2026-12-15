package dev.tachyon.android.ui

import dev.tachyon.android.data.Party
import dev.tachyon.android.data.PartyStep
import dev.tachyon.android.data.PartySync
import org.junit.Assert.assertEquals
import org.junit.Test

class PartySyncTest {
    private val p = Party(code = "K7MQ2X", titleId = "t1", title = "Arrival", playing = true, positionMs = 60_000, positionNowMs = 60_000, version = 4)

    @Test fun joinsAtThePartysPlace() =
        assertEquals(PartyStep(seekMs = 60_100, play = true), PartySync.step(p, "t1", 0, paused = true, lastVersion = null, partyTitleBefore = null, halfTripMs = 100))

    @Test fun inStepIsLeftAlone() =
        assertEquals(PartyStep(), PartySync.step(p, "t1", 61_500, paused = false, lastVersion = 4, partyTitleBefore = "t1"))

    @Test fun driftIsCaughtUp() =
        assertEquals(PartyStep(seekMs = 60_000), PartySync.step(p, "t1", 52_000, paused = false, lastVersion = 4, partyTitleBefore = "t1"))

    @Test fun followsSomeoneElsesPause() =
        assertEquals(PartyStep(seekMs = 90_000, play = false), PartySync.step(p.copy(playing = false, positionNowMs = 90_000, version = 5), "t1", 61_000, paused = false, lastVersion = 4, partyTitleBefore = "t1"))

    @Test fun opensTheNextEpisodeThePartyMovedTo() =
        assertEquals(PartyStep(open = "t2"), PartySync.step(p.copy(titleId = "t2", version = 5), "t1", 0, paused = false, lastVersion = 4, partyTitleBefore = "t1"))

    @Test fun announcesWhenThisPlayerMovedOnFirst() =
        assertEquals(PartyStep(announce = true), PartySync.step(p, "t2", 0, paused = false, lastVersion = 4, partyTitleBefore = "t1"))

    @Test fun codesAreNormalised() = assertEquals("ABC23X", PartySync.normalise("abc-23x"))
}
