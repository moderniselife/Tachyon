package dev.tachyon.android

import dev.tachyon.android.local.*
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class LocalMediaTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun parse(path: String): ParsedName {
        val parts = path.split('/')
        return LocalNames.parse(parts.dropLast(1), parts.last())
    }

    @Test fun releaseNamedEpisode() {
        val p = parse("Shows/Severance.S02E05.Trojans.Horse.1080p.WEB-DL.x265-GRP.mkv")
        assertEquals(Kind.EPISODE, p.kind); assertEquals("Severance", p.show)
        assertEquals(2, p.season); assertEquals(5, p.episode); assertEquals("Trojans Horse", p.title)
    }

    @Test fun nxmAndFolderShow() {
        val p = parse("Breaking Bad/Breaking Bad - 3x07 - One Minute.mp4")
        assertEquals("Breaking Bad", p.show); assertEquals(3, p.season); assertEquals(7, p.episode); assertEquals("One Minute", p.title)
        val q = parse("The Wire/S01E01.mkv")
        assertEquals("The Wire", q.show); assertEquals("Episode 1", q.title)
    }

    @Test fun seasonFolderWithNumberedFiles() {
        val p = parse("Dark/Season 2/05 - Dark Matter.mkv")
        assertEquals(Kind.EPISODE, p.kind); assertEquals("Dark", p.show)
        assertEquals(2, p.season); assertEquals(5, p.episode); assertEquals("Dark Matter", p.title)
        assertEquals(0, parse("Dark/Specials/E03.mkv").season)
    }

    @Test fun moviesNeedAYear() {
        val a = parse("Blade.Runner.2049.2017.2160p.BluRay.x265.mkv")
        assertEquals(Kind.MOVIE, a.kind); assertEquals("Blade Runner 2049", a.title); assertEquals(2017, a.year)
        val b = parse("Arrival (2016)/movie.mkv")
        assertEquals("Arrival", b.title); assertEquals(2016, b.year)
        val c = parse("Heat (1995).mp4")
        assertEquals("Heat", c.title); assertEquals(1995, c.year)
        val d = parse("Holiday/IMG_0042.mov")
        assertEquals(Kind.VIDEO, d.kind)
    }

    @Test fun musicFromFolders() {
        val p = parse("Daft Punk/Discovery (2001)/03 - Digital Love.flac")
        assertEquals(Kind.TRACK, p.kind); assertEquals("Daft Punk", p.artist); assertEquals("Discovery", p.album)
        assertEquals(2001, p.year); assertEquals(3, p.track); assertEquals("Digital Love", p.title)
        val d = parse("Pink Floyd/The Wall/Disc 2/1-04 - Comfortably Numb.mp3")
        assertEquals("The Wall", d.album); assertEquals("Pink Floyd", d.artist); assertEquals(1, d.disc); assertEquals(4, d.track)
        val e = parse("Single/Some Artist - Some Song.mp3")
        assertEquals("Some Song", e.title)
    }

    private fun tree(): File {
        val root = tmp.newFolder("usb")
        fun f(p: String, text: String = "x") = File(root, p).apply { parentFile.mkdirs(); writeText(text) }
        f("Shows/Dark/poster.jpg")
        f("Shows/Dark/Season 1/Dark.S01E02.mkv")
        f("Shows/Dark/Season 1/Dark.S01E01.mkv")
        f("Shows/Dark/Season 2/05 - Dark Matter.mkv")
        f("Movies/Arrival (2016)/Arrival (2016).mkv")
        f("Movies/Arrival (2016)/folder.jpg")
        f("Music/Daft Punk/Discovery (2001)/02 - Aerodynamic.flac")
        f("Music/Daft Punk/Discovery (2001)/01 - One More Time.flac")
        f("Music/Daft Punk/Discovery (2001)/cover.png")
        f("Music/readme.txt"); f(".Trash/old.mkv")
        return root
    }

    @Test fun scanFindsAndGroups() {
        val items = LocalScanner.scan(JavaFileSource(tree()), "r")
        assertEquals(6, items.size)
        val shows = LocalLibrary.shows(items)
        assertEquals(1, shows.size)
        assertEquals("Dark", shows[0].name)
        assertEquals(listOf(1, 2), shows[0].seasons.keys.toList())
        assertEquals(listOf(1, 2), shows[0].seasons[1]!!.map { it.episode })
        assertNotNull("season folder uses the show's poster", shows[0].art)
        assertEquals(listOf("Arrival"), LocalLibrary.movies(items).map { it.title })
        assertNotNull(LocalLibrary.movies(items)[0].art)
        val albums = LocalLibrary.albums(items)
        assertEquals(1, albums.size)
        assertEquals(listOf("One More Time", "Aerodynamic"), albums[0].tracks.map { it.title })
        assertNotNull(albums[0].art)
    }

    @Test fun rescanKeepsUnchangedItemsAndDropsRemovedOnes() {
        val root = tree()
        val first = LocalScanner.scan(JavaFileSource(root), "r")
        File(root, "Movies/Arrival (2016)/Arrival (2016).mkv").delete()
        val second = LocalScanner.scan(JavaFileSource(root), "r", previous = first)
        assertEquals(5, second.size)
        assertEquals(first.first { it.title == "Dark Matter" }.id, second.first { it.title == "Dark Matter" }.id)
    }

    @Test fun unreadableRootIsReportedAndKeepsTheCatalog() {
        val items = LocalScanner.scan(JavaFileSource(tree()), "r")
        val cat = LocalCatalog().withRoot(LocalRoot("r", "a", "USB"), items)
        assertThrows(java.io.IOException::class.java) { LocalScanner.scan(JavaFileSource(File(tmp.root, "gone")), "r") }
        val absent = cat.markAbsent("r")
        assertEquals(items.size, absent.items.size)
        assertTrue(absent.items.none { it.present })
        assertTrue(cat.withoutRoot("r").items.isEmpty())
    }

    @Test fun catalogSurvivesTheDisk() {
        val store = LocalCatalogStore(File(tmp.root, "c/catalog.json"))
        assertTrue(store.load().items.isEmpty())
        val cat = LocalCatalog().withRoot(LocalRoot("r", "a", "USB"), LocalScanner.scan(JavaFileSource(tree()), "r"))
        store.save(cat)
        assertEquals(cat, store.load())
    }

    @Test fun watchedAndResume() {
        var t = 1000L
        val f = File(tmp.root, "state.json")
        val items = LocalScanner.scan(JavaFileSource(tree()), "r")
        val ep = items.first { it.title == "Dark Matter" }
        val mv = items.first { it.title == "Arrival" }
        val s = LocalStateStore(f) { t }
        s.record(ep.id, 5_000, 100_000)
        assertEquals("under 10s is not worth resuming", 0, s.resumeAt(ep.id))
        t = 2000; s.record(ep.id, 40_000, 100_000)
        t = 3000; s.record(mv.id, 20_000, 100_000)
        assertEquals(40_000, s.resumeAt(ep.id))
        assertEquals(listOf(mv.id, ep.id), s.continueWatching(items).map { it.id })
        s.record(ep.id, 95_000, 100_000)
        assertTrue(s.get(ep.id)!!.watched); assertEquals(0, s.resumeAt(ep.id))
        assertEquals(listOf(mv.id), s.continueWatching(items).map { it.id })
        // a new store reads the same file: it survives a restart, and a rescan keeps the ids
        val again = LocalStateStore(f) { t }
        assertTrue(again.get(ep.id)!!.watched)
        again.setWatched(ep.id, false)
        assertFalse(again.get(ep.id)!!.watched)
    }
}
