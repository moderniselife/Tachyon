package dev.tachyon.android.data

import kotlinx.serialization.builtins.nullable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import kotlinx.serialization.Serializable

/**
 * A description's structure from the server (docs/api.md, "Rich text"): never HTML. One flat class
 * so a block type from a newer server is ignored instead of failing the whole response.
 * [type] is paragraph, heading, quote or list.
 */
@Serializable
data class RichBlock(
    val type: String = "paragraph",
    val level: Int = 0,
    val ordered: Boolean = false,
    val start: Int = 1,
    val spans: List<RichSpan> = emptyList(),
    val items: List<List<RichSpan>> = emptyList(),
)

/** A run of text with one style; "\n" is a line break. [href] is an http(s) address. */
@Serializable
data class RichSpan(
    val text: String = "",
    val bold: Boolean = false,
    val italic: Boolean = false,
    val href: String? = null,
)

object Rich {
    /** The address if it is safe to open from a description: http or https with a host, nothing else. */
    fun safeLink(url: String?): String? {
        if (url == null || url.isEmpty() || url.length > 2048) return null
        if (url.any { it.isWhitespace() || it.code < 0x20 || it.code == 0x7f || it in "<>\"\\`" }) return null
        val rest = when {
            url.startsWith("https://", ignoreCase = true) -> url.substring(8)
            url.startsWith("http://", ignoreCase = true) -> url.substring(7)
            else -> return null
        }
        val host = rest.takeWhile { it != '/' && it != '?' && it != '#' }
        if (host.isEmpty() || '@' in host || !(host[0].isLetterOrDigit() || host[0] == '[')) return null
        return url
    }

    /** The spans of one paragraph, list item or quote as styled text, with safe links. */
    fun annotated(spans: List<RichSpan>, linkColor: Color, onLink: (String) -> Unit): AnnotatedString = buildAnnotatedString {
        for (s in spans) {
            if (s.text.isEmpty()) continue
            val style = SpanStyle(
                fontWeight = if (s.bold) FontWeight.Bold else null,
                fontStyle = if (s.italic) FontStyle.Italic else null,
            )
            val href = safeLink(s.href)
            if (href != null) {
                val linkStyle = TextLinkStyles(style = style.merge(SpanStyle(color = linkColor, textDecoration = TextDecoration.Underline)))
                withLink(LinkAnnotation.Clickable(tag = href, styles = linkStyle) { onLink(href) }) { append(s.text) }
            } else {
                withStyle(style) { append(s.text) }
            }
        }
    }

    /** Every distinct safe link in the blocks, in order, with what to call it. */
    fun links(blocks: List<RichBlock>?, max: Int = 6): List<Pair<String, String>> {
        val out = LinkedHashMap<String, String>()
        fun add(spans: List<RichSpan>) {
            for (s in spans) {
                val h = safeLink(s.href) ?: continue
                if (out.size < max && h !in out) out[h] = s.text.trim().ifEmpty { h }
            }
        }
        for (b in blocks.orEmpty()) {
            add(b.spans)
            b.items.forEach { add(it) }
        }
        return out.map { it.key to it.value }
    }

    /** The host of an address, for a button label. */
    fun host(url: String): String = url.substringAfter("://").substringBefore('/').substringBefore('?').substringBefore('#').removePrefix("www.")
}

/**
 * Reads a rich-text field and drops it when it isn't a list of blocks, so a malformed one costs
 * only the formatting (the plain text still shows), never the card or page it's in.
 */
object LenientRichBlocks : kotlinx.serialization.KSerializer<List<RichBlock>?> {
    private val list = kotlinx.serialization.builtins.ListSerializer(RichBlock.serializer())
    private val inner = list.nullable
    override val descriptor = inner.descriptor
    override fun deserialize(decoder: kotlinx.serialization.encoding.Decoder): List<RichBlock>? {
        val json = decoder as? kotlinx.serialization.json.JsonDecoder ?: return inner.deserialize(decoder)
        val element = json.decodeJsonElement()
        return runCatching { json.json.decodeFromJsonElement(list, element) }.getOrNull()
    }
    override fun serialize(encoder: kotlinx.serialization.encoding.Encoder, value: List<RichBlock>?) = inner.serialize(encoder, value)
}
