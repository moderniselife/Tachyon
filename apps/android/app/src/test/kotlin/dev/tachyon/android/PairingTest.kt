package dev.tachyon.android

import dev.tachyon.android.data.*
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test

class PairingTest {
    @Test fun aTypedCodeIsReadLoosely() {
        assertEquals(PairLink("AB2C3D", null), PairLink.parse(" ab2-c3d "))
        assertNull(PairLink.parse("AB0C3D")) // no 0, O, 1, I or L in a code
        assertNull(PairLink.parse("AB2C3"))
    }

    @Test fun theQrCodeRoundTrips() {
        val link = PairLink.link("http://192.168.1.20:8790", "AB2C3D")
        assertEquals("tachyon://pair?s=http%3A%2F%2F192.168.1.20%3A8790&c=AB2C3D", link)
        assertEquals(PairLink("AB2C3D", "http://192.168.1.20:8790"), PairLink.parse(link))
    }

    @Test fun theWebFormIsReadAndAnythingElseIsNot() {
        assertEquals(PairLink("AB2C3D", "https://tachyon.example.com"), PairLink.parse("https://tachyon.example.com/pair?c=AB2C3D"))
        for (bad in listOf("", "hello", "https://example.com/other?c=AB2C3D", "tachyon://join?c=AB2C3D", "tachyon://pair?c=nope", "javascript:alert(1)"))
            assertNull(bad, PairLink.parse(bad))
        // a server that is not http(s) is dropped
        assertEquals(PairLink("AB2C3D", null), PairLink.parse("tachyon://pair?s=javascript%3Aalert(1)&c=AB2C3D"))
    }

    @Test fun aLinkIsForItsServerOnly() {
        assertTrue(PairLink("AB2C3D", null).isFor("http://a:1"))
        assertTrue(PairLink("AB2C3D", "http://a:1").isFor("http://a:1/"))
        assertFalse(PairLink("AB2C3D", "http://b:1").isFor("http://a:1"))
    }

    private lateinit var server: MockWebServer
    @Before fun up() { server = MockWebServer().also { it.start() } }
    @After fun down() { server.shutdown() }

    @Test fun theTvAsksWithNoSignInAndThePhoneAnswersWithItsOwn() = runBlocking {
        val base = server.url("/").toString().trimEnd('/')
        val api = ApiClient(conn = { Conn(base, "phone-token", "p1") }, onUnauthorized = {})
        fun ok(b: String) = MockResponse().setBody(b).setHeader("Content-Type", "application/json")

        server.enqueue(ok("""{"code":"AB2C3D","secret":"s3","expiresIn":600}"""))
        val start = api.pairStart(base, "Android TV")
        assertEquals("AB2C3D", start.code)
        val r1 = server.takeRequest()
        assertEquals("POST /api/v1/auth/pair/start", "${r1.method} ${r1.path}")
        assertNull(r1.getHeader("Authorization"))

        server.enqueue(ok("""{"status":"pending"}"""))
        assertEquals("pending", api.pairPoll(base, "AB2C3D", "s3").status)
        val r2 = server.takeRequest()
        assertEquals("/api/v1/auth/pair/AB2C3D?secret=s3", r2.path)
        assertNull(r2.getHeader("Authorization"))

        server.enqueue(ok("""{"valid":true,"device":"Apple TV"}"""))
        assertEquals("Apple TV", api.pairInfo("AB2C3D").device)
        assertEquals("Bearer phone-token", server.takeRequest().getHeader("Authorization"))

        server.enqueue(ok("""{"ok":true,"device":"Apple TV"}"""))
        assertTrue(api.pairApprove("AB2C3D").ok)
        val r4 = server.takeRequest()
        assertEquals("/api/v1/auth/pair", r4.path)
        assertEquals("""{"code":"AB2C3D"}""", r4.body.readUtf8())
    }
}
