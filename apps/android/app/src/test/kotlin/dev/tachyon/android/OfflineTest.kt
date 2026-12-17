package dev.tachyon.android

import dev.tachyon.android.data.*
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okio.Buffer
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException

private fun fixture(name: String) = object {}.javaClass.getResource("/fixtures/$name")!!.readText()

class OfflineLogicTest {
    @Test fun ladderMatchesTheServer() {
        assertEquals(listOf("original", "high", "medium", "low"), OfflineLogic.RUNGS.map { it.id })
        assertEquals(8128, OfflineLogic.RUNGS[1].kbps)
        assertEquals(4128, OfflineLogic.RUNGS[2].kbps)
        assertEquals(1596, OfflineLogic.RUNGS[3].kbps)
        assertEquals("Medium", OfflineLogic.label("medium"))
    }

    @Test fun estimatesSizes() {
        // an hour of low: (1500 + 96) kbps plus 3% overhead
        assertEquals(Math.round(1596 * 1000.0 / 8 * 3600 * 1.03), OfflineLogic.estimateBytes("low", 3_600_000))
        assertTrue(OfflineLogic.estimateBytes("high", 3_600_000)!! > OfflineLogic.estimateBytes("medium", 3_600_000)!!)
        assertTrue(OfflineLogic.estimateBytes("medium", 3_600_000)!! > OfflineLogic.estimateBytes("low", 3_600_000)!!)
        assertEquals(5_000_000_000, OfflineLogic.estimateBytes("original", 3_600_000, 5_000_000_000))
        assertNull(OfflineLogic.estimateBytes("original", 3_600_000, null))
        assertNull(OfflineLogic.estimateBytes("low", null))
        assertNull(OfflineLogic.estimateBytes("bogus", 1000))
    }

    @Test fun formatsSizes() {
        assertEquals("0 B", OfflineLogic.size(0))
        assertEquals("999 B", OfflineLogic.size(999))
        assertEquals("1.5 MB", OfflineLogic.size(1_500_000))
        assertEquals("5.0 GB", OfflineLogic.size(5_000_000_000))
    }

    @Test fun wifiOnlyRule() {
        assertTrue(OfflineLogic.networkAllowed(wifiOnly = true, online = true, metered = false))
        assertFalse(OfflineLogic.networkAllowed(wifiOnly = true, online = true, metered = true))
        assertTrue(OfflineLogic.networkAllowed(wifiOnly = false, online = true, metered = true))
        assertFalse(OfflineLogic.networkAllowed(wifiOnly = false, online = false, metered = false))
        assertTrue(Settings().downloadWifiOnly)
    }

    @Test fun finishedRuleIsTheServers() {
        assertFalse(OfflineLogic.finished(10_000, 1_320_000))
        assertTrue(OfflineLogic.finished(1_220_000, 1_320_000))
        assertTrue(OfflineLogic.finished(7_000_000, 7_150_000))
        assertFalse(OfflineLogic.finished(5_000, null))
    }

    @Test fun urlsAndFileNames() {
        assertEquals("http://h:8790/api/v1/downloads/1/file?token=t", OfflineLogic.absolute("http://h:8790/", "/api/v1/downloads/1/file?token=t"))
        assertEquals("https://x/y", OfflineLogic.absolute("http://h:8790", "https://x/y"))
        assertEquals("mkv", OfflineLogic.extension("/stream/local/movies/Heat.mkv?token=a"))
        assertEquals("mp4", OfflineLogic.extension("/api/v1/downloads/12/file?token=a"))
        assertEquals("bytes=100-", OfflineLogic.resumeRange(100))
        assertNull(OfflineLogic.resumeRange(0))
    }

    @Test fun statusLines() {
        val base = OfflineItem(jobId = "1", titleId = "2", title = "T")
        assertEquals("Waiting for the server", OfflineLogic.status(base))
        assertEquals("Server is preparing 42%", OfflineLogic.status(base.copy(progress = 0.42)))
        assertEquals("Downloading 7%", OfflineLogic.status(base.copy(phase = Phase.DOWNLOADING, progress = 0.07)))
        assertEquals("Failed: the download cache is full", OfflineLogic.status(base.copy(phase = Phase.FAILED, error = "the download cache is full")))
        assertEquals("On this device", OfflineLogic.status(base.copy(phase = Phase.DONE, file = "1.mp4")))
    }

    @Test fun listsUnfinishedFirstThenByTitle() {
        val done = { t: String -> OfflineItem(jobId = t, titleId = t, title = t, phase = Phase.DONE, file = "$t.mp4", sizeBytes = 10) }
        val busy = OfflineItem(jobId = "z", titleId = "z", title = "Zed", phase = Phase.DOWNLOADING)
        val sorted = OfflineLogic.sorted(listOf(done("b"), done("a"), busy))
        assertEquals(listOf("Zed", "a", "b"), sorted.map { it.title })
        assertEquals(20, OfflineLogic.used(sorted))
    }
}

class DownloadModelsTest {
    @Test fun parsesTheJobList() {
        val jobs = TachyonJson.decodeFromString(kotlinx.serialization.builtins.ListSerializer(ServerDownload.serializer()), fixture("downloads.json"))
        assertEquals(3, jobs.size)
        val a = jobs[0]
        assertEquals("medium", a.quality)
        assertEquals("original", a.requestedQuality)
        assertEquals("ready", a.state)
        assertEquals(812_000_000L, a.sizeBytes)
        assertEquals("/api/v1/downloads/12/subtitles/2.vtt?token=tok", a.subtitles.single().url)
        assertEquals("#16202B", a.art?.bg)
        assertEquals("/stream/local/movies/Heat.mkv?token=tok", jobs[1].fileUrl)
        assertEquals(0.42, jobs[2].progress, 1e-9)
        assertNull(jobs[2].fileUrl)
    }
}

class OfflineStoreTest {
    @get:Rule val tmp = TemporaryFolder()
    private fun item(id: String = "1", title: String = "1") = OfflineItem(jobId = id, titleId = title, title = "Film $id", durationMs = 3_600_000)

    @Test fun survivesARestart() {
        val dir = tmp.newFolder("offline")
        val s = OfflineStore(dir)
        s.put(item("1", "10"))
        s.put(item("2", "20").copy(phase = Phase.DONE, file = "2.mp4", subtitleFiles = listOf(LocalSub("eng", "English", "2.2.vtt"))))
        s.recordProgress("20", 90_000, false, 1_700_000_000_000)
        val again = OfflineStore(dir)
        assertEquals(2, again.index.value.items.size)
        assertEquals(90_000, again.get("2")!!.positionMs)
        assertEquals("English", again.get("2")!!.subtitleFiles.single().title)
        assertEquals(1, again.index.value.pending.size)
        assertEquals("2023-11-14T22:13:20Z", again.index.value.pending.single().at)
    }

    @Test fun readsACorruptIndexAsEmpty() {
        val dir = tmp.newFolder("bad")
        File(dir, "index.json").writeText("{not json")
        assertTrue(OfflineStore(dir).index.value.items.isEmpty())
    }

    @Test fun removeDeletesTheFiles() {
        val dir = tmp.newFolder("rm")
        val s = OfflineStore(dir)
        s.put(item("5", "50").copy(phase = Phase.DONE, file = "5.mp4"))
        File(dir, "5.mp4").writeText("video")
        File(dir, "5.2.vtt").writeText("WEBVTT")
        File(dir, "55.mp4").writeText("other")
        assertNotNull(s.fileOf(s.get("5")!!))
        s.remove("5")
        assertNull(s.get("5"))
        assertFalse(File(dir, "5.mp4").exists())
        assertFalse(File(dir, "5.2.vtt").exists())
        assertTrue("another job's file is left alone", File(dir, "55.mp4").exists())
    }

    @Test fun onlyTheLatestProgressPerTitleIsQueued() {
        val s = OfflineStore(tmp.newFolder("p"))
        s.put(item("1", "10"))
        s.recordProgress("10", 1_000, false, 1_000_000)
        s.recordProgress("10", 2_000, false, 2_000_000)
        s.recordProgress("11", 3_000, true, 3_000_000)
        val p = s.index.value.pending
        assertEquals(2, p.size)
        assertEquals(2_000, p.first { it.titleId == "10" }.positionMs)
        // finishing resets the position
        val done = p.first { it.titleId == "11" }
        assertTrue(done.played)
        assertEquals(0, done.positionMs)
        assertEquals(2_000, s.get("1")!!.positionMs)
    }

    @Test fun findsTheDownloadOfATitle() {
        val s = OfflineStore(tmp.newFolder("f"))
        s.put(item("1", "10").copy(phase = Phase.FAILED))
        assertNull(s.forTitle("10"))
        s.put(item("2", "10"))
        assertEquals("2", s.forTitle("10")!!.jobId)
    }
}

class OfflineSyncTest {
    @get:Rule val tmp = TemporaryFolder()

    @Test fun sendsOldestFirstAndKeepsWhatFailed() = runBlocking {
        val s = OfflineStore(tmp.newFolder("sync"))
        s.recordProgress("a", 10, false, 3_000)
        s.recordProgress("b", 20, false, 1_000)
        s.recordProgress("c", 30, false, 2_000)
        val sent = mutableListOf<String>()
        val n = OfflineSync.flush(s) { p ->
            if (p.titleId == "c") throw IOException("offline")
            sent += p.titleId
        }
        assertEquals(1, n)
        assertEquals(listOf("b"), sent)
        assertEquals(setOf("a", "c"), s.index.value.pending.map { it.titleId }.toSet())
        // back online: the rest goes
        assertEquals(2, OfflineSync.flush(s) { sent += it.titleId })
        assertTrue(s.index.value.pending.isEmpty())
        assertEquals(listOf("b", "c", "a"), sent)
    }

    @Test fun dropsReportsTheServerRefuses() = runBlocking {
        val s = OfflineStore(tmp.newFolder("sync2"))
        s.recordProgress("gone", 10, false, 1_000)
        s.recordProgress("later", 10, false, 2_000)
        OfflineSync.flush(s) { p -> if (p.titleId == "gone") throw ApiException(404, "not_found", "no such title") else throw ApiException(503, "unavailable", "busy") }
        assertEquals(listOf("later"), s.index.value.pending.map { it.titleId })
    }
}

class DownloadApiTest {
    private lateinit var server: MockWebServer
    private lateinit var api: ApiClient
    private fun ok(body: String) = MockResponse().setBody(body).setHeader("Content-Type", "application/json")
    private val profile = Capabilities.build(setOf("video/hevc"), 1080, false)

    @Before fun setUp() {
        server = MockWebServer().also { it.start() }
        api = ApiClient(conn = { Conn(server.url("/").toString().trimEnd('/'), "tok", "p2") })
    }
    @After fun tearDown() { server.shutdown() }

    @Test fun listsJobs() = runBlocking {
        server.enqueue(ok(fixture("downloads.json")))
        assertEquals(3, api.downloads().size)
        val r = server.takeRequest()
        assertEquals("GET", r.method)
        assertEquals("/api/v1/downloads", r.path)
        assertEquals("p2", r.getHeader("X-Tachyon-Profile"))
    }

    @Test fun createsAJobWithTheDeviceProfile() = runBlocking {
        server.enqueue(ok(TachyonJson.encodeToString(ServerDownload.serializer(), ServerDownload("1", "812", title = "Severance", quality = "medium", state = "queued"))))
        val j = api.createDownload("812", "medium", profile, "99")
        assertEquals("queued", j.state)
        val r = server.takeRequest()
        assertEquals("POST", r.method)
        assertEquals("/api/v1/titles/812/downloads", r.path)
        val b = r.body.readUtf8()
        assertTrue(b.contains("\"quality\":\"medium\""))
        assertTrue(b.contains("\"profile\""))
        assertTrue(b.contains("\"hevc\""))
        assertTrue(b.contains("\"fileId\":\"99\""))
    }

    @Test fun deletesAJob() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(204))
        api.deleteDownload("12")
        val r = server.takeRequest()
        assertEquals("DELETE", r.method)
        assertEquals("/api/v1/downloads/12", r.path)
    }

    @Test fun reportsOfflineProgress() = runBlocking {
        server.enqueue(ok("""{"applied":true}"""))
        api.reportOfflineProgress("812", 90_000, false, "2026-12-01T10:00:00Z")
        val r = server.takeRequest()
        assertEquals("/api/v1/titles/812/progress-offline", r.path)
        assertEquals("""{"positionMs":90000,"played":false,"at":"2026-12-01T10:00:00Z"}""", r.body.readUtf8())
    }

    @Test fun surfacesServerErrors() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(503).setBody("""{"error":{"code":"unavailable","message":"transcoding is not set up"}}"""))
        val e = runCatching { api.createDownload("1", "low", profile) }.exceptionOrNull() as ApiException
        assertEquals(503, e.status)
        assertEquals("transcoding is not set up", e.message)
    }
}

class DownloaderTest {
    @get:Rule val tmp = TemporaryFolder()
    private lateinit var server: MockWebServer
    private lateinit var api: ApiClient
    private val content = ByteArray(1_000_000) { (it % 251).toByte() }

    @Before fun setUp() {
        server = MockWebServer().also { it.start() }
        api = ApiClient(conn = { Conn(server.url("/").toString().trimEnd('/'), "tok", "p2") })
    }
    @After fun tearDown() { server.shutdown() }

    @Test fun copiesAWholeFile() = runBlocking {
        server.enqueue(MockResponse().setBody(Buffer().write(content)))
        val f = File(tmp.root, "a.mp4.part")
        val seen = mutableListOf<Long>()
        val n = Downloader.copy({ api.openFile("/api/v1/downloads/1/file?token=tok", it) }, f) { d, _ -> seen += d }
        assertEquals(content.size.toLong(), n)
        assertArrayEquals(content, f.readBytes())
        assertEquals(content.size.toLong(), seen.last())
        assertNull(server.takeRequest().getHeader("Range"))
    }

    @Test fun resumesAPartialFileWithRange() = runBlocking {
        val f = File(tmp.root, "b.mp4.part")
        f.writeBytes(content.copyOfRange(0, 400_000))
        server.enqueue(MockResponse().setResponseCode(206).setHeader("Content-Range", "bytes 400000-999999/1000000").setBody(Buffer().write(content.copyOfRange(400_000, content.size))))
        val n = Downloader.copy({ api.openFile("/stream/x.mkv", it) }, f) { _, _ -> }
        assertEquals(1_000_000L, n)
        assertArrayEquals(content, f.readBytes())
        assertEquals("bytes=400000-", server.takeRequest().getHeader("Range"))
    }

    @Test fun startsOverWhenTheServerIgnoresRange() = runBlocking {
        val f = File(tmp.root, "c.mp4.part")
        f.writeBytes(ByteArray(1234) { 9 })
        server.enqueue(MockResponse().setBody(Buffer().write(content)))
        Downloader.copy({ api.openFile("/x", it) }, f) { _, _ -> }
        assertArrayEquals(content, f.readBytes())
    }

    @Test fun anAlreadyCompleteFileIsKept() = runBlocking {
        val f = File(tmp.root, "d.mp4.part")
        f.writeBytes(content)
        server.enqueue(MockResponse().setResponseCode(416))
        assertEquals(content.size.toLong(), Downloader.copy({ api.openFile("/x", it) }, f) { _, _ -> })
        assertArrayEquals(content, f.readBytes())
    }

    @Test fun errorsAreApiExceptions() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(404))
        val e = runCatching { Downloader.copy({ api.openFile("/x", it) }, File(tmp.root, "e.part")) { _, _ -> } }.exceptionOrNull()
        assertTrue(e is ApiException && e.status == 404)
    }
}

class OfflineSpaceTest {
    @Test fun needsRoomPlusReserve() {
        assertTrue(OfflineLogic.hasRoom(free = 5_000_000_000, needed = 1_000_000_000))
        assertFalse(OfflineLogic.hasRoom(free = 1_100_000_000, needed = 1_000_000_000))
        assertFalse(OfflineLogic.hasRoom(free = 500_000_000, needed = 1_000_000_000))
        assertTrue(OfflineLogic.hasRoom(free = 0, needed = 0))
    }

    @Test fun messageSaysWhatToDo() {
        val m = OfflineLogic.noRoomMessage(200_000_000, 2_000_000_000)
        assertTrue(m.contains("2.0 GB") && m.contains("200.0 MB") && m.contains("Remove a download"))
    }
}
