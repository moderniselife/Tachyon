package dev.tachyon.android

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import dev.tachyon.android.data.Rich
import dev.tachyon.android.data.RichBlock
import dev.tachyon.android.data.RichSpan
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RichTextTest {
    @Test fun aMalformedRichFieldCostsOnlyTheFormatting() {
        val json = dev.tachyon.android.data.TachyonJson
        val card = { rich: String ->
            json.decodeFromString(dev.tachyon.android.data.TitleCard.serializer(),
                """{"id":"1","kind":"episode","title":"Pilot","art":{},"meta":"S01 E01","overview":"Plain.","overviewRich":$rich}""")
        }
        assertEquals("x", card("""[{"type":"paragraph","spans":[{"text":"x","bold":true}]}]""").overviewRich?.first()?.spans?.first()?.text)
        for (bad in listOf("\"nope\"", "42", "{}", "null", "[1,2]")) {
            val c = card(bad)
            assertNull(bad, c.overviewRich)
            assertEquals("Plain.", c.overview)
        }
    }

    @Test fun onlyHttpAndHttpsOpen() {
        for (ok in listOf("http://example.com", "https://example.com/a?b=c#d", "HTTPS://EXAMPLE.COM")) assertEquals(ok, Rich.safeLink(ok))
        for (bad in listOf("", "javascript:alert(1)", "java\tscript:x", "data:text/html,x", "file:///etc/passwd", "/relative", "//evil.example", "mailto:a@b.c", "https://", "https://u:p@example.com", "https://a b", "https://x.example/\"y")) {
            assertNull(bad, Rich.safeLink(bad))
        }
        assertNull(Rich.safeLink(null))
        assertNull(Rich.safeLink("https://example.com/" + "a".repeat(3000)))
    }

    @Test fun spansBecomeStyledTextWithSafeLinksOnly() {
        val spans = listOf(
            RichSpan("Plain "), RichSpan("bold", bold = true), RichSpan(" "), RichSpan("slant", italic = true), RichSpan(" "),
            RichSpan("site", href = "https://example.com/x"), RichSpan(" bad", href = "javascript:alert(1)"),
        )
        val opened = mutableListOf<String>()
        val a = Rich.annotated(spans, Color.Red) { opened += it }
        assertEquals("Plain bold slant site bad", a.text)
        assertTrue(a.spanStyles.any { it.item.fontWeight == FontWeight.Bold && a.text.substring(it.start, it.end) == "bold" })
        assertTrue(a.spanStyles.any { it.item.fontStyle == FontStyle.Italic && a.text.substring(it.start, it.end) == "slant" })
        val links = a.getLinkAnnotations(0, a.length)
        assertEquals(1, links.size)
        assertEquals("site", a.text.substring(links[0].start, links[0].end))
    }

    @Test fun linksAreCollectedOnceInOrder() {
        val blocks = listOf(
            RichBlock("paragraph", spans = listOf(RichSpan("one", href = "https://a.example"), RichSpan("x", href = "javascript:1"))),
            RichBlock("list", items = listOf(listOf(RichSpan("two", href = "https://b.example")), listOf(RichSpan("again", href = "https://a.example")))),
        )
        assertEquals(listOf("https://a.example" to "one", "https://b.example" to "two"), Rich.links(blocks))
        assertEquals("b.example", Rich.host("https://www.b.example/x?y"))
    }

    @Test fun decodesTheServersBlocksAndIgnoresUnknownTypes() {
        val json = Json { ignoreUnknownKeys = true; explicitNulls = false }
        val blocks = json.decodeFromString<List<RichBlock>>(
            """[{"type":"heading","level":2,"spans":[{"text":"Hi"}]},
                {"type":"list","ordered":true,"start":3,"items":[[{"text":"a","bold":true}]]},
                {"type":"hologram","spans":[{"text":"?"}],"future":1}]""",
        )
        assertEquals(3, blocks.size)
        assertEquals(2, blocks[0].level)
        assertEquals(3, blocks[1].start)
        assertTrue(blocks[1].items[0][0].bold)
        assertNotNull(blocks[2])
    }
}
