package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.RequestProgress
import dev.tachyon.android.data.RequestProgressLogic

/**
 * The bar and words under a request that is on its way: state, percentage, speed, time left and,
 * for a series, how many episodes are in. Nothing for a request without progress.
 */
@Composable
fun RequestProgressView(p: RequestProgress?) {
    if (p == null || p.state == "available" || p.state == "waiting") return
    val moving = RequestProgressLogic.isMoving(p)
    val episodes = RequestProgressLogic.episodes(p)
    if (!moving && episodes == null) return
    val say = listOfNotNull(if (moving) RequestProgressLogic.line(p) else null, episodes).joinToString(", ")
    Column(Modifier.semantics(mergeDescendants = true) { contentDescription = say }, verticalArrangement = Arrangement.spacedBy(3.dp)) {
        if (moving) {
            RequestProgressLogic.fraction(p)?.let { f ->
                Box(Modifier.widthIn(max = if (LocalIsTv.current) 420.dp else 260.dp).fillMaxWidth().height(if (LocalIsTv.current) 8.dp else 5.dp).clip(RoundedCornerShape(4.dp)).background(Color.White.copy(alpha = 0.18f))) {
                    Box(Modifier.fillMaxWidth(f).fillMaxHeight().background(LocalAccent.current))
                }
            }
            Text(RequestProgressLogic.line(p), color = TColors.Muted, fontSize = 11.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        if (episodes != null) Text(episodes, color = TColors.Muted, fontSize = 11.sp)
    }
}
