package dev.tachyon.android

import dev.tachyon.android.data.EmailSignInLink
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class EmailSignInTest {
    private val token = "a1b2c3d4e5f6a7b8c9d0a1b2c3d4e5f6a1b2c3d4e5f6a7b8c9d0a1b2c3d4e5f6"

    @Test fun `a sign-in link names the server and the token`() {
        val l = EmailSignInLink.parse("tachyon://signin?s=https%3A%2F%2Ftv.example.org&t=$token")!!
        assertEquals("https://tv.example.org", l.server)
        assertEquals(token, l.token)
    }

    @Test fun `things that are not a sign-in link are refused`() {
        assertNull(EmailSignInLink.parse(null))
        assertNull(EmailSignInLink.parse("tachyon://pair?s=https%3A%2F%2Fx.org&c=AB2C3D"))
        assertNull(EmailSignInLink.parse("tachyon://signin?s=ftp%3A%2F%2Fx.org&t=$token"))
        assertNull(EmailSignInLink.parse("tachyon://signin?s=https%3A%2F%2Fx.org&t=short"))
        assertNull(EmailSignInLink.parse("tachyon://signin?s=https%3A%2F%2Fx.org&t=$token%26x"))
    }
}

class RelayLinkTest {
    @org.junit.Test fun `the relay page for a TV keeps the code after the hash`() {
        assertEquals("https://relay.example.org/tv#c=AB2C3D", dev.tachyon.android.data.relayTvLink("https://relay.example.org/", "ab2-c3d"))
    }
}
