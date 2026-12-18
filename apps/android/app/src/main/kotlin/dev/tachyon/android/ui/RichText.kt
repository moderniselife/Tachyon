package dev.tachyon.android.ui

import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.background
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.Rich
import dev.tachyon.android.data.RichBlock
import dev.tachyon.android.data.RichSpan

/**
 * A description drawn from the server's blocks (paragraphs, headings, lists, quotes, bold, italic,
 * links), or [fallback] as plain text when there are none (older servers). On a phone, links are
 * tappable in the text. On TV the D-pad can't reach text, so the links come as a row of buttons
 * under it. Only http(s) addresses open, and only in the system browser.
 */
@Composable
fun RichDescription(
    blocks: List<RichBlock>?,
    fallback: String?,
    modifier: Modifier = Modifier,
    fontSize: Int = 15,
    lineHeight: Int = 22,
    /** TV: fewer blocks and lines, as the plain text was clamped there. */
    maxBlocks: Int = Int.MAX_VALUE,
    maxLinesPerBlock: Int = Int.MAX_VALUE,
) {
    val tv = LocalIsTv.current
    val accent = LocalAccent.current
    val uri = LocalUriHandler.current
    val open: (String) -> Unit = { url -> Rich.safeLink(url)?.let { runCatching { uri.openUri(it) } } }
    if (blocks.isNullOrEmpty()) {
        fallback?.takeIf { it.isNotBlank() }?.let {
            Text(it, color = TColors.Muted2, fontSize = fontSize.sp, lineHeight = lineHeight.sp, maxLines = maxLinesPerBlock, overflow = TextOverflow.Ellipsis, modifier = modifier)
        }
        return
    }
    val shown = blocks.take(maxBlocks)
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (b in shown) {
            when (b.type) {
                "heading" -> Text(
                    Rich.annotated(b.spans, accent, open),
                    color = TColors.Text,
                    fontSize = (fontSize + if (b.level <= 1) 4 else if (b.level == 2) 2 else 1).sp,
                    lineHeight = (lineHeight + 4).sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = maxLinesPerBlock,
                    overflow = TextOverflow.Ellipsis,
                )
                "quote" -> Row(Modifier.height(IntrinsicSize.Min)) {
                    Box(Modifier.width(3.dp).fillMaxHeight().background(accent))
                    Text(
                        Rich.annotated(b.spans.map { it.copy(italic = true) }, accent, open),
                        color = TColors.Muted2, fontSize = fontSize.sp, lineHeight = lineHeight.sp,
                        maxLines = maxLinesPerBlock, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(start = 10.dp),
                    )
                }
                "list" -> Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    b.items.forEachIndexed { i, item ->
                        Row {
                            Text(if (b.ordered) "${b.start + i}." else "•", color = TColors.Muted2, fontSize = fontSize.sp, lineHeight = lineHeight.sp, modifier = Modifier.width(if (b.ordered) 28.dp else 18.dp))
                            Text(Rich.annotated(item, accent, open), color = TColors.Muted2, fontSize = fontSize.sp, lineHeight = lineHeight.sp, maxLines = maxLinesPerBlock, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
                else -> Text(Rich.annotated(b.spans, accent, open), color = TColors.Muted2, fontSize = fontSize.sp, lineHeight = lineHeight.sp, maxLines = maxLinesPerBlock, overflow = TextOverflow.Ellipsis)
            }
        }
        if (tv) {
            val links = Rich.links(shown)
            if (links.isNotEmpty()) {
                Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    links.take(3).forEach { (url, _) -> TButton("Open ${Rich.host(url)}", { open(url) }) }
                }
            }
        }
    }
}
