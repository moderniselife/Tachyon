package dev.tachyon.android

import dev.tachyon.android.data.EpubBook
import dev.tachyon.android.data.EpubPosition
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class EpubTest {
    private fun epub(files: Map<String, String>): File {
        val f = File.createTempFile("book", ".epub")
        ZipOutputStream(f.outputStream()).use { z ->
            files.forEach { (n, c) -> z.putNextEntry(ZipEntry(n)); z.write(c.toByteArray()); z.closeEntry() }
        }
        f.deleteOnExit()
        return f
    }

    private val container = """<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"""

    @Test fun readsSpineAndNavContents() {
        val opf = """<package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>A Tale</dc:title></metadata>
            <manifest><item id="n" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
            <item id="c1" href="text/one.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="text/two.xhtml" media-type="application/xhtml+xml"/></manifest>
            <spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"""
        val nav = """<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol>
            <li><a href="text/one.xhtml">One&nbsp;</a><ol><li><a href="text/one.xhtml#s2">Section</a></li></ol></li><li><a href="text/two.xhtml">Two</a></li></ol></nav></body></html>"""
        val b = EpubBook.open(epub(mapOf("META-INF/container.xml" to container, "OEBPS/content.opf" to opf, "OEBPS/nav.xhtml" to nav, "OEBPS/text/one.xhtml" to "<p>1</p>", "OEBPS/text/two.xhtml" to "<p>2</p>")))
        assertEquals("A Tale", b.title)
        assertEquals(listOf("OEBPS/text/one.xhtml", "OEBPS/text/two.xhtml"), b.spine)
        assertEquals(listOf("One", "Section", "Two"), b.toc.map { it.label })
        assertEquals(listOf(0, 1, 0), b.toc.map { it.depth })
        assertEquals("s2", b.toc[1].fragment)
        assertNull(b.toc[0].fragment)
        assertEquals("<p>2</p>", String(b.read("OEBPS/text/two.xhtml")!!))
        b.close()
    }

    @Test fun fallsBackToNcxThenToParts() {
        val opf = """<package xmlns="http://www.idpf.org/2007/opf"><manifest><item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
            <item id="a" href="a.html" media-type="application/xhtml+xml"/></manifest><spine toc="ncx"><itemref idref="a"/></spine></package>"""
        val ncx = """<ncx><navMap><navPoint><navLabel><text>Start</text></navLabel><content src="a.html"/></navPoint></navMap></ncx>"""
        val b = EpubBook.open(epub(mapOf("META-INF/container.xml" to container, "OEBPS/content.opf" to opf, "OEBPS/toc.ncx" to ncx, "OEBPS/a.html" to "x")))
        assertEquals(listOf("Start"), b.toc.map { it.label })
        b.close()
        val b2 = EpubBook.open(epub(mapOf("META-INF/container.xml" to container, "OEBPS/content.opf" to opf.replace("toc.ncx", "none.ncx"), "OEBPS/a.html" to "x")))
        assertEquals(listOf("Part 1"), b2.toc.map { it.label })
        b2.close()
    }

    @Test fun resolvesPaths() {
        assertEquals("OEBPS/img/a b.png", EpubBook.resolvePath("OEBPS/text", "../img/a%20b.png"))
        assertEquals("x.html", EpubBook.resolvePath("", "./x.html#frag"))
    }

    @Test fun positionsRoundTripAndAcceptTheWebReadersOwn() {
        assertEquals(EpubPosition.At(3, 0.25), EpubPosition.decode(EpubPosition.encode(3, 0.25), 0.0, 10))
        assertEquals(EpubPosition.At(6, 0.0), EpubPosition.decode("epubcfi(/6/14[ch7]!/4/2/1:0)", 0.7, 10))
        val p = EpubPosition.decode("something else", 0.55, 10)
        assertEquals(5, p.chapter)
        assertEquals(0.5, p.fraction, 0.001)
        assertEquals(EpubPosition.At(0, 0.0), EpubPosition.decode(null, 0.0, 10))
        assertEquals(0.35, EpubPosition.percent(3, 0.5, 10), 0.0001)
    }
}
