package dev.tachyon.android

import dev.tachyon.android.data.*
import dev.tachyon.android.util.Handoff
import dev.tachyon.android.util.Versions
import org.junit.Assert.*
import org.junit.Test

private fun fx(name: String) = object {}.javaClass.getResource("/fixtures/$name")!!.readText()

class VersionsTest {
    private val detail = TachyonJson.decodeFromString(TitleDetail.serializer(), fx("detail_versions.json"))
    private val versions = detail.versions

    @Test fun detailDecodesVersions() {
        assertEquals(5, versions.size)
        val v = versions[0]
        assertEquals("101", v.fileId); assertEquals(58_200_000_000L, v.size); assertEquals(2160, v.resolution)
        assertEquals("hdr10", v.hdr); assertTrue(v.atmos); assertTrue(v.preferred); assertNull(v.edition)
        assertEquals("Director's Cut", versions[2].edition)
    }

    @Test fun titleWithoutVersionsDecodesEmpty() {
        val d = TachyonJson.decodeFromString(TitleDetail.serializer(), fx("detail.json"))
        assertTrue(d.versions.isEmpty())
    }

    @Test fun playSessionCarriesFileIdAndVersions() {
        val s = TachyonJson.decodeFromString(PlaySession.serializer(), fx("play_versions.json"))
        assertEquals("103", s.fileId); assertEquals(5, s.versions.size)
        val plain = TachyonJson.decodeFromString(PlaySession.serializer(), fx("play.json"))
        assertNull(plain.fileId); assertTrue(plain.versions.isEmpty())
    }

    @Test fun groupsByEditionInOrderOfFirstAppearance() {
        val g = Versions.groupByEdition(versions)
        assertEquals(listOf<String?>(null, "Director's Cut", "Extended"), g.map { it.edition })
        assertEquals(listOf("Standard", "Director's Cut", "Extended"), g.map { it.name })
        assertEquals(listOf("101", "102"), g[0].versions.map { it.fileId })
        assertEquals(listOf("103", "105"), g[1].versions.map { it.fileId }) // best first, as served
        assertEquals(listOf("104"), g[2].versions.map { it.fileId })
        assertTrue(Versions.groupByEdition(emptyList()).isEmpty())
    }

    @Test fun rowTextHasLabelAndDecimalSize() {
        assertEquals("4K HDR10 · Remux · Atmos · 58.2 GB", Versions.text(versions[0]))
        assertEquals("Director's Cut · 720p · WEB-DL · stereo · 3.4 MB", Versions.text(versions[4]))
        assertEquals("0 B", Versions.bytes(0)); assertEquals("999 B", Versions.bytes(999)); assertEquals("1.50 KB", Versions.bytes(1500))
    }

    @Test fun defaultIsThePreferredElseFirst() {
        assertEquals("101", Versions.default(versions)?.fileId)
        val noPreferred = versions.map { it.copy(preferred = false) }
        assertEquals("101", Versions.default(noPreferred)?.fileId)
        val second = versions.mapIndexed { i, v -> v.copy(preferred = i == 1) }
        assertEquals("102", Versions.default(second)?.fileId)
        assertNull(Versions.default(emptyList()))
    }

    @Test fun resolveFallsBackWhenPickIsGone() {
        assertEquals("103", Versions.resolve(versions, "103")?.fileId)
        assertEquals("101", Versions.resolve(versions, "999")?.fileId)
        assertEquals("101", Versions.resolve(versions, null)?.fileId)
    }

    @Test fun playRequestSendsFileIdOnlyWhenPicked() {
        val dp = DeviceProfile(listOf("mp4"), listOf("h264"), listOf("aac"), 1080, false, listOf("vtt"), true)
        val with = TachyonJson.encodeToString(PlayRequest.serializer(), PlayRequest(dp, startMs = 5000, fileId = "103"))
        assertTrue(with.contains("\"fileId\":\"103\"")); assertTrue(with.contains("\"startMs\":5000"))
        val without = TachyonJson.encodeToString(PlayRequest.serializer(), PlayRequest(dp))
        assertFalse(without.contains("fileId"))
    }

    // ---- web reader handoff ----

    @Test fun handoffUrlPutsSessionInTheFragment() {
        val url = Handoff.readerUrl("http://tachyon.lan:8790/", "42", "abcdef0123456789.tok", "7")
        assertEquals("http://tachyon.lan:8790/read/42#handoff=abcdef0123456789.tok&profile=7", url)
        val query = url.substringBefore('#')
        assertFalse(query.contains("abcdef")) // never in the path or query, so never in server logs
        assertFalse(query.contains("?"))
    }

    @Test fun handoffEscapesAndOmitsMissingParts() {
        val url = Handoff.readerUrl("https://t.example", "a b", "ab+cd/ef=gh~ijklmnop", null)
        assertEquals("https://t.example/read/a%20b#handoff=ab%2Bcd%2Fef%3Dgh~ijklmnop", url)
        assertEquals("https://t.example/read/9", Handoff.readerUrl("https://t.example", "9", null, "1"))
        assertEquals("https://t.example/read/9", Handoff.readerUrl("https://t.example", "9", "  ", "1"))
    }
}
