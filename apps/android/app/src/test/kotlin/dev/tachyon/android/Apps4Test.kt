package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

private fun fx(name: String) = object {}.javaClass.getResource("/fixtures/$name")!!.readText()

class ChapterLogicTest {
    private val s = TachyonJson.decodeFromString(PlaySession.serializer(), fx("play_extras.json"))

    @Test fun decodesChaptersAndLoudness() {
        assertEquals(3, s.chapters.size)
        assertEquals(312_000L, s.chapters[1].startMs)
        assertEquals(-5.8, s.loudness!!.gainDb, 0.0001)
        // sessions without them still decode
        val plain = TachyonJson.decodeFromString(PlaySession.serializer(), fx("play_hls.json"))
        assertTrue(plain.chapters.isEmpty()); assertNull(plain.loudness)
    }

    @Test fun chapterAt() {
        assertEquals(-1, ChapterLogic.at(emptyList(), 5))
        assertEquals(0, ChapterLogic.at(s.chapters, 0))
        assertEquals(0, ChapterLogic.at(s.chapters, 311_999))
        assertEquals(1, ChapterLogic.at(s.chapters, 312_000))
        assertEquals(2, ChapterLogic.at(s.chapters, 9_000_000))
        assertEquals(-1, ChapterLogic.at(listOf(Chapter(10_000, 20_000, "x")), 5_000))
    }

    @Test fun namesAreNumberedWhenMissing() {
        assertEquals("Opening", ChapterLogic.name(s.chapters[0], 0))
        assertEquals("Chapter 2", ChapterLogic.name(s.chapters[1], 1)) // empty title
        assertEquals("Chapter 1", ChapterLogic.name(Chapter(0, 1, null), 0))
        assertEquals("Chapter 1", ChapterLogic.name(Chapter(0, 1, "  "), 0))
        assertEquals("Opening", ChapterLogic.labelAt(s.chapters, 100))
        assertNull(ChapterLogic.labelAt(emptyList(), 100))
    }

    @Test fun ticksSkipTheFirstAndTheEnds() {
        val t = ChapterLogic.ticks(s.chapters, 1_500_000)
        assertEquals(2, t.size)
        assertEquals(0.208f, t[0], 0.001f)
        assertEquals(0.5633f, t[1], 0.001f)
        assertTrue(ChapterLogic.ticks(s.chapters, 0).isEmpty())
        assertTrue(ChapterLogic.ticks(emptyList(), 1000).isEmpty())
        assertTrue(ChapterLogic.ticks(listOf(Chapter(0, 5), Chapter(999_900, 1_000_000)), 1_000_000).isEmpty()) // 99.99% is the end
    }
}

class LoudnessLogicTest {
    private val s = TachyonJson.decodeFromString(PlaySession.serializer(), fx("play_extras.json"))

    @Test fun negativeGainTurnsDown() {
        assertEquals(0.5129f, LoudnessLogic.factor(s.loudness, true), 0.001f) // -5.8 dB
        assertEquals(0.5f, LoudnessLogic.factor(Loudness(-20.0, -3.0, -6.0206), true), 0.001f)
    }

    @Test fun otherwiseUntouched() {
        assertEquals(1f, LoudnessLogic.factor(s.loudness, false), 0f) // toggle off
        assertEquals(1f, LoudnessLogic.factor(null, true), 0f)
        assertEquals(1f, LoudnessLogic.factor(Loudness(-24.0, -3.0, 4.0), true), 0f) // the volume never goes above 100%: boostMillibels does the turning up
        assertEquals(1f, LoudnessLogic.factor(Loudness(-20.0, -3.0, 0.0), true), 0f)
    }

    @Test fun quietTitlesAreTurnedUpWithAnEnhancerButNotPastTheCap() {
        assertEquals(400, LoudnessLogic.boostMillibels(Loudness(-24.0, -6.0, 4.0), true))
        assertEquals(900, LoudnessLogic.boostMillibels(Loudness(-40.0, -20.0, 20.0), true)) // capped at 9 dB
        assertEquals(0, LoudnessLogic.boostMillibels(Loudness(-24.0, -6.0, 4.0), false))   // toggle off
        assertEquals(0, LoudnessLogic.boostMillibels(Loudness(-14.0, -1.0, -6.0), true))   // loud: turned down instead
        assertEquals(0, LoudnessLogic.boostMillibels(Loudness(-20.0, -3.0, 0.0), true))
        assertEquals(0, LoudnessLogic.boostMillibels(null, true))
    }

    @Test fun threeEpisodesInARowDoNotDrift() {
        val seen = listOf(-6.0206, 0.0, -6.0206).map { LoudnessLogic.factor(Loudness(-20.0, -3.0, it), true) }
        assertEquals(0.5f, seen[0], 0.001f)
        assertEquals(1f, seen[1], 0f)
        assertEquals(seen[0], seen[2], 0f) // each starts from its own gain, never from the last volume
    }

    @Test fun neverSilent() { assertEquals(0.05f, LoudnessLogic.factor(Loudness(0.0, 0.0, -60.0), true), 0.0001f) }
}

class SubtitleLogicTest {
    private val hits = TachyonJson.decodeFromString(SubtitleHits.serializer(), fx("subtitles_search.json")).items

    @Test fun languageDefault() {
        assertEquals("fr", SubtitleLogic.defaultLanguage("fr", "de"))
        assertEquals("pt", SubtitleLogic.defaultLanguage(" PT ", null))
        assertEquals("de", SubtitleLogic.defaultLanguage(null, "de"))
        assertEquals("de", SubtitleLogic.defaultLanguage("  ", "de-AT"))
        assertEquals("en", SubtitleLogic.defaultLanguage(null, null))
        assertEquals("en", SubtitleLogic.defaultLanguage("", ""))
        val prefs = TachyonJson.decodeFromString(Preferences.serializer(), fx("preferences.json"))
        assertEquals("fr", SubtitleLogic.defaultLanguage(prefs.subtitleLanguage, "en"))
    }

    @Test fun languageOptions() {
        assertEquals("en", SubtitleLogic.options("en")[0].first)
        val o = SubtitleLogic.options("pl")
        assertEquals("pl" to "PL", o[0]); assertEquals(13, o.size)
        assertEquals("German", SubtitleLogic.languageName("de")); assertEquals("XX", SubtitleLogic.languageName("xx"))
    }

    @Test fun resultsAndBadges() {
        assertEquals(2, hits.size)
        assertEquals(listOf("Trusted uploader"), SubtitleLogic.badges(hits[0]))
        assertEquals(listOf("Hearing impaired", "Machine translated", "AI translated"), SubtitleLogic.badges(hits[1]))
        assertEquals("Movie.2010.1080p.BluRay.x264-GRP", SubtitleLogic.title(hits[0]))
        assertEquals("Unnamed release", SubtitleLogic.title(hits[1]))
        assertEquals("12,400 downloads · 23.976 fps", SubtitleLogic.meta(hits[0]))
        assertEquals("1 download", SubtitleLogic.meta(hits[1]))
        assertEquals("5 downloads · 25 fps", SubtitleLogic.meta(hits[0].copy(downloads = 5, fps = 25.0)))
        assertEquals("SubDL", SubtitleLogic.meta(hits[1].copy(downloads = 0, provider = "SubDL")))
    }

    @Test fun downloadResultAndNewTrack() {
        val d = TachyonJson.decodeFromString(SubtitleDownload.serializer(), fx("subtitles_download.json"))
        assertEquals(18, d.remaining)
        val after = TachyonJson.decodeFromString(PlaySession.serializer(), fx("play_extras.json")).subtitles
        assertEquals(2000, SubtitleLogic.pickDownloaded(emptyList(), after)?.index)
        assertNull(SubtitleLogic.pickDownloaded(listOf(2000), after)) // already known
        assertTrue(SubtitleLogic.isOpenSubtitlesTrack(after.last()))
        assertFalse(SubtitleLogic.isOpenSubtitlesTrack(after.last().copy(title = "English")))
        assertFalse(SubtitleLogic.isOpenSubtitlesTrack(after.last().copy(index = 1000)))
    }

    @Test fun errors() {
        assertEquals("Subtitle search is not set up on this server.", SubtitleLogic.errorMessage(ApiException(404, "not_found", "x")))
        assertEquals("Quota used", SubtitleLogic.errorMessage(ApiException(503, "unavailable", "Quota used")))
        assertTrue(SubtitleLogic.errorMessage(ApiException(503, "unavailable", "")).contains("limit"))
        assertEquals("boom", SubtitleLogic.errorMessage(RuntimeException("boom")))
    }

    @Test fun statusFixture() { assertTrue(TachyonJson.decodeFromString(SubtitlesStatus.serializer(), fx("subtitles_status.json")).enabled) }
}

class RequestLogicTest {
    private val hits = TachyonJson.decodeFromString(RequestHits.serializer(), fx("requests_search.json")).items
    private val mine = TachyonJson.decodeFromString(MediaRequests.serializer(), fx("requests_list.json")).items

    @Test fun statusMapping() {
        assertEquals("Not requested", RequestLogic.statusLabel("none"))
        assertEquals("Waiting for approval", RequestLogic.statusLabel("pending"))
        assertEquals("Searching", RequestLogic.statusLabel("searching"))
        assertEquals("Downloading", RequestLogic.statusLabel("sent"))
        assertEquals("Downloading", RequestLogic.statusLabel("processing"))
        assertEquals("Partly available", RequestLogic.statusLabel("partial"))
        assertEquals("Available", RequestLogic.statusLabel("available"))
        assertEquals("Approved", RequestLogic.statusLabel("approved"))
        assertEquals("Declined", RequestLogic.statusLabel("declined"))
        assertEquals("Not found yet", RequestLogic.statusLabel("failed"))
        assertEquals("Mystery", RequestLogic.statusLabel("mystery"))
        assertEquals("Waiting for approval", RequestLogic.statusLabel(mine[0].status))
        assertEquals("Approved", RequestLogic.statusLabel(mine[1].status))
    }

    @Test fun searchHits() {
        assertEquals(3, hits.size)
        assertEquals("Film", RequestLogic.kindLabel(hits[0].mediaType)); assertEquals("Series", RequestLogic.kindLabel(hits[1].mediaType))
        assertEquals("1999 · Film", RequestLogic.meta(hits[0].year, hits[0].mediaType))
        assertEquals("Film", RequestLogic.meta(null, "movie"))
        assertTrue(RequestLogic.canRequest(hits[0], true))
        assertFalse(RequestLogic.canRequest(hits[0], false)) // limited profile
        assertFalse(RequestLogic.canRequest(hits[1], true)) // partly available already
        assertFalse(RequestLogic.canRequest(hits[2], true)) // in the library
        assertEquals("Request", RequestLogic.requestLabel(hits[0])); assertEquals("Request all seasons", RequestLogic.requestLabel(hits[1]))
        assertEquals("t42", hits[2].titleId)
    }

    @Test fun listAndStatus() {
        assertEquals(listOf(1, 2), mine[1].seasons)
        assertNull(mine[0].seasons)
        val st = TachyonJson.decodeFromString(RequestsStatus.serializer(), fx("requests_status.json"))
        assertTrue(RequestLogic.visible(st)); assertFalse(RequestLogic.visible(RequestsStatus(false, true))); assertFalse(RequestLogic.visible(null))
    }

    @Test fun createBody() {
        assertEquals("""{"mediaType":"movie","tmdbId":603}""", TachyonJson.encodeToString(CreateRequestBody.serializer(), CreateRequestBody("movie", 603)))
    }
}

class CastLogicTest {
    private val s = TachyonJson.decodeFromString(PlaySession.serializer(), fx("play_extras.json"))

    @Test fun profileMatchesTheWebApp() {
        val p = CastLogic.profile()
        assertEquals(listOf("mp4", "ts"), p.containers)
        assertEquals(listOf("h264"), p.videoCodecs)
        assertEquals(listOf("aac", "ac3", "eac3", "mp3"), p.audioCodecs)
        assertEquals(1080, p.maxHeight); assertFalse(p.hdr); assertEquals(listOf("vtt"), p.subtitles); assertTrue(p.hls)
        val u = CastLogic.profile(uhd = true)
        assertEquals(listOf("h264", "hevc"), u.videoCodecs); assertEquals(2160, u.maxHeight)
        assertEquals("CC1AD845", CastLogic.APP_ID)
        assertEquals("A1B2C3D4", CastLogic.receiverId("a1b2c3d4"))
        assertEquals("CC1AD845", CastLogic.receiverId(null))
        assertEquals("CC1AD845", CastLogic.receiverId("nope"))
    }

    @Test fun uhdFromModelName() {
        assertTrue(CastLogic.deviceSupportsUhd("Chromecast Ultra"))
        assertTrue(CastLogic.deviceSupportsUhd("Chromecast with Google TV"))
        assertFalse(CastLogic.deviceSupportsUhd("Chromecast"))
        assertFalse(CastLogic.deviceSupportsUhd("Google Home Max audio 4K"))
        assertFalse(CastLogic.deviceSupportsUhd(null))
    }

    @Test fun localOrigins() {
        assertTrue(CastLogic.isLocalOrigin("http://localhost:8790"))
        assertTrue(CastLogic.isLocalOrigin("http://127.0.0.1:8790"))
        assertTrue(CastLogic.isLocalOrigin("http://tachyon.localhost"))
        assertFalse(CastLogic.isLocalOrigin("http://192.168.1.5:8790"))
        assertFalse(CastLogic.isLocalOrigin("https://tachyon.example.com"))
    }

    @Test fun hlsSourceIsAbsoluteAndTokenless() {
        val src = CastLogic.source(s, "http://192.168.1.5:8790", "tok")
        assertEquals("http://192.168.1.5:8790/api/v1/hls/s2/master.m3u8", src.url)
        assertEquals("application/x-mpegURL", src.contentType); assertTrue(src.hls)
    }

    @Test fun directSourceCarriesTheToken() {
        val direct = s.copy(method = "direct", hlsUrl = null, url = "/stream/src/Movie.mp4", mime = "video/mp4")
        val src = CastLogic.source(direct, "https://tachyon.example.com/", "tok")
        assertEquals("https://tachyon.example.com/stream/src/Movie.mp4?token=tok", src.url)
        assertEquals("video/mp4", src.contentType); assertFalse(src.hls)
        assertEquals("https://x.test/stream/a?token=old", CastLogic.absoluteUrl("/stream/a?token=old", "https://x.test", "new"))
        assertEquals("https://other.test/a", CastLogic.absoluteUrl("https://other.test/a", "https://x.test"))
    }

    @Test fun textTracksShiftIds() {
        val t = CastLogic.tracks(s.subtitles, "http://192.168.1.5:8790")
        val os = t.last()
        assertEquals(2001, os.trackId); assertEquals(2000, os.index)
        assertEquals("http://192.168.1.5:8790/api/v1/subtitles/s2/2000.vtt", os.url)
        assertEquals("OS Movie.2010.1080p.BluRay", os.name)
    }
}
