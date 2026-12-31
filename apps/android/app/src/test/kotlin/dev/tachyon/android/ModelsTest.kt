package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

private fun fixture(name: String) = object {}.javaClass.getResource("/fixtures/$name")!!.readText()

class ModelsTest {
    private val json = TachyonJson

    @Test fun homeDecodes() {
        val home = json.decodeFromString(HomeData.serializer(), fixture("home.json"))
        assertEquals("One Piece", home.hero?.title)
        assertEquals("E1092", home.hero?.next?.code)
        assertEquals(360000L, home.hero?.next?.positionMs)
        assertTrue(home.hero!!.next!!.isEpisode)
        assertEquals(2, home.rows.size)
        assertTrue(home.rows[0].landscape)
        assertFalse(home.rows[1].landscape)
        assertEquals("binge-ready", home.rows[1].items[0].badge)
        assertFalse(home.rows[1].items[0].isEpisode) // unknown key someFutureField ignored
        assertNull(home.rows[1].items[0].progress)
        assertEquals("#E8DCC4", home.rows[0].items[0].art.bg)
    }

    @Test fun loginDecodes() {
        val r = json.decodeFromString(LoginResponse.serializer(), fixture("login.json"))
        assertEquals("tok.abc", r.token)
        assertTrue(r.user.admin)
        assertEquals(listOf("Joe", "Kid"), r.profiles.map { it.name })
    }

    @Test fun playSessionDecodes() {
        val s = json.decodeFromString(PlaySession.serializer(), fixture("play.json"))
        assertEquals("video/x-matroska", s.mime)
        assertEquals("mkv", s.container)
        assertEquals(120000L, s.startMs)
        assertEquals(3, s.tracks.size)
        assertEquals("subtitle", s.tracks[2].type)
        assertEquals(1080, s.video?.height)
        assertNull(s.next); assertNull(s.hlsUrl); assertEquals("direct", s.method); assertTrue(s.subtitles.isEmpty()); assertNull(s.markers); assertNull(s.trickplay)
        assertEquals("/stream/src/a/b.mkv?token=xyz", s.playbackUrl); assertFalse(s.isHls)
    }

    @Test fun playSessionHlsDecodes() {
        val s = json.decodeFromString(PlaySession.serializer(), fixture("play_hls.json"))
        assertEquals("transcode", s.method)
        assertTrue(s.isHls)
        assertEquals("/api/v1/hls/s2/master.m3u8", s.playbackUrl)
        assertEquals(2, s.reasons.size)
        assertEquals(listOf(4, 1000), s.subtitles.map { it.index })
        assertTrue(s.subtitles[0].default); assertTrue(s.subtitles[1].forced); assertTrue(s.subtitles[1].external)
        assertEquals(30000L, s.markers?.introStartMs); assertEquals(1420000L, s.markers?.creditsStartMs)
        assertEquals(2, s.trickplay?.sheetCount)
        assertEquals("e2", s.title.id)
    }

    @Test fun titleDetailAndPage() {
        val d = json.decodeFromString(TitleDetail.serializer(), fixture("detail.json"))
        assertEquals(20, d.seasonCount)
        assertEquals(1, d.seasons.size)
        assertEquals(1, d.seasons[0].number)
        val p = json.decodeFromString(Page.serializer(TitleCard.serializer()), fixture("page.json"))
        assertEquals("c2", p.nextCursor)
        assertEquals(1, p.items.size)
    }

    @Test fun statusAndNullHandling() {
        val s = json.decodeFromString(ServerStatus.serializer(), fixture("status.json"))
        assertEquals(42, s.sources.single().latencyMs)
        assertEquals(140L, s.medianStartMs)
        assertNull(s.indexedFiles)
    }

    @Test fun requestBodyShape() {
        val p = Capabilities.build(setOf("video/hevc", "audio/ac3", "video/avc"), 2160, true)
        val txt = json.encodeToString(PlayRequest.serializer(), PlayRequest(p))
        val root = kotlinx.serialization.json.Json.parseToJsonElement(txt).let { it as kotlinx.serialization.json.JsonObject }
        val prof = root["profile"] as kotlinx.serialization.json.JsonObject
        assertEquals(setOf("containers", "videoCodecs", "audioCodecs", "maxHeight", "hdr", "subtitles", "hls", "hardwareH264Only"), prof.keys)
        // stereo asked for: the server mixes surround down with the voices at full level
        val st = json.encodeToString(PlayRequest.serializer(), PlayRequest(Capabilities.withSurround(p, keep = false)))
        val sp = (kotlinx.serialization.json.Json.parseToJsonElement(st) as kotlinx.serialization.json.JsonObject)["profile"] as kotlinx.serialization.json.JsonObject
        assertEquals("2", sp["maxAudioChannels"].toString())
    }
}
