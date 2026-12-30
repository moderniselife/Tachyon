package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

class QualityTest {
    private val json = TachyonJson

    @Test fun unknownSettingsAreAuto() {
        assertEquals("auto", QualityLogic.parse(null))
        assertEquals("auto", QualityLogic.parse("ultra"))
        assertEquals("medium", QualityLogic.parse("medium"))
    }

    @Test fun anOlderServerSendsNoQuality() {
        val s = json.decodeFromString(PlayQuality.serializer(), """{"setting":"auto","level":"original","automatic":false,"options":[{"id":"original","label":"Original"},{"id":"high","label":"High (1080p)"}]}""")
        assertEquals("auto", QualityLogic.chosen(s))
        assertEquals(2, s.options.size)
        assertTrue(QualityLogic.advisable(s))
        assertFalse(QualityLogic.advisable(null))
    }

    @Test fun aSessionTheServerLoweredIsStillAutoAndAdvisable() {
        val s = PlayQuality(setting = "high", level = "high", automatic = true, reason = "connection")
        assertEquals("auto", QualityLogic.chosen(s))
        assertTrue(QualityLogic.advisable(s))
        assertFalse(QualityLogic.advisable(PlayQuality(setting = "original")))
    }

    @Test fun onlyLongFreezesCountAsStallsAndAsRunningTotals() {
        val m = QualityLogic.StallMeter()
        m.begin(1000); assertFalse(m.end(1800))
        m.begin(5000); assertTrue(m.end(9000))
        assertEquals(1 to 4000L, m.totals(10_000))
        m.begin(20_000)
        assertEquals(2 to 16_000L, m.totals(32_000))
        m.cancel()
        assertEquals(1 to 4000L, m.totals(40_000))
    }

    @Test fun theRequestCarriesQualityOnlyWhenAsked() {
        val p = DeviceProfile(emptyList(), emptyList(), emptyList(), 1080, false, emptyList(), true)
        val body = json.encodeToString(PlayRequest.serializer(), PlayRequest(p, quality = "auto"))
        assertTrue(body.contains("\"quality\":\"auto\""))
        assertFalse(body.contains("qualityReason"))
    }
}
