package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

class ConnectionTest {
    private val json = TachyonJson

    @Test fun theTitleTestDecodesAndOlderServersAreFine() {
        val t = json.decodeFromString(TitleConnectionTest.serializer(), """
            {"titleId":"1","fileId":"2","sourceKind":"remote","sourceLabel":"a remote store","bitrateMbps":8.0,"sourceMbps":9.5,
             "firstByteMs":420,"sampleBytes":6000000,"sourceTested":true,"clientMbps":80.0,"pingMs":24.0,
             "verdict":{"code":"source_slow","text":"The server's link to where this is stored is the slow part.","needMbps":12.0}}""")
        assertEquals("source_slow", t.verdict.code); assertEquals(420L, t.firstByteMs); assertTrue(t.sourceTested)
        val none = json.decodeFromString(SampleTitle.serializer(), """{"titleId":null,"name":null}""")
        assertNull(none.titleId)
        assertEquals("", json.decodeFromString(ConnectionVerdict.serializer(), "{}").text)
    }

    @Test fun speedsAreMeasuredFromWhatArrivedAfterTheFirstChunk() {
        // 5 MB in one second is 40 Mbit/s
        assertEquals(40.0, ConnectionLogic.mbps(5_000_000, 1_000_000_000), 0.01)
        assertEquals(40.0, ConnectionLogic.mbps(listOf(2_500_000L to 500_000_000L, 2_500_000L to 500_000_000L)), 0.01)
        assertEquals(0.0, ConnectionLogic.mbps(0, 5), 0.0)
        assertEquals(0.0, ConnectionLogic.mbps(10, 0), 0.0)
        assertEquals(5.0, ConnectionLogic.median(listOf(9.0, 1.0, 5.0)), 0.0)
        assertEquals(0.0, ConnectionLogic.median(emptyList()), 0.0)
    }

    @Test fun aSlowLinkIsNotReadForMinutes() {
        // one read of a fast link is enough
        assertFalse(ConnectionLogic.moreReads(1, 100, ConnectionLogic.ENOUGH_MBPS + 1))
        // a slow one is read again only while the budget lasts
        assertTrue(ConnectionLogic.moreReads(1, 500, 2.0))
        assertFalse(ConnectionLogic.moreReads(1, ConnectionLogic.DOWNLOAD_BUDGET_MS, 2.0))
        assertFalse(ConnectionLogic.moreReads(ConnectionLogic.MAX_READS, 100, 2.0))
        // the whole device step is bounded: pings, then reads, then the title step
        val worst = ConnectionLogic.PING_BUDGET_MS + ConnectionLogic.DOWNLOAD_BUDGET_MS + ConnectionLogic.TITLE_TEST_MS
        assertTrue(worst <= 20_000)
    }

    @Test fun speedTextShowsBothUnits() {
        assertEquals("80.0 Mbit/s (10.0 MB/s)", ConnectionLogic.speedText(80.0))
        assertEquals("9.5 Mbit/s (1.2 MB/s)", ConnectionLogic.speedText(9.5))
        assertEquals("250 Mbit/s (31.3 MB/s)", ConnectionLogic.speedText(250.0))
    }

    @Test fun theResultListsEachPartAndNamesTheSlowOne() {
        val title = TitleConnectionTest(
            sourceLabel = "a remote store", sourceMbps = 9.5, firstByteMs = 420, sourceTested = true,
            verdict = ConnectionVerdict("source_slow", "The server's link to where this is stored is the slow part.", 12.0),
        )
        val r = ConnectionResult(80.0, 24.0, ConnectionVerdict("fast_4k", "Fast."), title, "Heat")
        assertEquals("source_slow", r.verdict.code)
        val lines = ConnectionLogic.lines(r)
        assertEquals("Your device to Tachyon", lines[0].first)
        assertTrue(lines[0].second.endsWith("delay 24 ms"))
        assertTrue(lines.any { it.first == "Tachyon to where this is stored" && it.second.contains("first data after 420 ms") })
        assertTrue(lines.any { it.first == "This needs about" && it.second == "12.0 Mbit/s" })
        assertEquals("Heat", lines.last().second)
        // no title: the device's own sentence
        assertEquals("fast_4k", ConnectionResult(80.0, 24.0, ConnectionVerdict("fast_4k", "Fast."), null, null).verdict.code)
        // a copy the server did not read
        val friend = ConnectionResult(5.0, 90.0, ConnectionVerdict(), title.copy(sourceTested = false, sourceMbps = null), null)
        assertTrue(ConnectionLogic.lines(friend).any { it.second.endsWith("(not tested from here)") })
    }

    @Test fun errorsSayWhatToDo() {
        assertTrue(ConnectionLogic.errorText(null).contains("try again"))
        assertEquals("No server set Check that you are online and try again.", ConnectionLogic.errorText("No server set"))
    }
}
