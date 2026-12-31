package dev.tachyon.android

import dev.tachyon.android.data.Capabilities
import dev.tachyon.android.data.StartNotes
import org.junit.Assert.*
import org.junit.Test

class CapabilitiesTest {
    @Test fun mapsMimeTypesToCodecNames() {
        val p = Capabilities.build(setOf("video/avc", "video/hevc", "video/av01", "audio/ac3", "audio/eac3", "audio/vnd.dts", "AUDIO/OPUS"), 2160, true)
        assertTrue(p.videoCodecs.containsAll(listOf("h264", "hevc", "av1")))
        assertFalse("vp9" in p.videoCodecs)
        assertTrue(p.audioCodecs.containsAll(listOf("aac", "ac3", "eac3", "dts", "opus")))
        assertEquals(listOf("mkv", "mp4", "webm", "ts"), p.containers)
        assertEquals(2160, p.maxHeight)
        assertTrue(p.hdr)
        assertEquals(listOf("srt", "ass", "vtt", "pgs"), p.subtitles)
        assertTrue(p.hls)
    }

    @Test fun alwaysIncludesBaseline() {
        val p = Capabilities.build(emptySet(), 1080, false)
        assertEquals(listOf("h264"), p.videoCodecs)
        assertTrue("aac" in p.audioCodecs)
    }

    @Test fun tenBitH264IsConvertedUnlessADecoderTakesIt() {
        assertTrue(Capabilities.build(setOf("video/avc"), 1080, false).hardwareH264Only)
        assertFalse(Capabilities.build(setOf("video/avc"), 1080, false, h264High10 = true).hardwareH264Only)
    }

    @Test fun asksForStereoUnlessSurroundIsKept() {
        val p = Capabilities.build(setOf("audio/ac3"), 1080, false)
        assertNull("detection alone asks for nothing", p.maxAudioChannels)
        assertEquals(2, Capabilities.withSurround(p, keep = false).maxAudioChannels)
        assertNull(Capabilities.withSurround(p, keep = true).maxAudioChannels)
        assertEquals(p.audioCodecs, Capabilities.withSurround(p, keep = false).audioCodecs)
    }

    @Test fun aConversionIsToldOnceAndJoinsTheEpisodeNote() {
        val n = StartNotes()
        assertEquals("Converting A.", n.text(null, "Converting A."))
        assertNull(n.text(null, "Converting A."))
        assertEquals("Now on S1E8. Converting B.", n.text("Now on S1E8.", "Converting B."))
        assertEquals("Now on S1E9.", n.text("Now on S1E9.", null))
    }
}
