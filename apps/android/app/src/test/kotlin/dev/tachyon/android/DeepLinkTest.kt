package dev.tachyon.android

import dev.tachyon.android.data.DeepLink
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DeepLinkTest {
    @Test fun partyLinkGivesTheCode() {
        assertEquals(DeepLink.Party("ABC234"), DeepLink.parse("tachyon://party/ABC234"))
        assertEquals(DeepLink.Party("ABC234"), DeepLink.parse("tachyon://party/abc234/?utm=x"))
    }

    @Test fun liveLinkGivesTheChannel() {
        assertEquals(DeepLink.Live("ch 1"), DeepLink.parse("tachyon://live/ch%201"))
        assertEquals(DeepLink.Live("c9"), DeepLink.parse("TACHYON://live/c9"))
    }

    @Test fun sharedLinkGivesTheItemAndItsServer() {
        assertEquals(DeepLink.Item("title", "t1", "https://tv.example.com"), DeepLink.parse("tachyon://title/t1?s=https%3A%2F%2Ftv.example.com%2F"))
        assertEquals(DeepLink.Item("book", "b 1", null), DeepLink.parse("tachyon://book/b%201"))
        assertEquals(DeepLink.Item("album", "a1", "http://10.0.0.2:8790"), DeepLink.parse("tachyon://album/a1?s=http%3A%2F%2F10.0.0.2%3A8790"))
        assertNull(DeepLink.parse("tachyon://title/t1?s=javascript%3Aalert").let { (it as? DeepLink.Item)?.server })
    }

    @Test fun shareLinkIsTheServerPlusThePage() {
        assertEquals("https://tv.example.com/title/t1?from=share", dev.tachyon.android.data.ShareLink.url("https://tv.example.com/", "title", "t1"))
        assertEquals("http://h:8790/book/a%20b?from=share", dev.tachyon.android.data.ShareLink.url("http://h:8790", "book", "a b"))
        assertEquals(true, dev.tachyon.android.data.ShareLink.same("https://TV.example.com/", "https://tv.example.com"))
    }

    @Test fun anythingElseIsIgnored() {
        assertNull(DeepLink.parse(null))
        assertNull(DeepLink.parse("https://example.com/party/ABC234"))
        assertNull(DeepLink.parse("tachyon://party/ABC"))
        assertNull(DeepLink.parse("tachyon://party"))
        assertNull(DeepLink.parse("tachyon://settings/x"))
        assertNull(DeepLink.parse("tachyon://live/%zz"))
    }
}
