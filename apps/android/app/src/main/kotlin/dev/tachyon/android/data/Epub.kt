package dev.tachyon.android.data

import org.w3c.dom.Element
import org.w3c.dom.Node
import java.io.File
import java.net.URLDecoder
import java.util.zip.ZipFile
import javax.xml.parsers.DocumentBuilderFactory

/** One line of an e-book's contents list: [path] is the chapter file inside the book, [fragment] an anchor in it. */
data class EpubTocItem(val label: String, val path: String, val fragment: String? = null, val depth: Int = 0)

/**
 * An EPUB opened for the built-in reader: the chapters in reading order (the spine), the contents
 * list and the files inside it. Nothing is unpacked; [read] pulls one file out of the archive.
 */
class EpubBook private constructor(
    private val zip: ZipFile,
    val title: String?,
    /** Chapter files in reading order, as paths inside the archive. */
    val spine: List<String>,
    val toc: List<EpubTocItem>,
) : AutoCloseable {
    fun read(path: String): ByteArray? {
        val e = zip.getEntry(path) ?: zip.getEntry(URLDecoder.decode(path, "UTF-8")) ?: return null
        return zip.getInputStream(e).use { it.readBytes() }
    }

    /** Index of the spine item for a path (chapter file), or -1. */
    fun indexOf(path: String): Int = spine.indexOf(path)

    override fun close() = zip.close()

    companion object {
        fun open(file: File): EpubBook {
            val zip = ZipFile(file)
            try {
                fun text(p: String): ByteArray? = zip.getEntry(p)?.let { e -> zip.getInputStream(e).use { it.readBytes() } }
                val container = text("META-INF/container.xml") ?: error("not an EPUB")
                val opfPath = parse(container).getElementsByTagName("rootfile").item(0)?.let { (it as Element).getAttribute("full-path") }
                    ?.takeIf { it.isNotBlank() } ?: error("no package file")
                val opfBytes = text(opfPath) ?: error("no package file")
                val opf = parse(opfBytes)
                val dir = opfPath.substringBeforeLast('/', "")
                fun resolve(href: String) = resolvePath(dir, href)

                data class Item(val href: String, val type: String, val props: String)
                val manifest = HashMap<String, Item>()
                val items = opf.getElementsByTagName("item")
                for (i in 0 until items.length) {
                    val e = items.item(i) as Element
                    manifest[e.getAttribute("id")] = Item(e.getAttribute("href"), e.getAttribute("media-type"), e.getAttribute("properties"))
                }
                val spine = ArrayList<String>()
                val refs = opf.getElementsByTagName("itemref")
                for (i in 0 until refs.length) {
                    val e = refs.item(i) as Element
                    if (e.getAttribute("linear") == "no") continue
                    manifest[e.getAttribute("idref")]?.let { spine += resolve(it.href) }
                }
                if (spine.isEmpty()) error("no chapters")
                val title = opf.getElementsByTagName("dc:title").item(0)?.textContent?.trim()?.takeIf { it.isNotEmpty() }
                    ?: opf.getElementsByTagNameNS("*", "title").item(0)?.textContent?.trim()?.takeIf { it.isNotEmpty() }

                var toc: List<EpubTocItem> = emptyList()
                val navItem = manifest.values.firstOrNull { " nav " in " ${it.props} " }
                if (navItem != null) {
                    val navPath = resolve(navItem.href)
                    toc = runCatching { text(navPath)?.let { parseNav(it, navPath.substringBeforeLast('/', "")) } }.getOrNull().orEmpty()
                }
                if (toc.isEmpty()) {
                    val ncx = manifest.values.firstOrNull { it.type == "application/x-dtbncx+xml" }
                    if (ncx != null) {
                        val ncxPath = resolve(ncx.href)
                        toc = runCatching { text(ncxPath)?.let { parseNcx(it, ncxPath.substringBeforeLast('/', "")) } }.getOrNull().orEmpty()
                    }
                }
                if (toc.isEmpty()) toc = spine.mapIndexed { i, p -> EpubTocItem("Part ${i + 1}", p) }
                return EpubBook(zip, title, spine, toc)
            } catch (e: Exception) {
                zip.close()
                throw e
            }
        }

        private val namedEntity = Regex("&(?!(?:amp|lt|gt|quot|apos);)[A-Za-z][A-Za-z0-9]*;")

        /** Navigation files are XHTML that may use HTML entities (`&nbsp;`) their DTD would define. */
        private fun parseLoose(bytes: ByteArray) = parse(namedEntity.replace(String(bytes, Charsets.UTF_8), " ").toByteArray())

        private fun parse(bytes: ByteArray) = DocumentBuilderFactory.newInstance().apply {
            isNamespaceAware = false
            runCatching { setFeature("http://apache.org/xml/features/nonvalidating/load-external-dtd", false) }
            runCatching { setFeature("http://xml.org/sax/features/external-general-entities", false) }
        }.newDocumentBuilder().apply {
            // chapters and navigation files name entities like &nbsp; from DTDs we never fetch
            setEntityResolver { _, _ -> org.xml.sax.InputSource(java.io.StringReader("")) }
        }.parse(bytes.inputStream())

        /** `dir` + `href` with ../ and ./ folded and any #fragment or %20 handled by the caller. */
        fun resolvePath(dir: String, href: String): String {
            val clean = href.substringBefore('#').substringBefore('?')
            val parts = ArrayList<String>()
            (if (dir.isEmpty() || clean.startsWith("/")) clean.trimStart('/') else "$dir/$clean").split('/').forEach {
                when (it) {
                    "", "." -> {}
                    ".." -> if (parts.isNotEmpty()) parts.removeAt(parts.size - 1)
                    else -> parts += runCatching { URLDecoder.decode(it.replace("+", "%2B"), "UTF-8") }.getOrDefault(it)
                }
            }
            return parts.joinToString("/")
        }

        private fun link(dir: String, href: String, label: String, depth: Int): EpubTocItem? {
            if (href.isBlank() || label.isBlank()) return null
            val frag = href.substringAfter('#', "").takeIf { it.isNotEmpty() }
            return EpubTocItem(label.replace(Regex("\\s+"), " ").trim(), resolvePath(dir, href), frag, depth)
        }

        private fun parseNav(bytes: ByteArray, dir: String): List<EpubTocItem> {
            val doc = parseLoose(bytes)
            val navs = doc.getElementsByTagName("nav")
            var root: Element? = null
            for (i in 0 until navs.length) {
                val n = navs.item(i) as Element
                if (n.getAttribute("epub:type") == "toc" || n.getAttribute("type") == "toc") root = n
            }
            root = root ?: (navs.item(0) as? Element) ?: return emptyList()
            val out = ArrayList<EpubTocItem>()
            fun walk(n: Node, depth: Int) {
                var c = n.firstChild
                while (c != null) {
                    if (c is Element) when (c.tagName) {
                        "a" -> link(dir, c.getAttribute("href"), c.textContent, depth)?.let { out += it }
                        "ol", "ul" -> walk(c, depth + 1)
                        else -> walk(c, depth)
                    }
                    c = c.nextSibling
                }
            }
            walk(root, -1)
            return out.map { it.copy(depth = it.depth.coerceAtLeast(0)) }
        }

        private fun parseNcx(bytes: ByteArray, dir: String): List<EpubTocItem> {
            val doc = parseLoose(bytes)
            val out = ArrayList<EpubTocItem>()
            fun walk(n: Node, depth: Int) {
                var c = n.firstChild
                while (c != null) {
                    if (c is Element && c.tagName == "navPoint") {
                        val label = (c.getElementsByTagName("text").item(0)?.textContent ?: "")
                        val src = (c.getElementsByTagName("content").item(0) as? Element)?.getAttribute("src") ?: ""
                        link(dir, src, label, depth)?.let { out += it }
                        walk(c, depth + 1)
                    } else if (c is Element) walk(c, depth)
                    c = c.nextSibling
                }
            }
            walk(doc.documentElement, 0)
            return out
        }
    }
}

/**
 * Where a reader is in a book, as the server stores it (`position`, plus `percent` 0..1). The
 * built-in readers write `tachyon:<chapter>:<how far through it, 0..1>`; positions the web reader
 * wrote (`epubcfi(/6/14!...)`) still open at their chapter, and anything else falls back on percent.
 */
object EpubPosition {
    data class At(val chapter: Int, val fraction: Double)

    fun encode(chapter: Int, fraction: Double) = "tachyon:$chapter:${"%.4f".format(java.util.Locale.ROOT, fraction.coerceIn(0.0, 1.0))}"

    fun percent(chapter: Int, fraction: Double, chapters: Int) =
        if (chapters <= 0) 0.0 else ((chapter + fraction.coerceIn(0.0, 1.0)) / chapters).coerceIn(0.0, 1.0)

    fun decode(position: String?, percent: Double, chapters: Int): At {
        val p = position.orEmpty()
        if (p.startsWith("tachyon:")) {
            val parts = p.split(':')
            val c = parts.getOrNull(1)?.toIntOrNull()
            val f = parts.getOrNull(2)?.toDoubleOrNull()
            if (c != null && f != null) return At(c.coerceIn(0, (chapters - 1).coerceAtLeast(0)), f.coerceIn(0.0, 1.0))
        }
        Regex("""epubcfi\(/6/(\d+)""").find(p)?.groupValues?.get(1)?.toIntOrNull()?.let {
            return At((it / 2 - 1).coerceIn(0, (chapters - 1).coerceAtLeast(0)), 0.0)
        }
        if (chapters > 0 && percent > 0) {
            val x = (percent.coerceIn(0.0, 1.0) * chapters)
            val c = x.toInt().coerceAtMost(chapters - 1)
            return At(c, (x - c).coerceIn(0.0, 1.0))
        }
        return At(0, 0.0)
    }
}
