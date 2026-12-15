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

    @Test fun anythingElseIsIgnored() {
        assertNull(DeepLink.parse(null))
        assertNull(DeepLink.parse("https://example.com/party/ABC234"))
        assertNull(DeepLink.parse("tachyon://party/ABC"))
        assertNull(DeepLink.parse("tachyon://party"))
        assertNull(DeepLink.parse("tachyon://settings/x"))
        assertNull(DeepLink.parse("tachyon://live/%zz"))
    }
}
