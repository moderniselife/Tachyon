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
        assertNull(s.next); assertNull(s.hlsUrl); assertNull(s.method); assertTrue(s.subtitles.isEmpty())
    }

    @Test fun playSessionFutureFields() {
        val s = json.decodeFromString(PlaySession.serializer(), fixture("play_future.json"))
        assertEquals("remux", s.method)
        assertEquals("/hls/s2/master.m3u8", s.hlsUrl)
        assertEquals("vtt", s.subtitles.single().format)
        assertTrue(s.subtitles.single().default)
        assertNull(s.durationMs)
        assertEquals("#000000", s.title.art.bg)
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
        val p = Capabilities.build(setOf("video/hevc", "audio/ac3", "video/avc"), 2160, listOf("hdr10"))
        val txt = json.encodeToString(PlayRequest.serializer(), PlayRequest(p))
        val root = kotlinx.serialization.json.Json.parseToJsonElement(txt).let { it as kotlinx.serialization.json.JsonObject }
        val prof = root["profile"] as kotlinx.serialization.json.JsonObject
        assertEquals(setOf("containers", "videoCodecs", "audioCodecs", "maxHeight", "hdr", "subtitles", "hls"), prof.keys)
    }
}
