package dev.tachyon.android

import dev.tachyon.android.data.*
import kotlinx.serialization.builtins.ListSerializer
import org.junit.Assert.*
import org.junit.Test

private fun fx(name: String) = object {}.javaClass.getResource("/fixtures/$name")!!.readText()

/** Every fixture is shaped exactly like the matching section of docs/api.md. */
class ModelsV2Test {
    private val json = TachyonJson

    @Test fun profilesWithPinAndRating() {
        val r = json.decodeFromString(LoginResponse.serializer(), fx("profile_login.json"))
        assertEquals("tok.p2", r.token)
        assertTrue(r.profiles[0].hasPin); assertNull(r.profiles[0].maxRating)
        assertFalse(r.profiles[1].hasPin); assertEquals("PG", r.profiles[1].maxRating)
        // older servers omit both fields
        val old = json.decodeFromString(LoginResponse.serializer(), fx("login.json"))
        assertFalse(old.profiles[0].hasPin)
    }

    @Test fun collectionsPlaylistsAndQueues() {
        val c = json.decodeFromString(ListSerializer(CollectionSummary.serializer()), fx("collections.json")).single()
        assertEquals("tmdb", c.kind); assertTrue(c.pinned); assertEquals(2, c.art.size)
        val p = json.decodeFromString(PlaylistDetail.serializer(), fx("playlist.json"))
        assertEquals(listOf("i1", "i2"), p.items.map { it.itemId })
        assertTrue(p.items[1].title.isEpisode)
        val q = json.decodeFromString(PlayQueue.serializer(), fx("queue.json"))
        assertEquals(1, q.index); assertTrue(q.shuffle); assertEquals(2, q.items.size)
        assertEquals("e2", json.decodeFromString(QueueStep.serializer(), fx("queue_step.json")).item?.id)
        assertNull(json.decodeFromString(QueueStep.serializer(), fx("queue_end.json")).item)
        val m = json.decodeFromString(Marks.serializer(), fx("marks.json"))
        assertEquals(listOf("m1"), m.watchlist); assertEquals(8, m.ratings["m1"])
    }

    @Test fun titleDetailMarks() {
        val d = json.decodeFromString(TitleDetail.serializer(), """{"id":"m1","kind":"movie","title":"Heat","inWatchlist":true,"favorite":true,"userRating":9,"rating":8.3}""")
        assertTrue(d.inWatchlist); assertTrue(d.favorite); assertEquals(9, d.userRating); assertEquals(8.3, d.rating!!, 0.001)
    }

    @Test fun liveTv() {
        val st = json.decodeFromString(LiveStatus.serializer(), fx("livetv_status.json"))
        assertTrue(st.enabled && st.canRecord); assertEquals(24, st.tuners.single().channels)
        val chs = json.decodeFromString(ChannelList.serializer(), fx("livetv_channels.json")).items
        assertEquals("10", chs[0].number); assertEquals("Sunrise", chs[0].next?.title); assertNull(chs[1].now)
        val g = json.decodeFromString(Guide.serializer(), fx("livetv_guide.json"))
        assertEquals(3, g.channels.single().programmes.size)
        val r = json.decodeFromString(RecordingList.serializer(), fx("livetv_recordings.json")).items.single()
        assertEquals("recorded", r.state); assertEquals("e9", r.titleId); assertEquals(123456L, r.sizeBytes)
        val rule = json.decodeFromString(RuleList.serializer(), fx("livetv_rules.json")).items.single()
        assertEquals("series", rule.kind); assertEquals(5, rule.keepLast)
        val s = json.decodeFromString(LivePlaySession.serializer(), fx("livetv_play.json"))
        assertTrue(s.live); assertEquals("remux", s.method); assertEquals("/api/v1/livetv/hls/ls1/index.m3u8", s.hlsUrl); assertNull(s.durationMs)
    }

    @Test fun music() {
        val a = json.decodeFromString(AlbumDetail.serializer(), fx("music_album.json"))
        assertEquals(2, a.tracks.size); assertEquals("flac", a.tracks[0].codec); assertEquals(44100, a.tracks[0].sampleRate)
        val q = json.decodeFromString(MusicQueue.serializer(), fx("music_queue.json"))
        assertTrue(q.items[0].continuesToNext); assertFalse(q.items[1].continuesToNext)
        assertEquals(576, q.items[0].gapless?.encoderDelay); assertEquals(-6.5, q.items[0].replayGain?.trackGain!!, 0.001)
        val artists = json.decodeFromString(Page.serializer(ArtistCard.serializer()), fx("music_artists.json"))
        assertEquals("Band", artists.items.single().name); assertNull(artists.nextCursor)
    }

    @Test fun musicQueueRequestBody() {
        val body = json.encodeToString(MusicQueueRequest.serializer(), MusicQueueRequest(albumId = "al1", shuffle = true, profile = MusicProfile(listOf("mp3", "flac"))))
        assertTrue(body.contains("\"albumId\":\"al1\"")); assertTrue(body.contains("\"audioCodecs\":[\"mp3\",\"flac\"]"))
        assertFalse(body.contains("artistId")) // unset fields are not sent
    }

    @Test fun photos() {
        val p = json.decodeFromString(Page.serializer(PhotoCard.serializer()), fx("photos.json"))
        assertEquals(3, p.items.size); assertEquals("n", p.nextCursor)
        assertFalse(p.items[2].takenExif); assertNull(p.items[2].width)
    }

    @Test fun books() {
        val b = json.decodeFromString(BookDetail.serializer(), fx("book_audio.json"))
        assertEquals("audiobook", b.kind); assertEquals(2, b.chapters.size); assertNull(b.chapters[1].endMs)
        assertEquals(2, b.parts.size); assertEquals("900000", b.resume?.position)
        val list = json.decodeFromString(Page.serializer(BookCard.serializer()), fx("books.json"))
        assertEquals(0.25, list.items.single().progress!!, 0.001)
    }

    @Test fun deviceProfileSendsHdrAsBoolean() {
        val txt = json.encodeToString(PlayRequest.serializer(), PlayRequest(Capabilities.build(setOf("video/avc"), 1080, true), audioIndex = 2, startMs = 5000))
        assertTrue(txt.contains("\"hdr\":true")); assertTrue(txt.contains("\"audioIndex\":2")); assertTrue(txt.contains("\"startMs\":5000"))
        assertFalse(txt.contains("subtitleIndex"))
    }
}
