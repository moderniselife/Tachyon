package dev.tachyon.android

import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.util.Format
import dev.tachyon.android.util.TrackLabels
import dev.tachyon.android.util.Urls
import org.junit.Assert.*
import org.junit.Test

class UtilTest {
    @Test fun normalizeServer() {
        assertEquals("http://192.168.1.5:8790", Urls.normalizeServer("192.168.1.5"))
        assertEquals("http://192.168.1.5:8790", Urls.normalizeServer("  192.168.1.5/  "))
        assertEquals("http://tachyon.local:9000", Urls.normalizeServer("http://tachyon.local:9000/api"))
        assertEquals("https://media.example.com", Urls.normalizeServer("https://media.example.com/"))
        assertEquals("https://media.example.com:8443", Urls.normalizeServer("https://media.example.com:8443"))
        assertEquals("http://host:8790", Urls.normalizeServer("http://host"))
        assertNull(Urls.normalizeServer(""))
        assertNull(Urls.normalizeServer("http://"))
    }

    @Test fun mediaUrls() {
        assertEquals("http://h:8790/api/v1/art/abc?w=400&token=tok", Urls.media("http://h:8790", "/api/v1/art/abc", "tok", 400))
        assertEquals("http://h:8790/api/v1/art/abc?w=7&token=tok", Urls.media("http://h:8790/", "/api/v1/art/abc?w=7", "tok", 400))
        assertEquals("http://h:8790/stream/s/a.mkv?token=xyz", Urls.media("http://h:8790", "/stream/s/a.mkv?token=xyz", "tok"))
        assertEquals("https://cdn.example/x.jpg?token=t", Urls.media("http://h", "https://cdn.example/x.jpg", "t", 300))
        assertEquals("http://h/api/v1/art/a", Urls.media("http://h", "/api/v1/art/a", null))
        assertNull(Urls.media("http://h", null, "t"))
    }

    @Test fun clockAndRuntime() {
        assertEquals("2:05", Format.clock(125_000))
        assertEquals("1:02:05", Format.clock(3_725_000))
        assertEquals("0:00", Format.clock(-5))
        assertEquals("2h 11m", Format.runtime(7_860_000))
        assertEquals("2h", Format.runtime(7_200_000))
        assertEquals("25m", Format.runtime(1_500_000))
        assertNull(Format.runtime(null))
        assertEquals("14 min left", Format.left(1_320_000, 480_000))
        assertEquals("1 min left", Format.left(1_320_000, 1_319_000))
        assertNull(Format.left(null, 1))
    }

    @Test fun badgesAndLines() {
        assertEquals("Binge Ready", Format.badgeLabel("binge-ready"))
        assertEquals("New Episode", Format.badgeLabel("new-episode"))
        assertEquals("Returning", Format.badgeLabel("returning"))
        assertEquals("New Series", Format.badgeLabel("new-series"))
        assertNull(Format.badgeLabel(null))
        val ep = TitleCard(id = "e", kind = "episode", title = "T", code = "S02 E05", durationMs = 1_320_000, positionMs = 480_000)
        assertEquals("S02 E05 · 14 min left", Format.episodeLine(ep))
        assertEquals("148 eps", Format.episodeLine(TitleCard(id = "s", kind = "show", title = "S", meta = "148 eps")))
    }

    @Test fun trackLabels() {
        assertEquals("English · Dolby Digital 5.1", TrackLabels.label("en", null, "audio/ac3", 6, "Track 1"))
        assertEquals("Track 2", TrackLabels.label(null, null, null, null, "Track 2"))
        assertEquals("Japanese · Commentary · AAC Stereo", TrackLabels.label("ja", "Commentary", "audio/mp4a-latm", 2, "x"))
    }
}
