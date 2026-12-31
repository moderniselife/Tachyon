package dev.tachyon.android

import dev.tachyon.android.data.*
import dev.tachyon.android.util.PlaybackStats
import org.junit.Assert.*
import org.junit.Test

class PlaybackStatsTest {
    private val session = PlaySession(
        id = "abcd-1234-efgh-5678", title = TitleCard(id = "t", title = "A Film"), url = "https://example.invalid/hls?token=secret",
        container = "mkv", tracks = listOf(PlayTrack(2, "audio", "eac3", "eng", default = true)),
        video = VideoInfo("hevc", 3840, 2160, 20000), sourceLabel = "Real Drive · indexed", fileId = "f1",
        versions = listOf(Version("f1", label = "4K HDR10 · Remux", hdr = "hdr10", audioChannels = 6)),
        method = "transcode", hlsUrl = "https://example.invalid/hls?token=secret", reasons = listOf("The video is HEVC and this device cannot decode it"),
    )

    @Test fun throughputAveragesWhatWasDownloadedAndForgetsOldPieces() {
        val m = PlaybackStats.ThroughputMeter(5_000)
        assertNull(m.bitsPerSecond(0))
        m.add(0, 100, 0)
        m.add(500_000, 1000, 0)
        m.add(2_000_000, 1000, 9_000)
        assertEquals(16_000_000L, m.bitsPerSecond(9_000))
    }

    @Test fun stallsCountOnceAndIncludeOneStillGoingOn() {
        val c = PlaybackStats.StallCounter()
        c.begin(1000); c.begin(1500); c.end(3000); c.begin(5000)
        assertEquals(2, c.count)
        assertEquals(3000L, c.totalAt(6000))
    }

    @Test fun labels() {
        assertEquals("12.4 Mbps", PlaybackStats.rate(12_400_000))
        assertEquals("850 kbps", PlaybackStats.rate(850_000))
        assertEquals("–", PlaybackStats.rate(null))
        assertEquals(listOf("stereo", "5.1", "7.1"), listOf(2, 6, 8).map { PlaybackStats.channels(it) })
        assertEquals("abcd1234", PlaybackStats.shortSession("abcd-1234-efgh-5678"))
        assertEquals("HLG", PlaybackStats.hdrName(7)); assertNull(PlaybackStats.hdrName(3))
        assertTrue(PlaybackStats.decoderKind("c2.android.hevc.decoder")!!.endsWith("(software)"))
        assertTrue(PlaybackStats.decoderKind("c2.qti.hevc.decoder")!!.endsWith("(hardware)"))
        assertNull(PlaybackStats.decoderKind(""))
        assertEquals(listOf("AAC", "E-AC3", "AC3", "DTS-HD"), listOf("audio/mp4a-latm", "audio/eac3", "audio/ac3", "audio/vnd.dts.hd").map { PlaybackStats.audioName(it) })
        assertNull(PlaybackStats.subtitleFormat("application/x-media3-cues")); assertEquals("VTT", PlaybackStats.subtitleFormat("text/vtt"))
    }

    @Test fun panelShowsWhatHowAndHowItIsGoingWithNoAddresses() {
        val live = PlaybackStats.Live("ExoPlayer", throughputBps = 30_000_000, levelBps = 8_000_000, bufferAheadMs = 12_340, stalls = 1, stalledMs = 2500, frameRate = 23.976f, droppedFrames = 3, app = "Android 0.1.5")
        val text = PlaybackStats.text(PlaybackStats.sections(session, live))
        for (line in listOf("Video: HEVC · 3840×2160", "HDR: HDR10", "Frame rate: 24.0 fps", "Audio: EAC3 · ENG · 5.1", "Mode: Transcode",
            "Network speed: 30.0 Mbps", "Stream needs: 8.0 Mbps", "Buffer ahead: 12.3 s", "Stalls: 1 (2.5 s)", "Dropped frames: 3", "Last error: None", "Session: abcd1234")) assertTrue(line, text.contains(line))
        assertFalse(Regex("https?:|token|secret|abcd-1234").containsMatchIn(text))
    }

    @Test fun theTvSignalAndTheAppWindowAreTwoRows() {
        val rows = PlaybackStats.sections(session, PlaybackStats.Live("ExoPlayer", screen = "1920×1080", output = "3840×2160")).flatMap { it.rows }.toMap()
        assertEquals("3840×2160", rows["Display output"])
        assertEquals("1920×1080", rows["App window"])
        assertNull(rows["Screen"])
    }
}
