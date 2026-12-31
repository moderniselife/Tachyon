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

    @Test fun surroundOutputOnlyForHdmiLinksThatTakeMoreThanTwoChannels() {
        val hdmi = android.media.AudioDeviceInfo.TYPE_HDMI
        val arc = android.media.AudioDeviceInfo.TYPE_HDMI_ARC
        val ac3 = android.media.AudioFormat.ENCODING_AC3
        val pcm = android.media.AudioFormat.ENCODING_PCM_16BIT
        // a receiver: 8-channel PCM
        assertTrue(Capabilities.surroundOutput(listOf(Capabilities.AudioOut(hdmi, 8, setOf(pcm)))))
        // ARC with only Dolby Digital passthrough
        assertTrue(Capabilities.surroundOutput(listOf(Capabilities.AudioOut(arc, 2, setOf(pcm, ac3)))))
        // eARC (type 29)
        assertTrue(Capabilities.surroundOutput(listOf(Capabilities.AudioOut(29, 8, setOf(pcm)))))
        // a stereo-only TV
        assertFalse(Capabilities.surroundOutput(listOf(Capabilities.AudioOut(hdmi, 2, setOf(pcm)))))
        // speaker, headphones, Bluetooth, unknown: stereo even if they claim channels
        assertFalse(Capabilities.surroundOutput(listOf(Capabilities.AudioOut(android.media.AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, 2, setOf(pcm)))))
        assertFalse(Capabilities.surroundOutput(listOf(Capabilities.AudioOut(android.media.AudioDeviceInfo.TYPE_BLUETOOTH_A2DP, 8, setOf(ac3)))))
        assertFalse(Capabilities.surroundOutput(emptyList()))
    }

    @Test fun anExplicitChoiceBeatsTheDetection() {
        assertTrue(Capabilities.keepSurround(null, true))
        assertFalse(Capabilities.keepSurround(null, false))
        assertTrue(Capabilities.keepSurround(true, false))
        assertFalse(Capabilities.keepSurround(false, true))
        assertTrue(Capabilities.surroundNote(null, true).startsWith("Automatic (surround)"))
        assertTrue(Capabilities.surroundNote(null, false).startsWith("Automatic (stereo)"))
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
