package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

class DubTest {
    private val json = TachyonJson

    @Test fun languagesDecodeAsTheServerSendsThem() {
        val d = json.decodeFromString(DubLanguages.serializer(), """
            {"enabled":true,"languages":[{"code":"ar-EG","name":"Arabic (Egyptian)","voice":"v1"},{"code":"en","name":"English","voice":"v2"}],
             "preferred":{"language":"ar-EG","mix":"voice"},"mixes":[{"id":"duck","name":"With the original sound underneath"},{"id":"voice","name":"Voices only"}]}""")
        assertTrue(d.enabled); assertEquals("ar-EG", d.languages[0].code); assertEquals("voice", d.preferred.mix); assertEquals(2, d.mixes.size)
        // an older server, or dubbing off: nothing to show
        val off = json.decodeFromString(DubLanguages.serializer(), """{"enabled":false,"languages":[],"kidsBlocked":true}""")
        assertFalse(off.enabled); assertTrue(off.kidsBlocked)
        assertFalse(json.decodeFromString(DubLanguages.serializer(), "{}").enabled)
    }

    @Test fun preferencesWithAndWithoutDub() {
        val p = json.decodeFromString(Preferences.serializer(), """{"subtitleLanguage":"en","dubLanguage":"ar-EG","dubMix":"voice"}""")
        assertEquals("ar-EG", p.dubLanguage); assertEquals("voice", p.dubMix)
        val old = json.decodeFromString(Preferences.serializer(), """{"subtitleLanguage":"en","autoSubtitles":true}""")
        assertNull(old.dubLanguage); assertEquals("duck", old.dubMix)
    }

    @Test fun dubTracksAreToldApart() {
        val s = json.decodeFromString(PlayTrack.serializer(), """{"index":5001,"type":"audio","codec":"aac","language":"ar-EG","title":"Arabic (Egyptian) (dub, voice only)","generated":"ai-dub","state":"pending"}""")
        assertTrue(DubLogic.isDubTrack(s))
        assertFalse(DubLogic.isDubTrack(json.decodeFromString(PlayTrack.serializer(), """{"index":1,"type":"audio","codec":"eac3"}""")))
    }

    @Test fun renditionNamesMapToTheMix() {
        assertEquals("duck", DubLogic.mixOfLabel("Arabic (Egyptian) (dub)"))
        assertEquals("voice", DubLogic.mixOfLabel("Arabic (Egyptian) (dub, voice only)"))
        assertNull(DubLogic.mixOfLabel("Original")); assertNull(DubLogic.mixOfLabel("English")); assertNull(DubLogic.mixOfLabel(null))
        assertTrue(DubLogic.matches("English (dub)", "en", "en", "duck"))
        assertFalse(DubLogic.matches("English (dub)", "en", "en", "voice"))
        assertFalse(DubLogic.matches("English (dub)", "en", "ar-EG", "duck"))
        assertTrue(DubLogic.matches("Arabic (Egyptian) (dub)", "ar-eg", "ar-EG", "duck"))
        assertTrue(DubLogic.sameLanguage("ar_EG", "ar-eg")); assertFalse(DubLogic.sameLanguage("ar", "ar-EG")); assertFalse(DubLogic.sameLanguage(null, null))
    }

    @Test fun sessionOffersADubOnlyForItsLanguage() {
        val title = json.decodeFromString(PlaySession.serializer(), """{"id":"s","title":{"id":"t","kind":"movie","title":"X"},"url":"/u","method":"transcode","hlsUrl":"/h","tracks":[
            {"index":1,"type":"audio","language":"en"},
            {"index":5000,"type":"audio","language":"ar-EG","title":"Arabic (Egyptian) (dub)","generated":"ai-dub"}]}""")
        assertTrue(DubLogic.offers(title, "ar-EG")); assertFalse(DubLogic.offers(title, "fr"))
        assertEquals(1, DubLogic.dubTracks(title).size)
    }

    @Test fun stateLinesAreWords() {
        assertEquals("Dub starting, about 20 s", DubLogic.line(DubStatus("preparing", 0.0, 19.6)))
        assertEquals("Dub starting", DubLogic.line(DubStatus("preparing")))
        assertEquals("Catching up with the dub", DubLogic.line(DubStatus("preparing", 3.0, 5.0)))
        assertEquals("Monthly AI limit reached. The original sound is playing.", DubLogic.line(DubStatus("stopped")))
        assertEquals("The speech service did not answer. The original sound is playing.", DubLogic.line(DubStatus("failed", error = "The speech service did not answer")))
        assertEquals("The dub stopped working. The original sound is playing.", DubLogic.line(DubStatus("failed")))
        assertNull(DubLogic.line(DubStatus("ready", 30.0))); assertNull(DubLogic.line(null)); assertNull(DubLogic.line(DubStatus("off")))
    }
}
