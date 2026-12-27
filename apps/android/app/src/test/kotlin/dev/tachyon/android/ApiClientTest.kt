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

    @Test fun categoriesNarrowALibraryAndASearch() = runBlocking {
        server.enqueue(ok(fixture("page.json")))
        api.libraryTitles("lib1", "all", "title", null, 60, listOf("action", "british"))
        assertEquals("/api/v1/libraries/lib1/titles?filter=all&sort=title&limit=60&categories=action%2Cbritish", server.takeRequest().path)
        server.enqueue(ok("""{"items":[]}"""))
        api.search("cartoon", listOf("anime"))
        assertEquals("/api/v1/search?q=cartoon&categories=anime", server.takeRequest().path)
    }

    @Test fun hideListIsReadAndSavedWhole() = runBlocking {
        val body = """{"categories":[{"id":"anime","name":"Anime","group":"Genres","hidden":true},{"id":"dark","name":"Dark","group":"Moods","hidden":false}]}"""
        server.enqueue(ok(body))
        val rows = api.hiddenCategories()
        assertEquals(listOf(true, false), rows.map { it.hidden })
        assertEquals("/api/v1/categories/hidden", server.takeRequest().path)
        server.enqueue(ok(body))
        assertEquals(2, api.setHiddenCategories(listOf("anime", "dark")).size)
        val put = server.takeRequest()
        assertEquals("PUT", put.method)
        assertEquals("""{"ids":["anime","dark"]}""", put.body.readUtf8())
    }

    @Test fun playPostsCapabilityProfile() = runBlocking {
        server.enqueue(ok(fixture("play.json")))
        val s = api.play("e1", Capabilities.build(setOf("video/hevc"), 1080, false))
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

    @Test fun playbackErrorsKeepTheirWordsAndHaveDefaults() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(410).setBody("{\"error\":{\"code\":\"stream_stopped\",\"message\":\"Server maintenance, back in 10 minutes\"}}"))
        try { api.progress("s1", 1000, false); fail() } catch (e: ApiException) {
            assertTrue(e.isStreamStopped); assertEquals("Server maintenance, back in 10 minutes", e.message)
        }
        // no message from the server: the same words the docs list
        server.enqueue(MockResponse().setResponseCode(410).setBody("{\"error\":{\"code\":\"stream_stopped\",\"message\":\"\"}}"))
        try { api.progress("s1", 1000, false); fail() } catch (e: ApiException) { assertEquals("This stream was stopped by the server", e.message) }
        server.enqueue(MockResponse().setResponseCode(404).setBody("{\"error\":{\"code\":\"title_missing\"}}"))
        try { api.play("t1", DeviceProfile(emptyList(), emptyList(), emptyList(), 1080, false, emptyList(), true)); fail() } catch (e: ApiException) {
            assertEquals("This title isn't in the library any more", e.message)
        }
        server.enqueue(MockResponse().setResponseCode(424).setBody("{\"error\":{\"code\":\"channel_unavailable\"}}"))
        try { api.livePlay("c1", DeviceProfile(emptyList(), emptyList(), emptyList(), 1080, false, emptyList(), true)); fail() } catch (e: ApiException) {
            assertEquals("This channel isn't available right now", e.message)
        }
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

    @Test fun searchHasASeparateHiddenByYouList() = runBlocking {
        val card = """{"id":"t1","kind":"movie","title":"Wicked: For Good","meta":"","art":{"bg":"#000","ink":"#fff"}}"""
        server.enqueue(ok("""{"items":[],"hidden":[$card]}"""))
        val r = api.searchAll("wicked")
        assertTrue(r.items.isEmpty())
        assertEquals(listOf("t1"), r.hidden.map { it.id })
        // an older server has no such list
        server.enqueue(ok("""{"items":[$card]}"""))
        assertTrue(api.searchAll("wicked").hidden.isEmpty())
    }

    @Test fun searchAndChildren() = runBlocking {
        server.enqueue(ok("{\"items\":[]}"))
        assertTrue(api.search("one piece").isEmpty())
        assertEquals("/api/v1/search?q=one%20piece", server.takeRequest().path)
        server.enqueue(ok("[]"))
        assertTrue(api.children("t1").isEmpty())
    }

    @Test fun noServerYetFailsLikeALostConnection() = runBlocking {
        conn = Conn("", null, null)
        // the saved settings load a moment after start: a request before that must be an IOException (kept for later), not a crash
        try { api.status(); fail() } catch (e: java.io.IOException) { assertEquals("No server set", e.message) }
        assertEquals(0, server.requestCount)
    }
}

class ApiClientV2Test {
    private lateinit var server: MockWebServer
    private lateinit var api: ApiClient

    @Before fun setUp() {
        server = MockWebServer().also { it.start() }
        val c = Conn(server.url("/").toString().trimEnd('/'), "tok", "p2")
        api = ApiClient(conn = { c })
    }
    @After fun tearDown() { server.shutdown() }
    private fun ok(body: String) = MockResponse().setBody(body).setHeader("Content-Type", "application/json")

    @Test fun selectProfilePostsPin() = runBlocking {
        server.enqueue(ok(fixture("profile_login.json")))
        val r = api.selectProfile("p1", "1234")
        assertEquals("tok.p2", r.token)
        val req = server.takeRequest()
        assertEquals("POST", req.method); assertEquals("/api/v1/auth/profile", req.path)
        assertEquals("{\"profileId\":\"p1\",\"pin\":\"1234\"}", req.body.readUtf8())
    }

    @Test fun wrongPinIs403ApiException() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(403).setBody("""{"error":{"code":"forbidden","message":"wrong pin"}}"""))
        try { api.selectProfile("p1", "0000"); fail() } catch (e: ApiException) { assertEquals(403, e.status) }
        Unit
    }

    @Test fun playSendsAudioAndStart() = runBlocking {
        server.enqueue(ok(fixture("play_hls.json")))
        val s = api.play("e2", Capabilities.build(emptySet(), 1080, false), audioIndex = 2, startMs = 90000)
        assertTrue(s.isHls)
        val body = server.takeRequest().body.readUtf8()
        assertTrue(body.contains("\"audioIndex\":2") && body.contains("\"startMs\":90000"))
    }

    @Test fun watchlistAndQueueRoutes() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(ok(fixture("queue.json")))
        server.enqueue(ok(fixture("queue_step.json")))
        api.setWatchlist("m1", true); api.setWatchlist("m1", false)
        val q = api.createQueue(QueueState.request(playlistId = "pl1", shuffle = true))
        assertEquals("q1", q.id)
        assertEquals("e2", api.queueNext("q1").item?.id)
        assertEquals("PUT", server.takeRequest().method)
        assertEquals("DELETE", server.takeRequest().method)
        val qr = server.takeRequest(); assertEquals("/api/v1/queues", qr.path)
        assertEquals("/api/v1/queues/q1/next", server.takeRequest().path)
    }

    @Test fun liveTvRoutes() = runBlocking {
        server.enqueue(ok(fixture("livetv_channels.json")))
        server.enqueue(ok(fixture("livetv_play.json")))
        server.enqueue(MockResponse().setResponseCode(201).setBody(fixture("livetv_recordings.json").let { it.substring(it.indexOf('{', 1), it.lastIndexOf('}', it.length - 3) + 1) }))
        assertEquals(2, api.liveChannels().size)
        assertEquals("/api/v1/livetv/channels?nowNext=true", server.takeRequest().path)
        val s = api.livePlay("ch1", Capabilities.build(emptySet(), 1080, false))
        assertEquals("ls1", s.id)
        assertEquals("/api/v1/livetv/channels/ch1/play", server.takeRequest().path)
        api.record("p2")
        val r = server.takeRequest()
        assertEquals("/api/v1/livetv/recordings", r.path); assertEquals("{\"programmeId\":\"p2\"}", r.body.readUtf8())
    }

    @Test fun problemsAreReportedFromTheList() = runBlocking {
        server.enqueue(ok("""{"items":[{"key":"wrong_language","kind":"audio","label":"Wrong audio language"}]}"""))
        server.enqueue(ok("""{"id":"7","status":"open"}"""))
        val p = api.issueProblems().single()
        assertEquals("Audio", p.heading)
        server.takeRequest()
        api.reportIssue("42", p.key, "  ")
        val body = server.takeRequest().body.readUtf8()
        assertTrue(body, "\"problem\":\"wrong_language\"" in body && "\"titleId\":\"42\"" in body && "message" !in body.replace("\"message\":null", ""))
    }

    @Test fun liveChannelsComeAPageAtATime() = runBlocking {
        server.enqueue(ok("""{"items":[{"id":"c1","name":"BBC News","number":"10151"}],"total":137,"offset":0}"""))
        server.enqueue(ok("""{"items":[{"id":"n1","name":"Seven","channelCount":12}]}"""))
        server.enqueue(MockResponse().setResponseCode(404).setBody("{}"))
        val p = api.liveChannelPage("bbc ", limit = 8)
        assertEquals(137, p.total ?: 0); assertEquals("10151", p.items[0].number)
        val path = server.takeRequest().path!!
        assertTrue(path, path.startsWith("/api/v1/livetv/channels?") && "q=bbc" in path && "limit=8" in path && "offset=0" in path)
        assertEquals(12, api.liveNetworks()[0].channelCount)
        server.takeRequest()
        assertEquals("an older server has no networks", emptyList<LiveNetwork>(), api.liveNetworks())
    }

    @Test fun playPostsFileId() = runBlocking {
        server.enqueue(ok(fixture("play_versions.json")))
        val dp = DeviceProfile(listOf("mp4"), listOf("h264"), listOf("aac"), 1080, false, listOf("vtt"), true)
        val s = api.play("m1", dp, startMs = 90_000, fileId = "103")
        val req = server.takeRequest()
        assertEquals("POST", req.method); assertEquals("/api/v1/titles/m1/play", req.path)
        val body = req.body.readUtf8()
        assertTrue(body.contains("\"fileId\":\"103\"")); assertTrue(body.contains("\"startMs\":90000"))
        assertEquals("103", s.fileId)
    }

    @Test fun pinAndRatingBodiesCarryExplicitNulls() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(204)); server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(MockResponse().setResponseCode(204)); server.enqueue(MockResponse().setResponseCode(204))
        api.setProfilePin("p1", "4321", "1234")
        var r = server.takeRequest()
        assertEquals("PUT", r.method); assertEquals("/api/v1/profiles/p1/pin", r.path)
        assertEquals("{\"pin\":\"4321\",\"currentPin\":\"1234\"}", r.body.readUtf8())
        api.setProfilePin("p1", null, "4321")
        assertEquals("{\"pin\":null,\"currentPin\":\"4321\"}", server.takeRequest().body.readUtf8())
        api.setProfileRating("p2", "PG")
        r = server.takeRequest(); assertEquals("/api/v1/profiles/p2/rating", r.path); assertEquals("{\"maxRating\":\"PG\"}", r.body.readUtf8())
        api.setProfileRating("p2", null)
        assertEquals("{\"maxRating\":null}", server.takeRequest().body.readUtf8())
    }

    @Test fun forbiddenPinChangeKeepsServerMessage() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(403).setBody("{\"error\":{\"code\":\"forbidden\",\"message\":\"a limited profile can't change its PIN\"}}"))
        try { api.setProfilePin("p2", "1234", null); fail() } catch (e: ApiException) {
            assertEquals(403, e.status); assertEquals("a limited profile can't change its PIN", e.message)
        }
    }

}
