package dev.tachyon.android

import dev.tachyon.android.data.*
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test

private fun fixture(name: String) = object {}.javaClass.getResource("/fixtures/$name")!!.readText()

class ApiClientTest {
    private lateinit var server: MockWebServer
    private var conn = Conn("", "tok", "p2")
    private lateinit var api: ApiClient
    private var unauthorized = 0

    @Before fun setUp() {
        server = MockWebServer().also { it.start() }
        conn = Conn(server.url("/").toString().trimEnd('/'), "tok", "p2")
        api = ApiClient(conn = { conn }, onUnauthorized = { unauthorized++ })
    }
    @After fun tearDown() { server.shutdown() }

    private fun ok(body: String) = MockResponse().setBody(body).setHeader("Content-Type", "application/json")

    @Test fun sendsBearerAndProfileHeaders() = runBlocking {
        server.enqueue(ok(fixture("status.json")))
        api.status()
        val r = server.takeRequest()
        assertEquals("/api/v1/status", r.path)
        assertEquals("Bearer tok", r.getHeader("Authorization"))
        assertEquals("p2", r.getHeader("X-Tachyon-Profile"))
    }

    @Test fun pagedLibraryQuery() = runBlocking {
        server.enqueue(ok(fixture("page.json")))
        val p = api.libraryTitles("lib1", "unwatched", "title", "c1", 60)
        assertEquals("c2", p.nextCursor)
        val r = server.takeRequest()
        assertEquals("/api/v1/libraries/lib1/titles?filter=unwatched&sort=title&limit=60&cursor=c1", r.path)
    }

    @Test fun playPostsCapabilityProfile() = runBlocking {
        server.enqueue(ok(fixture("play.json")))
        val s = api.play("e1", Capabilities.build(setOf("video/hevc"), 1080, emptyList()))
        assertEquals("s1", s.id)
        val r = server.takeRequest()
        assertEquals("POST", r.method)
        assertEquals("/api/v1/titles/e1/play", r.path)
        val body = r.body.readUtf8()
        assertTrue(body.contains("\"profile\""))
        assertTrue(body.contains("\"hevc\""))
        assertTrue(body.contains("\"mkv\""))
    }

    @Test fun progressAndStop() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(MockResponse().setResponseCode(204))
        api.progress("s1", 12_000, true)
        api.stop("s1", 15_000)
        val a = server.takeRequest(); val b = server.takeRequest()
        assertEquals("/api/v1/sessions/s1/progress", a.path)
        assertEquals("{\"positionMs\":12000,\"paused\":true}", a.body.readUtf8())
        assertEquals("/api/v1/sessions/s1/stop", b.path)
        assertEquals("{\"positionMs\":15000}", b.body.readUtf8())
    }

    @Test fun watchedPostAndDelete() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(204)); server.enqueue(MockResponse().setResponseCode(204))
        api.setWatched("t1", true); api.setWatched("t1", false)
        assertEquals("POST", server.takeRequest().method)
        assertEquals("DELETE", server.takeRequest().method)
    }

    @Test fun nextCanBeNull() = runBlocking {
        server.enqueue(ok("null"))
        assertNull(api.next("t1"))
    }

    @Test fun errorEnvelopeAndUnauthorized() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(404).setBody(fixture("error.json")))
        try { api.title("nope"); fail() } catch (e: ApiException) {
            assertEquals(404, e.status); assertEquals("not_found", e.code); assertEquals("no such title", e.message)
        }
        server.enqueue(MockResponse().setResponseCode(401).setBody("{\"error\":{\"code\":\"unauthorized\",\"message\":\"bad token\"}}"))
        try { api.home(); fail() } catch (e: ApiException) { assertTrue(e.isUnauthorized) }
        assertEquals(1, unauthorized)
        // a failed login must not sign the user out
        server.enqueue(MockResponse().setResponseCode(401).setBody("{\"error\":{\"code\":\"bad_credentials\",\"message\":\"nope\"}}"))
        try { api.login("a", "b"); fail() } catch (e: ApiException) { assertEquals("bad_credentials", e.code) }
        assertEquals(1, unauthorized)
    }

    @Test fun setupFlow() = runBlocking {
        server.enqueue(ok("{\"needed\":true}"))
        assertTrue(api.setupNeeded())
        server.enqueue(ok(fixture("login.json")))
        val r = api.setup("joe", "pw")
        assertEquals("tok.abc", r.token)
        server.takeRequest()
        val req = server.takeRequest()
        assertEquals("/api/v1/auth/setup", req.path)
        assertEquals("{\"username\":\"joe\",\"password\":\"pw\"}", req.body.readUtf8())
    }

    @Test fun searchAndChildren() = runBlocking {
        server.enqueue(ok("{\"items\":[]}"))
        assertTrue(api.search("one piece").isEmpty())
        assertEquals("/api/v1/search?q=one%20piece", server.takeRequest().path)
        server.enqueue(ok("[]"))
        assertTrue(api.children("t1").isEmpty())
    }
}
