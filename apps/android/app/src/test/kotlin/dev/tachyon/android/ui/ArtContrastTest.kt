package dev.tachyon.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ArtContrastTest {
    @Test fun whiteArtGetsAHeavyLayerAndDarkArtALightOne() {
        val white = ArtContrast.of(IntArray(16) { 0xFFFFFF })
        val dark = ArtContrast.of(IntArray(16) { 0x101010 })
        assertEquals(1f, white, 0.001f)
        assertEquals(0.84f, ArtContrast.scrimFor(white), 0.001f)
        assertEquals(ArtContrast.MIN, ArtContrast.scrimFor(dark), 0.001f)
    }

    @Test fun whiteTextStaysReadableOnTheLayer() {
        // what's left of white art under the layer, against white text: WCAG AA (4.5:1) or better
        val left = 1f * (1f - ArtContrast.scrimFor(1f))
        assertTrue((1.05f) / (left + 0.05f) >= 4.5f)
    }

    @Test fun aBrightPatchCountsEvenIfMostIsDark() {
        val px = IntArray(16) { if (it < 12) 0x000000 else 0xFFFFFF }
        assertTrue(ArtContrast.scrimFor(ArtContrast.of(px)) > 0.8f)
    }
}
