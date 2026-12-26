package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

private fun fx(name: String) = object {}.javaClass.getResource("/fixtures/$name")!!.readText()

class MarkerLogicTest {
    private val m = Markers(introStartMs = 30_000, introEndMs = 95_000, creditsStartMs = 1_420_000)

    @Test fun introWindow() {
        assertFalse(MarkerLogic.introActive(m, 10_000))
        assertTrue(MarkerLogic.introActive(m, 30_000))
        assertTrue(MarkerLogic.introActive(m, 80_000))
        assertFalse(MarkerLogic.introActive(m, 94_500)) // last second: not worth a button
        assertFalse(MarkerLogic.introActive(null, 40_000))
        assertFalse(MarkerLogic.introActive(Markers(introStartMs = 5_000), 6_000)) // no end -> no skip
    }

    @Test fun aCreditsMarkerFarFromTheEndIsIgnored() {
        // South Park S28E04: 22:18 long, a marker at 15:41 (an act break) put the Next card up mid-episode
        val bad = Markers(creditsStartMs = 941_232)
        assertFalse(MarkerLogic.creditsActive(bad, 1_000_000, 1_338_048))
        assertFalse(MarkerLogic.promptNext(bad, 1_000_000, 1_338_048, true))
        assertTrue(MarkerLogic.promptNext(bad, 1_325_000, 1_338_048, true)) // the last 20 s still prompt
        assertTrue(MarkerLogic.creditsActive(Markers(creditsStartMs = 1_290_000), 1_300_000, 1_338_048))
        // a film with a 12 minute roll is fine; one claiming an hour in is not
        assertTrue(MarkerLogic.creditsPlausible(6_480_000, 7_200_000))
        assertFalse(MarkerLogic.creditsPlausible(3_600_000, 7_200_000))
        assertTrue(MarkerLogic.creditsPlausible(5_000_000, 6_000_000)) // a 16 minute film roll
        assertFalse(MarkerLogic.creditsPlausible(900_000, 2_955_000))
        // 45 minute episode, 10 minute cartoon, unknown length
        assertTrue(MarkerLogic.creditsPlausible(2_220_000, 2_700_000))
        assertFalse(MarkerLogic.creditsPlausible(1_900_000, 2_700_000))
        assertTrue(MarkerLogic.creditsPlausible(540_000, 600_000))
        assertFalse(MarkerLogic.creditsPlausible(300_000, 600_000))
        assertTrue(MarkerLogic.creditsPlausible(5, 0))
    }

    @Test fun creditsAndNext() {
        assertFalse(MarkerLogic.creditsActive(m, 1_000_000, 1_500_000))
        assertTrue(MarkerLogic.creditsActive(m, 1_430_000, 1_500_000))
        assertFalse(MarkerLogic.creditsActive(m, 1_499_900, 1_500_000))
        assertEquals(1_499_900L, MarkerLogic.creditsSkipTarget(1_500_000)); assertNull(MarkerLogic.creditsSkipTarget(0))
        assertTrue(MarkerLogic.promptNext(m, 1_430_000, 1_500_000, true))
        assertFalse(MarkerLogic.promptNext(m, 1_430_000, 1_500_000, false))
        // no markers: falls back to the last 20 seconds
        assertTrue(MarkerLogic.promptNext(null, 1_485_000, 1_500_000, true))
        assertFalse(MarkerLogic.promptNext(null, 1_000_000, 1_500_000, true))
    }
}

class TrickplayLogicTest {
    private val t = TachyonJson.decodeFromString(PlaySession.serializer(), fx("play_hls.json")).trickplay!!

    @Test fun tileLookup() {
        assertEquals(TrickTile(0, 0, 0, 160, 90), TrickplayLogic.tile(t, 0))
        assertEquals(TrickTile(0, 160, 0, 160, 90), TrickplayLogic.tile(t, 10_000))
        assertEquals(TrickTile(0, 0, 90, 160, 90), TrickplayLogic.tile(t, 100_000)) // 10th thumb wraps to row 2
        assertEquals(TrickTile(1, 0, 0, 160, 90), TrickplayLogic.tile(t, 1_000_000)) // thumb 100 starts sheet 1
        assertEquals(TrickTile(1, 490 / 10 * 0 + 160 * 9, 90 * 4, 160, 90), TrickplayLogic.tile(t, 1_490_000)) // thumb 149, last
        assertEquals(TrickplayLogic.tile(t, 1_490_000), TrickplayLogic.tile(t, 9_999_999)) // clamped to the last thumbnail
        assertEquals(TrickplayLogic.tile(t, 0), TrickplayLogic.tile(t, -5))
    }

    @Test fun sheetUrlAndEmpty() {
        assertEquals("/api/v1/titles/e2/trickplay/1.jpg", TrickplayLogic.sheetUrl(t, 1))
        assertNull(TrickplayLogic.tile(t.copy(thumbCount = 0), 1000))
    }
}

class GuideLayoutTest {
    private fun prog(id: String, start: String, stop: String) =
        Programme(id = id, channelId = "c", start = start, stop = stop, title = id)

    // window 08:00 - 14:00 UTC, 4 dp per minute
    private val l = GuideLayout(Iso.ms("2026-12-09T08:00:00Z")!!, Iso.ms("2026-12-09T14:00:00Z")!!, 4f)

    @Test fun positionsAndWidths() {
        assertEquals(1440f, l.totalWidth, 0.01f)
        val c = l.cell(prog("a", "2026-12-09T08:30:00Z", "2026-12-09T09:30:00Z"))!!
        assertEquals(120f, c.x, 0.01f)
        assertEquals(240f - GuideLayout.GAP, c.width, 0.01f)
        assertFalse(c.startsBefore); assertFalse(c.endsAfter)
    }

    @Test fun clipsToWindow() {
        val early = l.cell(prog("e", "2026-12-09T07:00:00Z", "2026-12-09T08:30:00Z"))!!
        assertEquals(0f, early.x, 0.01f); assertTrue(early.startsBefore)
        assertEquals(120f - GuideLayout.GAP, early.width, 0.01f)
        val late = l.cell(prog("l", "2026-12-09T13:00:00Z", "2026-12-09T16:00:00Z"))!!
        assertEquals(240f - GuideLayout.GAP, late.width, 0.01f); assertTrue(late.endsAfter)
        assertNull(l.cell(prog("out", "2026-12-09T06:00:00Z", "2026-12-09T08:00:00Z"))) // ends exactly at the start
        assertNull(l.cell(prog("out2", "2026-12-09T14:00:00Z", "2026-12-09T15:00:00Z")))
        assertNull(l.cell(prog("bad", "2026-12-09T10:00:00Z", "2026-12-09T09:00:00Z")))
        assertNull(l.cell(prog("junk", "soon", "later")))
    }

    @Test fun tinyProgrammesStayFocusable() {
        val c = l.cell(prog("t", "2026-12-09T10:00:00Z", "2026-12-09T10:02:00Z"))!!
        assertEquals(l.minWidth - GuideLayout.GAP, c.width, 0.01f)
    }

    @Test fun nowLineAndTicks() {
        assertEquals(480f, l.nowX(Iso.ms("2026-12-09T10:00:00Z")!!)!!, 0.01f)
        assertNull(l.nowX(Iso.ms("2026-12-09T15:00:00Z")!!))
        val ticks = l.ticks(30)
        assertEquals(12, ticks.size); assertEquals(0f, ticks.first().second, 0.01f); assertEquals(120f, ticks[1].second, 0.01f)
        assertEquals(Iso.ms("2026-12-09T08:00:00Z"), ticks.first().first)
        assertEquals(Iso.ms("2026-12-09T09:00:00Z")!!, l.timeFor(240f))
    }

    @Test fun windowAroundNowStartsOnTheHalfHour() {
        val now = Iso.ms("2026-12-09T10:17:00Z")!!
        val w = GuideLayout.around(now, 1, 5)
        assertEquals(Iso.ms("2026-12-09T09:00:00Z"), w.startMs) // 10:00 floor minus 1 h
        assertEquals(Iso.ms("2026-12-09T15:00:00Z"), w.endMs)
        assertNotNull(w.nowX(now))
    }

    @Test fun cellsSortedAndAtLookup() {
        val g = TachyonJson.decodeFromString(Guide.serializer(), fx("livetv_guide.json"))
        val layout = GuideLayout(Iso.ms(g.start)!!, Iso.ms(g.end)!!, 4f)
        val cells = layout.cells(g.channels.single().programmes.reversed())
        assertEquals(listOf("p0", "p1", "p2"), cells.map { it.programme.id })
        assertEquals("p1", layout.at(g.channels.single().programmes, Iso.ms("2026-12-09T07:45:00Z")!!)?.id)
        assertNull(layout.at(g.channels.single().programmes, Iso.ms("2026-12-09T14:00:00Z")!!))
    }

    @Test fun progress() {
        val p = prog("a", "2026-12-09T08:00:00Z", "2026-12-09T09:00:00Z")
        assertEquals(0.5f, GuideLayout.progress(p, Iso.ms("2026-12-09T08:30:00Z")!!), 0.001f)
        assertEquals(0f, GuideLayout.progress(p, Iso.ms("2026-12-09T07:00:00Z")!!), 0.001f)
        assertEquals(1f, GuideLayout.progress(p, Iso.ms("2026-12-09T10:00:00Z")!!), 0.001f)
    }
}

class QueueStateTest {
    private val queue = TachyonJson.decodeFromString(PlayQueue.serializer(), fx("queue.json")) // index 1 of 2
    private val step = TachyonJson.decodeFromString(QueueStep.serializer(), fx("queue_step.json"))

    @Test fun startsAtServerIndex() {
        val q = QueueState(queue)
        assertEquals("e2", q.current?.id); assertEquals(1, q.index)
        assertFalse(q.hasNext); assertTrue(q.hasPrevious); assertNull(q.upcoming)
        assertEquals("2 of 2", q.label())
    }

    @Test fun nextPastTheEndKeepsPosition() {
        val q = QueueState(queue)
        assertNull(q.apply(TachyonJson.decodeFromString(QueueStep.serializer(), fx("queue_end.json"))))
        assertEquals(1, q.index)
    }

    @Test fun appliesSteps() {
        val q = QueueState(queue.copy(index = 0))
        assertTrue(q.hasNext); assertEquals("e2", q.upcoming?.id)
        assertEquals("e2", q.apply(step)?.id)
        assertEquals(1, q.index)
        // previous
        val back = QueueStep(0, 2, queue.items[0])
        assertEquals("m1", q.apply(back)?.id); assertEquals(0, q.index)
    }

    @Test fun clampsBadIndexAndHealsDrift() {
        assertEquals(1, QueueState(queue.copy(index = 99)).index)
        val q = QueueState(queue.copy(index = 0))
        val other = queue.items[1].copy(id = "zzz", title = "Other")
        assertEquals("zzz", q.apply(QueueStep(0, 2, other))?.id)
        assertEquals("zzz", q.current?.id) // the server's item wins
    }

    @Test fun requestBuilder() {
        val r = QueueState.request(playlistId = "pl1", shuffle = true, startItemId = "i2")
        val body = TachyonJson.encodeToString(QueueRequest.serializer(), r)
        assertTrue(body.contains("\"playlistId\":\"pl1\"") && body.contains("\"shuffle\":true") && body.contains("\"startItemId\":\"i2\""))
        assertFalse(TachyonJson.encodeToString(QueueRequest.serializer(), QueueState.request(collectionId = "c1")).contains("shuffle"))
    }
}

class AudioQueueLogicTest {
    private val q = TachyonJson.decodeFromString(MusicQueue.serializer(), fx("music_queue.json"))
    private val book = TachyonJson.decodeFromString(BookDetail.serializer(), fx("book_audio.json"))

    @Test fun startIndex() {
        assertEquals(0, AudioQueueLogic.startIndex(q))
        assertEquals(1, AudioQueueLogic.startIndex(q, "t2"))
        assertEquals(0, AudioQueueLogic.startIndex(q, "missing"))
        assertEquals(0, AudioQueueLogic.startIndex(MusicQueue()))
        assertEquals("track:t1", AudioQueueLogic.mediaId(q.items[0]))
    }

    @Test fun previousRestartsPastThreeSeconds() {
        assertEquals(2 to 0L, AudioQueueLogic.previousTarget(1_000, 3))
        assertEquals(3 to 0L, AudioQueueLogic.previousTarget(10_000, 3))
        assertEquals(0 to 0L, AudioQueueLogic.previousTarget(500, 0))
    }

    @Test fun audiobookPositions() {
        val parts = AudioQueueLogic.bookParts(book)
        assertEquals(0 to 900_000L, AudioQueueLogic.locate(parts, 900_000))
        assertEquals(1 to 0L, AudioQueueLogic.locate(parts, 1_800_000))
        assertEquals(1 to 600_000L, AudioQueueLogic.locate(parts, 2_400_000))
        assertEquals(1 to 1_800_000L, AudioQueueLogic.locate(parts, 99_000_000)) // clamped to the part
        assertEquals(2_400_000L, AudioQueueLogic.global(parts, 1, 600_000))
        assertEquals("Part two", AudioQueueLogic.chapterAt(book.chapters, 2_000_000)?.title)
        assertEquals("Part one", AudioQueueLogic.chapterAt(book.chapters, 10)?.title)
        assertEquals(900_000L, AudioQueueLogic.resumeMs(book))
        assertEquals(0L, AudioQueueLogic.resumeMs(book.copy(resume = book.resume!!.copy(position = "epubcfi(/6/4)"))))
        assertEquals(0L, AudioQueueLogic.resumeMs(book.copy(resume = book.resume!!.copy(finished = true))))
        assertEquals(0.25, AudioQueueLogic.percent(900_000, 3_600_000), 0.0001)
        assertEquals(0.0, AudioQueueLogic.percent(5, null), 0.0)
    }

    @Test fun singleFileAudiobookIsOnePart() {
        val single = book.copy(parts = emptyList(), fileUrl = "/api/v1/books/b1/file", mime = "audio/mp4")
        val parts = AudioQueueLogic.bookParts(single)
        assertEquals(1, parts.size); assertEquals("/api/v1/books/b1/file", parts[0].url); assertEquals(3_600_000L, parts[0].durationMs)
        assertTrue(AudioQueueLogic.bookParts(book.copy(parts = emptyList(), fileUrl = null)).isEmpty())
    }
}

class PhotoLogicTest {
    @Test fun monthHeaders() {
        val photos = TachyonJson.decodeFromString(Page.serializer(PhotoCard.serializer()), fx("photos.json")).items
        assertEquals(mapOf(0 to "May 2024", 2 to "April 2024"), PhotoLogic.headers(photos))
        assertEquals("Undated", PhotoLogic.monthLabel(PhotoLogic.monthKey("")))
        assertEquals("/api/v1/photos/ph1/image?w=1920", PhotoLogic.largeUrl("ph1"))
    }

    // ---- Skip intro / Skip credits / Next episode focus on a TV ----
    private fun target(tv: Boolean = true, menu: Boolean = false, error: Boolean = false, controls: Boolean = false, skip: Boolean = false, next: Boolean = false) =
        PromptLogic.focusTarget(tv, menu, error, controls, skip, next)

    @Test fun tvPromptTakesTheFocusWhenTheControlsAreHidden() {
        assertEquals(PlayerFocus.Prompt, target(skip = true))
        assertEquals(PlayerFocus.Prompt, target(next = true))
        assertEquals(PlayerFocus.Root, target())
    }

    @Test fun promptNeverStealsFocusFromControlsPanelsOrTheErrorScreen() {
        assertEquals(PlayerFocus.Controls, target(controls = true, skip = true, next = true))
        assertEquals(PlayerFocus.Menu, target(menu = true, controls = true, skip = true, next = true))
        assertEquals(PlayerFocus.Error, target(error = true, skip = true, next = true))
    }

    @Test fun phoneKeepsItsBehaviour() {
        // the next-episode card is touch only on a phone (it doesn't take focus); Skip keeps its old focus
        assertEquals(PlayerFocus.Root, target(tv = false, next = true))
        assertEquals(PlayerFocus.Prompt, target(tv = false, skip = true))
        assertFalse(PromptLogic.showsAlone(false, false, false, false, false, true, true))
    }

    @Test fun onlyTheFocusedPromptHidesTheRestOnATv() {
        assertTrue(PromptLogic.showsAlone(true, false, false, false, false, true, false))
        assertTrue(PromptLogic.showsAlone(true, false, false, false, false, false, true))
        assertFalse(PromptLogic.showsAlone(true, false, false, false, true, true, true)) // controls already up
        assertFalse(PromptLogic.showsAlone(true, false, true, false, false, true, true)) // a panel is open
        assertFalse(PromptLogic.showsAlone(true, true, false, false, false, true, true)) // picture in picture
        assertFalse(PromptLogic.showsAlone(true, false, false, false, false, false, false)) // no prompt
    }
}
