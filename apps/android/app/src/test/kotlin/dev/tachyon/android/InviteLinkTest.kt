package dev.tachyon.android

import dev.tachyon.android.data.InviteLink
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class InviteLinkTest {
    private val host = InviteLink.LANDING_HOST

    @Test fun theLandingPageLinkGivesServerCodeAndName() {
        val l = InviteLink.parse("https://$host/join#s=https%3A%2F%2Ftv%2Eexample%2Ecom%3A8443&c=abcd2345&n=Home%20%26%20Co")
        assertEquals(InviteLink("https://tv.example.com:8443", "ABCD2345", "Home & Co"), l)
    }

    @Test fun theAddressShownIsHostAndPortOnly() {
        assertEquals("tv.example.com:8443", InviteLink("https://u:pw@tv.example.com:8443/x?y=1", "ABCD2345", "n").address)
    }

    @Test fun theAppLinkTheLandingPageOpensGivesTheSame() {
        val l = InviteLink.parse("tachyon://join?s=http%3A%2F%2F10.0.0.2%3A8790&c=ABCD2345&n=Home")
        assertEquals(InviteLink("http://10.0.0.2:8790", "ABCD2345", "Home"), l)
    }

    @Test fun aMissingNameGetsAPlainOne() {
        assertEquals("a Tachyon server", InviteLink.parse("tachyon://join?s=http%3A%2F%2Fa%3A1&c=ABCD2345")?.name)
    }

    @Test fun anythingElseIsNotAnInvite() {
        assertNull(InviteLink.parse(null))
        assertNull(InviteLink.parse("hello"))
        assertNull(InviteLink.parse("https://example.com/join#s=http%3A%2F%2Fa%3A1&c=ABCD2345")) // not our landing host
        assertNull(InviteLink.parse("tachyon://join?s=javascript%3Aalert(1)&c=ABCD2345"))
        assertNull(InviteLink.parse("tachyon://join?s=http%3A%2F%2Fa%3A1&c=x"))
        assertNull(InviteLink.parse("tachyon://party/ABCDEF"))
    }
}
