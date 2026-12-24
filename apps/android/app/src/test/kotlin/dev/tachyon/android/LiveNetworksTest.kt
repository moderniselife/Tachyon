package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

class LiveNetworksTest {
    private val now = Iso.ms("2026-01-01T22:00:00Z")!!
    private fun prog(id: String, start: String, stop: String, cats: List<String> = emptyList(), icon: String? = "http://x/$id.jpg") =
        Programme(id = id, start = start, stop = stop, title = id, categories = cats, icon = icon)
    private fun ch(id: String, now: Programme?, fav: Boolean = false, net: String = "n1") =
        Channel(id = id, name = id, now = now, favourite = fav, network = ChannelNetwork(net, net))

    @Test fun networksDecodeWithShelfAndOlderServers() {
        val full = TachyonJson.decodeFromString(LiveNetworkList.serializer(), """{"items":[{"id":"seven","name":"Seven","colour":"#ff0000","logo":"http://t/l.png","logoChannelId":"c1","channelCount":15,"onNowCount":9,"thumbs":["a","b"],"preview":[{"id":"c1","name":"7","number":"7","network":{"id":"seven","name":"Seven","colour":"#ff0000"},"now":{"id":"p","start":"2026-01-01T21:57:00Z","stop":"2026-01-01T22:57:00Z","title":"Footy","categories":["Sports"]}}]}]}""")
        val n = full.items.single()
        assertEquals(15, n.channelCount); assertEquals("c1", n.preview.single().id); assertEquals("seven", n.preview.single().network?.id)
        val old = TachyonJson.decodeFromString(LiveNetworkList.serializer(), """{"items":[{"id":"a","name":"A","channelCount":3}]}""").items.single()
        assertTrue(old.preview.isEmpty()); assertNull(old.colour); assertEquals(0, old.onNowCount)
    }

    @Test fun featuredPrefersSportThenFilmThenFavourite() {
        val sport = ch("sport", prog("s", "2026-01-01T21:30:00Z", "2026-01-01T23:00:00Z", listOf("Sports")))
        val film = ch("film", prog("f", "2026-01-01T21:30:00Z", "2026-01-01T23:30:00Z", listOf("Movie")))
        val plain = ch("plain", prog("p", "2026-01-01T21:30:00Z", "2026-01-01T23:30:00Z"))
        val fav = ch("fav", prog("v", "2026-01-01T21:30:00Z", "2026-01-01T23:30:00Z"), fav = true)
        assertEquals("sport", LiveNetworksLogic.pickFeatured(listOf(plain, film, sport), now)?.channel?.id)
        assertEquals("film", LiveNetworksLogic.pickFeatured(listOf(plain, film), now)?.channel?.id)
        assertEquals("fav", LiveNetworksLogic.pickFeatured(listOf(plain, fav), now)?.channel?.id)
        assertEquals("plain", LiveNetworksLogic.pickFeatured(listOf(plain), now)?.channel?.id)
        // a programme that has finished is not on now
        val over = ch("over", prog("o", "2026-01-01T20:00:00Z", "2026-01-01T21:00:00Z", listOf("Sports")))
        assertNull(LiveNetworksLogic.pickFeatured(listOf(over), now))
        // sport nearly over loses to a film well under way
        val ending = ch("ending", prog("e", "2026-01-01T21:00:00Z", "2026-01-01T22:05:00Z", listOf("Sports")))
        assertEquals("film", LiveNetworksLogic.pickFeatured(listOf(ending, film), now)?.channel?.id)
        // favourite network counts
        assertEquals("plain", LiveNetworksLogic.pickFeatured(listOf(ch("x", null), plain), now, setOf("n1"))?.channel?.id)
    }

    @Test fun wordsAndColours() {
        val ns = listOf(LiveNetwork("a", "A", channelCount = 10_174), LiveNetwork("b", "B", channelCount = 1, onNowCount = 1))
        assertEquals("2 networks · 10,175 channels · on now across free-to-air and your own channels", LiveNetworksLogic.subtitle(ns))
        assertEquals("1 channel · 1 on now", LiveNetworksLogic.counts(ns[1]))
        assertEquals(0xFFFF8800L, LiveNetworksLogic.colour("#ff8800")); assertNull(LiveNetworksLogic.colour(null)); assertNull(LiveNetworksLogic.colour("red"))
        assertEquals("/api/v1/livetv/channels/c1/logo", LiveNetworksLogic.logoPath("c1", "http://tuner.lan/l.png"))
        assertEquals("/art/x", LiveNetworksLogic.logoPath("c1", "/art/x")); assertNull(LiveNetworksLogic.logoPath("c1", null))
    }
}
